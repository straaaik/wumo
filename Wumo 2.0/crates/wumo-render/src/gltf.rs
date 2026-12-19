//! glTF 2.0. Разбор только в изолированном процессе, без доступа к внешним ресурсам.
mod buffer;
#[cfg(test)]
mod tests;

use crate::{
    Error,
    mesh::{MAX_TRIANGLES, MAX_VERTICES},
    stl::{Point, Triangle},
};
use buffer::{Accessor, Buffer, BufferView, Role};
use serde::Deserialize;
use std::borrow::Cow;

const MAX_NODES: usize = 250_000;
const MAX_DEPTH: usize = 64;
type Matrix = [f32; 16];
const IDENTITY: Matrix = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

// Vec не узнаёт размер массива JSON заранее. Прерываем чтение до разрастания
// списков метаданных даже на последовательностях пустых объектов.
fn bounded<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct List<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for List<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("список объектов glTF")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut list = Vec::new();
            while let Some(value) = seq.next_element()? {
                if list.len() >= MAX_NODES {
                    return Err(serde::de::Error::custom("превышен размер списка glTF"));
                }
                list.push(value);
            }
            Ok(list)
        }
    }
    deserializer.deserialize_seq(List(std::marker::PhantomData))
}

#[derive(Deserialize)]
struct Asset {
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    asset: Asset,
    #[serde(deserialize_with = "bounded")]
    buffers: Vec<Buffer>,
    #[serde(deserialize_with = "bounded")]
    buffer_views: Vec<BufferView>,
    #[serde(deserialize_with = "bounded")]
    accessors: Vec<Accessor>,
    #[serde(deserialize_with = "bounded")]
    meshes: Vec<Mesh>,
    #[serde(default, deserialize_with = "bounded")]
    nodes: Vec<Node>,
    #[serde(default, deserialize_with = "bounded")]
    scenes: Vec<Scene>,
    scene: Option<usize>,
    #[serde(default, deserialize_with = "bounded")]
    materials: Vec<Material>,
}

#[derive(Deserialize)]
struct Scene {
    #[serde(default, deserialize_with = "bounded")]
    nodes: Vec<usize>,
}
#[derive(Deserialize)]
struct Node {
    mesh: Option<usize>,
    matrix: Option<Matrix>,
    translation: Option<[f32; 3]>,
    rotation: Option<[f32; 4]>,
    scale: Option<[f32; 3]>,
    #[serde(default, deserialize_with = "bounded")]
    children: Vec<usize>,
}
#[derive(Deserialize)]
struct Mesh {
    #[serde(deserialize_with = "bounded")]
    primitives: Vec<Primitive>,
}
#[derive(Deserialize)]
struct Primitive {
    mode: Option<u32>,
    attributes: Attributes,
    indices: Option<usize>,
    material: Option<usize>,
}
#[derive(Deserialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: Option<usize>,
    #[serde(rename = "COLOR_0")]
    color: Option<usize>,
}
#[derive(Deserialize)]
struct Material {
    #[serde(rename = "pbrMetallicRoughness")]
    pbr: Option<Pbr>,
}
#[derive(Deserialize)]
struct Pbr {
    #[serde(rename = "baseColorFactor")]
    color: Option<[f32; 4]>,
}

impl Node {
    fn local(&self) -> Result<Matrix, Error> {
        if let Some(matrix) = self.matrix {
            if self.translation.is_some() || self.rotation.is_some() || self.scale.is_some() {
                return Err(Error::Invalid);
            }
            return Ok(matrix);
        }
        let [a, b, c] = self.scale.unwrap_or([1.; 3]);
        let [u, v, w] = self.translation.unwrap_or([0.; 3]);
        let q = self.rotation.unwrap_or([0., 0., 0., 1.]);
        let length = q.iter().map(|n| n * n).sum::<f32>().sqrt();
        if !length.is_finite() || length < 1e-5 {
            return Err(Error::Invalid);
        }
        let [x, y, z, t] = q.map(|n| n / length);
        // Порядок glTF — столбцы, преобразование вершины T * R * S.
        Ok([
            a * (1. - 2. * (y * y + z * z)),
            a * 2. * (x * y + z * t),
            a * 2. * (x * z - y * t),
            0.,
            b * 2. * (x * y - z * t),
            b * (1. - 2. * (x * x + z * z)),
            b * 2. * (y * z + x * t),
            0.,
            c * 2. * (x * z + y * t),
            c * 2. * (y * z - x * t),
            c * (1. - 2. * (x * x + y * y)),
            0.,
            u,
            v,
            w,
            1.,
        ])
    }
}

fn multiply(parent: Matrix, local: Matrix) -> Matrix {
    std::array::from_fn(|i| {
        (0..4)
            .map(|k| parent[4 * k + i % 4] * local[(i / 4) * 4 + k])
            .sum()
    })
}

fn transform(world: &Matrix, [x, y, z]: [f32; 3]) -> Result<Point, Error> {
    let v: [f32; 3] =
        std::array::from_fn(|i| world[i] * x + world[4 + i] * y + world[8 + i] * z + world[12 + i]);
    if v.iter().any(|n| !n.is_finite() || n.abs() > 1e20) {
        return Err(Error::Invalid);
    }
    let [x, y, z] = v.map(f64::from);
    Ok([x, -z, y])
}

fn srgb(rgb: [f32; 3]) -> u32 {
    let [r, g, b] = rgb.map(|n| {
        let c = n.clamp(0., 1.);
        let y = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (255. * y + 0.5) as u8
    });
    u32::from_be_bytes([0, r, g, b])
}

#[derive(Default)]
struct Output {
    visits: usize,
    primitives: usize,
    vertices: usize,
    attempts: usize,
    triangles: Vec<Triangle>,
}

struct Geometry<'a> {
    doc: &'a Document,
    buffers: Vec<Cow<'a, [u8]>>,
}

impl Geometry<'_> {
    fn flatten(&self, out: &mut Output) -> Result<(), Error> {
        let doc = self.doc;
        let mut active = vec![false; doc.nodes.len()];
        if !doc.scenes.is_empty() {
            let scene = doc
                .scenes
                .get(doc.scene.unwrap_or_default())
                .ok_or(Error::Invalid)?;
            for &root in &scene.nodes {
                self.node(root, 0, IDENTITY, &mut active, out)?;
            }
        } else if !doc.nodes.is_empty() {
            let mut roots = vec![true; doc.nodes.len()];
            for node in &doc.nodes {
                for &child in &node.children {
                    *roots.get_mut(child).ok_or(Error::Invalid)? = false;
                }
            }
            for (index, _) in roots.iter().enumerate().filter(|(_, r)| **r) {
                self.node(index, 0, IDENTITY, &mut active, out)?;
            }
        } else {
            for mesh in &doc.meshes {
                self.mesh(mesh, IDENTITY, out)?;
            }
        }
        Ok(())
    }

    fn node(
        &self,
        i: usize,
        depth: usize,
        parent: Matrix,
        active: &mut [bool],
        out: &mut Output,
    ) -> Result<(), Error> {
        if depth >= MAX_DEPTH || out.visits >= MAX_NODES {
            return Err(Error::Limit);
        }
        let node = self.doc.nodes.get(i).ok_or(Error::Invalid)?;
        if active[i] {
            return Err(Error::Invalid);
        }
        out.visits += 1;
        active[i] = true;
        let world = multiply(parent, node.local()?);
        if let Some(index) = node.mesh {
            self.mesh(
                self.doc.meshes.get(index).ok_or(Error::Invalid)?,
                world,
                out,
            )?;
        }
        for &child in &node.children {
            self.node(child, depth + 1, world, active, out)?;
        }
        active[i] = false;
        Ok(())
    }

    fn mesh(&self, mesh: &Mesh, world: Matrix, out: &mut Output) -> Result<(), Error> {
        let access = |i: usize, role| {
            self.doc.accessors.get(i).ok_or(Error::Invalid)?.bind(
                role,
                &self.doc.buffer_views,
                &self.buffers,
            )
        };
        for p in &mesh.primitives {
            out.primitives += 1;
            if out.primitives > MAX_TRIANGLES {
                return Err(Error::PolygonLimit);
            }
            let mode = p.mode.unwrap_or(4);
            if !(4..=6).contains(&mode) {
                continue;
            }
            let positions = access(p.attributes.position.ok_or(Error::Invalid)?, Role::Position)?;
            let indices = p.indices.map(|i| access(i, Role::Index)).transpose()?;
            let colors = p
                .attributes
                .color
                .map(|i| access(i, Role::Color))
                .transpose()?;
            if colors.is_some_and(|c| c.count != positions.count) {
                return Err(Error::Invalid);
            }
            let material = p
                .material
                .map(|i| self.doc.materials.get(i).ok_or(Error::Invalid))
                .transpose()?
                .and_then(|m| m.pbr.as_ref()?.color);
            let factor = material.unwrap_or([1.; 4]);
            let count = indices.map_or(positions.count, |values| values.count);
            if count < 3 || (mode == 4 && !count.is_multiple_of(3)) {
                return Err(Error::Invalid);
            }
            let n = if mode == 4 { count / 3 } else { count - 2 };
            out.vertices += positions.count;
            out.attempts += n;
            if out.vertices > MAX_VERTICES || out.attempts > MAX_TRIANGLES {
                return Err(Error::PolygonLimit);
            }
            out.triangles.try_reserve(n).map_err(|_| Error::Memory)?;
            for i in 0..n {
                let face = match mode {
                    4 => [3 * i, 3 * i + 1, 3 * i + 2],
                    5 if i % 2 == 1 => [i + 1, i, i + 2],
                    5 => [i, i + 1, i + 2],
                    _ => [0, i + 1, i + 2],
                };
                let [a, b, c] = face.map(|j| indices.map_or(j, |v| v.index(j)));
                if a.max(b).max(c) >= positions.count {
                    return Err(Error::Invalid);
                }
                let position = |idx| transform(&world, positions.vector(idx)?);
                let vertices = [position(a)?, position(b)?, position(c)?];
                if vertices[0] == vertices[1]
                    || vertices[0] == vertices[2]
                    || vertices[1] == vertices[2]
                {
                    continue;
                }
                let color = if let Some(colors) = colors {
                    let [u, v, w] = [colors.vector(a)?, colors.vector(b)?, colors.vector(c)?];
                    Some(srgb(std::array::from_fn(|j| {
                        (u[j] + v[j] + w[j]) / 3. * factor[j]
                    })))
                } else {
                    material.map(|[r, g, b, _]| srgb([r, g, b]))
                };
                out.triangles.push(Triangle { vertices, color });
            }
        }
        Ok(())
    }
}

pub fn parse(input: &[u8], binary: bool) -> Result<Vec<Triangle>, Error> {
    let (json, payload) = if binary {
        buffer::chunks(input)?
    } else {
        (input, None)
    };
    if json.len() as u64 > wumo_core::GLTF_JSON_LIMIT {
        return Err(Error::Limit);
    }
    let json = json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json);
    let doc: Document = serde_json::from_slice(json).map_err(|_| Error::Invalid)?;
    if doc.asset.version != "2.0" {
        return Err(Error::Invalid);
    }
    let buffers = buffer::load(&doc.buffers, payload)?;
    let mut out = Output::default();
    Geometry { doc: &doc, buffers }.flatten(&mut out)?;
    if out.triangles.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(out.triangles)
}
