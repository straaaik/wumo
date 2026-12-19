//! Индексированные OBJ и PLY. Все данные получаем из потока IPC.
//! Материалы, текстуры и прочие внешние ресурсы не открываем.
mod ply;
use crate::{
    Error,
    stl::{Point, Triangle},
};
pub use ply::parse as ply;

pub(crate) const MAX_VERTICES: usize = 2_000_000;
pub(crate) const MAX_TRIANGLES: usize = 1_000_000;
const MAX_FACE: usize = 4096;

#[derive(Clone, Copy)]
struct Vertex {
    position: Point,
    color: Option<[u8; 3]>,
}

#[derive(Default)]
pub struct Mesh {
    vertices: Vec<Vertex>,
    faces: Vec<[u32; 3]>,
}

fn color(rgb: [f64; 3]) -> [u8; 3] {
    rgb.map(|c| c.clamp(0., 255.).round() as u8)
}

fn average(colors: [Option<[u8; 3]>; 3]) -> Option<u32> {
    let rgb = match colors {
        [Some(a), Some(b), Some(c)] => std::array::from_fn(|i| {
            ((u32::from(a[i]) + u32::from(b[i]) + u32::from(c[i])) / 3) as u8
        }),
        _ => colors.into_iter().flatten().next()?,
    };
    Some(u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]))
}

impl Mesh {
    fn vertex(&mut self, [x, y, z]: Point, color: Option<[u8; 3]>) -> Result<(), Error> {
        if self.vertices.len() >= MAX_VERTICES {
            return Err(Error::PolygonLimit);
        }
        if [x, y, z].iter().any(|v| !v.is_finite() || v.abs() > 1e20) {
            return Err(Error::Invalid);
        }
        self.vertices.try_reserve(1).map_err(|_| Error::Memory)?;
        // В 1.x OBJ и PLY используют Y вверх, а растеризатор STL работает с Z вверх.
        self.vertices.push(Vertex {
            position: [x, -z, y],
            color,
        });
        Ok(())
    }

    fn finish(self) -> Result<Self, Error> {
        if self.faces.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(self)
    }

    pub fn visit(&self, mut f: impl FnMut(Triangle)) {
        for indices in &self.faces {
            let vertices = indices.map(|i| self.vertices[i as usize]);
            f(Triangle {
                vertices: vertices.map(|v| v.position),
                color: average(vertices.map(|v| v.color)),
            });
        }
    }

    fn polygon(&mut self, face: &mut Vec<u32>) -> Result<(), Error> {
        if face.len() > MAX_FACE {
            return Err(Error::PolygonLimit);
        }
        if face.len() < 3 || face.iter().any(|&i| i as usize >= self.vertices.len()) {
            return Err(Error::Invalid);
        }
        let point = |i: u32| self.vertices[i as usize].position;
        if face.len() > 3 {
            face.dedup_by(|a, b| point(*a) == point(*b));
            if face.len() > 1 && point(face[0]) == point(face[face.len() - 1]) {
                face.pop();
            }
        }
        let n = face.len();
        if n < 3 {
            return Ok(());
        }
        if self.faces.len() + n - 2 > MAX_TRIANGLES {
            return Err(Error::PolygonLimit);
        }
        self.faces.try_reserve(n - 2).map_err(|_| Error::Memory)?;
        if n == 3 {
            self.faces.push([face[0], face[1], face[2]]);
            return Ok(());
        }
        // Выбираем плоскость с наибольшей проекцией многоугольника.
        // Вычитание начала до умножения сохраняет точность при смещении модели.
        let origin = point(face[0]);
        let mut normal = [0.0f64; 3];
        for pair in face[1..].windows(2) {
            let a = point(pair[0]);
            let b = point(pair[1]);
            for (i, c) in normal.iter_mut().enumerate() {
                let (u, v) = ((i + 1) % 3, (i + 2) % 3);
                *c += (a[u] - origin[u]) * (b[v] - origin[v])
                    - (b[u] - origin[u]) * (a[v] - origin[v]);
            }
        }
        let mut axis = 0;
        for i in [1, 2] {
            if normal[i].abs() > normal[axis].abs() {
                axis = i;
            }
        }
        if normal[axis] == 0. {
            return Ok(());
        }
        let sign = normal[axis].signum();
        let project = |i| {
            let p = point(i);
            [p[(axis + 1) % 3], p[(axis + 2) % 3]]
        };
        let turn = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            sign * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
        };
        if (0..n).all(|i| {
            turn(
                project(face[i]),
                project(face[(i + 1) % n]),
                project(face[(i + 2) % n]),
            ) >= 0.
        }) {
            for pair in face[1..].windows(2) {
                self.faces.push([face[0], pair[0], pair[1]]);
            }
            return Ok(());
        }
        // Вогнутые грани разбиваем отсечением ушей. При некорректной границе
        // прекращаем обработку, не публикуем частично заполненный полигон.
        let mut budget = n * n;
        let mut corner = 0;
        while face.len() > 3 {
            let left = face.len();
            let mut found = false;
            for _ in 0..left {
                let prev = (corner + left - 1) % left;
                let next = (corner + 1) % left;
                let triangle = [face[prev], face[corner], face[next]];
                let [a, b, c] = triangle.map(project);
                let mut ear = turn(a, b, c) > 0.;
                if ear {
                    for (j, &idx) in face.iter().enumerate() {
                        if j == prev || j == corner || j == next {
                            continue;
                        }
                        budget = budget.checked_sub(1).ok_or(Error::PolygonLimit)?;
                        let p = project(idx);
                        if turn(a, b, p) >= 0. && turn(b, c, p) >= 0. && turn(c, a, p) >= 0. {
                            ear = false;
                            break;
                        }
                    }
                }
                if ear {
                    self.faces.push(triangle);
                    face.remove(corner);
                    corner %= face.len();
                    found = true;
                    break;
                }
                corner = next;
            }
            if !found {
                return Err(Error::Invalid);
            }
        }
        self.faces.push([face[0], face[1], face[2]]);
        Ok(())
    }
}

pub fn obj(data: &[u8]) -> Result<Mesh, Error> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut mesh = Mesh::default();
    let mut face = Vec::with_capacity(MAX_FACE);
    // Комментарии и имена объектов в старых однобайтных кодировках допустимы.
    for raw in data.split(|&b| b == b'\n') {
        let line = raw
            .split(|&b| b == b'#')
            .next()
            .unwrap_or_default()
            .trim_ascii_start();
        if !matches!(line.first(), Some(b'v' | b'f'))
            || !line.get(1).is_some_and(u8::is_ascii_whitespace)
        {
            continue;
        }
        let mut words = std::str::from_utf8(line)
            .map_err(|_| Error::Invalid)?
            .split_ascii_whitespace();
        match words.next() {
            Some("v") => {
                let mut coords = [0.; 7];
                let mut count = 0;
                for (i, word) in words.take(7).enumerate() {
                    let v = word.parse::<f32>().map_err(|_| Error::Invalid)?;
                    if !v.is_finite() {
                        return Err(Error::Invalid);
                    }
                    coords[i] = f64::from(v);
                    count += 1;
                }
                if count < 3 {
                    return Err(Error::Invalid);
                }
                let rgb = (count >= 6).then(|| {
                    let channels = [coords[count - 3], coords[count - 2], coords[count - 1]];
                    let scale = if channels.iter().all(|v| *v <= 1.) {
                        255.
                    } else {
                        1.
                    };
                    color(channels.map(|x| x * scale))
                });
                mesh.vertex([coords[0], coords[1], coords[2]], rgb)?;
            }
            Some("f") => {
                face.clear();
                for token in words {
                    if face.len() == MAX_FACE {
                        return Err(Error::PolygonLimit);
                    }
                    let value = token
                        .split('/')
                        .next()
                        .unwrap_or_default()
                        .parse::<i32>()
                        .map_err(|_| Error::Invalid)?;
                    let index = match value {
                        0 => return Err(Error::Invalid),
                        1.. => value - 1,
                        _ => mesh.vertices.len() as i32 + value,
                    };
                    face.push(u32::try_from(index).map_err(|_| Error::Invalid)?);
                }
                mesh.polygon(&mut face)?;
            }
            _ => unreachable!(),
        }
    }
    mesh.finish()
}

#[cfg(test)]
mod tests;
