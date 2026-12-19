//! Выбор источника для 3MF и разбор сборок из частей одного архива.
use crate::{
    Error,
    archive::{self, Archive},
    mesh::{MAX_TRIANGLES, MAX_VERTICES},
    picture::{self, MAX_IMAGE, Picture},
    stl::{Model, Point, Triangle},
};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

const XML_LIMIT: usize = 64 << 20;
const PRODUCTION: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const THUMB: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail";
type Matrix = [f32; 12];
const IDENTITY: Matrix = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];

fn xml(bytes: &[u8]) -> Result<Document<'_>, Error> {
    let source = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 3_100_000,
            entity_resolver: None,
        },
    )
    .map_err(|_| Error::Invalid)
}

fn path(from: &str, uri: &str) -> Result<String, Error> {
    if uri.is_empty() || uri.len() > 6144 || uri.starts_with("//") {
        return Err(Error::Invalid);
    }
    let mut decoded = Vec::new();
    let mut bytes = uri.as_bytes().iter();
    while let Some(&v) = bytes.next() {
        if v == b'%' {
            let mut hex = || char::from(*bytes.next()?).to_digit(16).map(|n| n as u8);
            decoded.push(16 * hex().ok_or(Error::Invalid)? + hex().ok_or(Error::Invalid)?);
        } else {
            decoded.push(v);
        }
    }
    let decoded = std::str::from_utf8(&decoded).map_err(|_| Error::Invalid)?;
    let mut parts = Vec::new();
    if !decoded.starts_with('/')
        && let Some((folder, _)) = from.rsplit_once('/')
    {
        parts.extend(folder.split('/'));
    }
    for p in decoded.strip_prefix('/').unwrap_or(decoded).split('/') {
        match p {
            "" => return Err(Error::Invalid),
            "." => (),
            ".." => {
                parts.pop().ok_or(Error::Invalid)?;
            }
            _ => parts.push(p),
        }
    }
    archive::name(&parts.join("/"))
}

#[derive(Default)]
struct Links {
    model: Option<String>,
    previews: Vec<String>,
}
fn links(archive: &Archive<'_>) -> Result<Links, Error> {
    let mut links = Links::default();
    let bytes = match archive.read("_rels/.rels", 512 << 10) {
        Ok(b) => b,
        Err(Error::NoPreview) => return Ok(links),
        Err(e) => return Err(e),
    };
    let doc = xml(&bytes)?;
    for item in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "Relationship")
    {
        if item
            .attribute("TargetMode")
            .is_some_and(|s| s.eq_ignore_ascii_case("external"))
        {
            continue;
        }
        let Some(kind) = item.attribute("Type") else {
            continue;
        };
        let Some(target) = item.attribute("Target") else {
            continue;
        };
        let Ok(resolved) = path("", target) else {
            continue;
        };
        if kind.to_ascii_lowercase().ends_with("/3dmodel") && links.model.is_none() {
            links.model = Some(resolved);
        } else if kind == THUMB && bytes.len() <= 256 << 10 && links.previews.len() < 16 {
            links.previews.push(resolved);
        }
    }
    Ok(links)
}

fn preview(archive: &Archive<'_>, links: &Links) -> Result<Picture, Error> {
    let names = [
        "Metadata/thumbnail.png",
        "Metadata/thumbnail.jpg",
        "Metadata/plate_1.png",
        "Auxiliaries/.thumbnails/thumbnail_3mf.png",
        "Metadata/bbl_thumbnail.png",
    ];
    let mut error = Error::NoPreview;
    for name in links.previews.iter().map(String::as_str).chain(names) {
        match archive
            .read(name, MAX_IMAGE)
            .and_then(|b| picture::decode(&b))
        {
            Ok(p) => return Ok(p),
            Err(Error::NoPreview) => (),
            Err(e) => error = e,
        }
    }
    Err(error)
}

fn value<T: std::str::FromStr>(node: Node<'_, '_>, key: &str) -> Result<T, Error> {
    node.attribute(key)
        .and_then(|s| s.trim().parse().ok())
        .ok_or(Error::Invalid)
}
fn optional(node: Node<'_, '_>, key: &str, fallback: usize) -> Result<usize, Error> {
    if node.has_attribute(key) {
        value(node, key)
    } else {
        Ok(fallback)
    }
}

struct Reference {
    part: String,
    id: usize,
    local: Matrix,
}
fn reference(node: Node<'_, '_>, current: &str) -> Result<Reference, Error> {
    let id = value(node, "objectid")?;
    let part = match node.attribute((PRODUCTION, "path")) {
        Some(p) => path(current, p)?,
        None => current.to_owned(),
    };
    let mut local = IDENTITY;
    if let Some(transform) = node.attribute("transform") {
        let mut tokens = transform.split_ascii_whitespace();
        for v in &mut local {
            *v = tokens
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|n| n.is_finite())
                .ok_or(Error::Invalid)?;
        }
        if tokens.next().is_some() {
            return Err(Error::Invalid);
        }
    }
    Ok(Reference { part, id, local })
}

struct Face {
    vertices: [usize; 3],
    palette: usize,
    indexes: [usize; 3],
}
#[derive(Default)]
struct Object {
    positions: Vec<[f32; 3]>,
    faces: Vec<Face>,
    children: Vec<Reference>,
}
#[derive(Default)]
struct Part {
    unit: f32,
    objects: BTreeMap<usize, Object>,
    colors: BTreeMap<usize, Vec<Option<u32>>>,
    build: Vec<Reference>,
}

fn read_object(node: Node<'_, '_>, part: &str) -> Result<Object, Error> {
    let mut object = Object::default();
    let pid = optional(node, "pid", 0)?;
    let index = optional(node, "pindex", usize::MAX)?;
    for parent in node.children().filter(Node::is_element) {
        match parent.tag_name().name() {
            "mesh" => {
                for group in parent.children().filter(Node::is_element) {
                    for n in group.children().filter(Node::is_element) {
                        match (group.tag_name().name(), n.tag_name().name()) {
                            ("vertices", "vertex") => {
                                if object.positions.len() >= MAX_VERTICES {
                                    return Err(Error::PolygonLimit);
                                }
                                let v: [f32; 3] = [value(n, "x")?, value(n, "y")?, value(n, "z")?];
                                if v.iter().any(|a| !a.is_finite()) {
                                    return Err(Error::Invalid);
                                }
                                object.positions.push(v);
                            }
                            ("triangles", "triangle") => {
                                if object.faces.len() >= MAX_TRIANGLES {
                                    return Err(Error::PolygonLimit);
                                }
                                let p = optional(n, "p1", index)?;
                                object.faces.push(Face {
                                    vertices: [value(n, "v1")?, value(n, "v2")?, value(n, "v3")?],
                                    palette: optional(n, "pid", pid)?,
                                    indexes: [p, optional(n, "p2", p)?, optional(n, "p3", p)?],
                                });
                            }
                            _ => (),
                        }
                    }
                }
            }
            "components" => {
                for n in parent
                    .children()
                    .filter(|n| n.tag_name().name() == "component")
                {
                    if object.children.len() >= 250_000 {
                        return Err(Error::Limit);
                    }
                    object.children.push(reference(n, part)?);
                }
            }
            _ => (),
        }
    }
    Ok(object)
}

fn part(bytes: &[u8], name: &str) -> Result<Part, Error> {
    let doc = xml(bytes)?;
    let root = doc.root_element();
    if root.tag_name().name() != "model" {
        return Err(Error::Invalid);
    }
    let unit = match root.attribute("unit").unwrap_or("millimeter") {
        "micron" => 0.001,
        "centimeter" => 10.,
        "inch" => 25.4,
        "foot" => 304.8,
        "meter" => 1000.,
        "millimeter" => 1.,
        _ => return Err(Error::Invalid),
    };
    let mut part = Part {
        unit,
        ..Part::default()
    };
    for section in root.children().filter(Node::is_element) {
        for node in section.children().filter(Node::is_element) {
            match (section.tag_name().name(), node.tag_name().name()) {
                ("build", "item") => {
                    if part.build.len() >= 250_000 {
                        return Err(Error::Limit);
                    }
                    part.build.push(reference(node, name)?);
                }
                ("resources", "object") => {
                    let id = value(node, "id")?;
                    if id == 0 || part.objects.contains_key(&id) {
                        return Err(Error::Invalid);
                    }
                    part.objects.insert(id, read_object(node, name)?);
                }
                ("resources", "basematerials" | "colorgroup") => {
                    let id = value(node, "id")?;
                    let mut colors = Vec::new();
                    for entry in node
                        .children()
                        .filter(|c| matches!(c.tag_name().name(), "base" | "color"))
                    {
                        if colors.len() >= 65536 {
                            return Err(Error::Limit);
                        }
                        let hex = entry
                            .attribute("displaycolor")
                            .or_else(|| entry.attribute("color"))
                            .map(str::trim)
                            .and_then(|x| x.strip_prefix('#'))
                            .filter(|s| matches!(s.len(), 6 | 8))
                            .and_then(|s| s.get(..6));
                        colors.push(hex.and_then(|s| u32::from_str_radix(s, 16).ok()));
                    }
                    if id == 0 || part.colors.insert(id, colors).is_some() {
                        return Err(Error::Invalid);
                    }
                }
                _ => (),
            }
        }
    }
    Ok(part)
}

fn transform(world: &Matrix, [x, y, z]: [f32; 3]) -> Result<Point, Error> {
    let point = std::array::from_fn(|i| {
        f64::from(world[i] * x + world[3 + i] * y + world[6 + i] * z + world[9 + i])
    });
    if point.iter().any(|s| !s.is_finite() || s.abs() > 1e20) {
        return Err(Error::Invalid);
    }
    Ok(point)
}
fn combine(parent: &Matrix, local: &Matrix, units: f32) -> Matrix {
    std::array::from_fn(|i| {
        let p = 3 * (i / 3);
        let mut element = (0..3)
            .map(|j| parent[j * 3 + i % 3] * local[p + j])
            .sum::<f32>();
        if i >= 9 {
            element += parent[9 + i % 3];
        } else {
            element *= units;
        }
        element
    })
}
fn rgb(palette: &[Option<u32>], idx: [usize; 3]) -> Option<u32> {
    let colors = idx.map(|i| palette.get(i).copied().flatten());
    if let [Some(a), Some(b), Some(c)] = colors {
        let channel = |i: u32| (((a >> i) & 255) + ((b >> i) & 255) + ((c >> i) & 255)) / 3;
        Some((channel(16) << 16) | (channel(8) << 8) | channel(0))
    } else {
        colors.into_iter().flatten().next()
    }
}

#[derive(Default)]
struct Package {
    parts: BTreeMap<String, Rc<Part>>,
    xml_bytes: usize,
    visits: usize,
    attempts: usize,
    active: BTreeSet<(String, usize)>,
    faces: Vec<Triangle>,
}
impl Package {
    fn load(&mut self, archive: &Archive<'_>, name: &str) -> Result<Rc<Part>, Error> {
        if let Some(p) = self.parts.get(name) {
            return Ok(p.clone());
        }
        if self.parts.len() >= 64 {
            return Err(Error::Limit);
        }
        let bytes = archive.read(name, XML_LIMIT - self.xml_bytes)?;
        self.xml_bytes += bytes.len();
        let data = Rc::new(part(&bytes, name)?);
        self.parts.insert(name.to_owned(), data.clone());
        Ok(data)
    }

    fn add(
        &mut self,
        archive: &Archive<'_>,
        item: &Reference,
        parent: &Matrix,
        unit: f32,
    ) -> Result<(), Error> {
        if self.active.len() >= 48 || self.visits >= 250_000 {
            return Err(Error::Limit);
        }
        self.visits += 1;
        let key = (item.part.clone(), item.id);
        if !self.active.insert(key.clone()) {
            return Err(Error::Invalid);
        }
        let part = self.load(archive, &item.part)?;
        let object = part.objects.get(&item.id).ok_or(Error::Invalid)?;
        let world = combine(parent, &item.local, part.unit / unit);
        self.attempts += object.faces.len();
        if self.attempts > MAX_TRIANGLES {
            return Err(Error::PolygonLimit);
        }
        self.faces
            .try_reserve(object.faces.len())
            .map_err(|_| Error::Memory)?;
        for face in &object.faces {
            let point = |i| transform(&world, *object.positions.get(i).ok_or(Error::Invalid)?);
            let [a, b, c] = face.vertices;
            let vertices = [point(a)?, point(b)?, point(c)?];
            if vertices[0] == vertices[1]
                || vertices[1] == vertices[2]
                || vertices[2] == vertices[0]
            {
                continue;
            }
            let color = part
                .colors
                .get(&face.palette)
                .and_then(|colors| rgb(colors, face.indexes));
            self.faces.push(Triangle { vertices, color });
        }
        for child in &object.children {
            self.add(archive, child, &world, part.unit)?;
        }
        self.active.remove(&key);
        Ok(())
    }
}

fn geometry(archive: &Archive<'_>, links: &Links) -> Result<Vec<Triangle>, Error> {
    let mut package = Package::default();
    let root = package.load(
        archive,
        links.model.as_deref().unwrap_or("3D/3dmodel.model"),
    )?;
    let mut scale = IDENTITY;
    for axis in [0, 4, 8] {
        scale[axis] = root.unit;
    }
    for item in &root.build {
        package.add(archive, item, &scale, root.unit)?;
    }
    if package.faces.is_empty() {
        return Err(Error::NoPreview);
    }
    Ok(package.faces)
}

pub fn open(data: &[u8], prefer: bool) -> Result<Model<'static>, Error> {
    let archive = Archive::parse(data)?;
    let links = links(&archive)?;
    let image = || preview(&archive, &links).map(Model::Picture);
    let mesh = || {
        if data.len() as u64 > wumo_core::MESH_LIMIT {
            return Err(Error::Limit);
        }
        geometry(&archive, &links).map(Model::Triangles)
    };
    let fallback = |first, second| {
        if second == Error::NoPreview {
            first
        } else {
            second
        }
    };
    if prefer {
        image().or_else(|first| mesh().map_err(|second| fallback(first, second)))
    } else {
        mesh().or_else(|first| image().map_err(|second| fallback(first, second)))
    }
}
