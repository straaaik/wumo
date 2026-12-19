use crate::Error;
use crate::stl::{Model, Point};

#[derive(Clone, Copy)]
pub struct View {
    pub size: usize,
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub light: f64,
    pub margin: f64,
    pub color: u32,
    pub source_colors: bool,
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn shade(color: u32, normal: Point, lighting: f64) -> [u8; 4] {
    let light = [-0.45, 0.77, 0.6];
    let cosine =
        dot(normal, light) * normal[2].signum() / (dot(light, light) * dot(normal, normal)).sqrt();
    let brightness = 1.0 - lighting + lighting * (0.42 + 0.65 * cosine.max(0.));
    let channel = |shift: u32| (f64::from((color >> shift) & 255) * brightness).round() as u8;
    [channel(0), channel(8), channel(16), 255]
}

impl View {
    pub fn render(self, model: &Model<'_>) -> Result<Vec<u8>, Error> {
        let size = self.size;
        if !(16..=512).contains(&size)
            || !(-180.0..=360.0).contains(&self.yaw)
            || !(-90.0..=90.0).contains(&self.pitch)
            || !(0.35..=4.0).contains(&self.zoom)
            || !(0.0..=1.0).contains(&self.light)
            || !(0.0..=0.35).contains(&self.margin)
            || self.color > 0xffffff
        {
            return Err(Error::BadFrame);
        }
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        if let Model::Picture(image) = model {
            return image.draw(size, self.margin, self.zoom);
        }
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        // В STL ось Z направлена вверх. Камера и отступ повторяют MeshRaster 1.x.
        let rotate = |[x, y, z]: Point| {
            let depth = -x * sy - y * cy;
            [x * cy - y * sy, z * cp - depth * sp, z * sp + depth * cp]
        };
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        model.visit(|t| {
            let [a, b, c] = t.vertices;
            if cross(sub(b, a), sub(c, a)) == [0.; 3] {
                return;
            }
            for p in t.vertices.map(rotate) {
                for i in 0..2 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
            }
        })?;
        let span = (max[0] - min[0]).max(max[1] - min[1]);
        if span <= 0.0 || !span.is_finite() {
            return Err(Error::Invalid);
        }
        let scale = (size - 2) as f64 * (1. - 2. * self.margin) * self.zoom / span;
        let half = size as f64 * 0.5;
        let project = |[x, y, z]: Point| {
            [
                half + (x - (max[0] + min[0]) * 0.5) * scale,
                half - (y - (max[1] + min[1]) * 0.5) * scale,
                z,
            ]
        };
        let mut bgra = vec![0; size * size * 4];
        let mut depth = vec![f64::NEG_INFINITY; size * size];
        let flat = self.light == 0.;
        let solid = (flat && !self.source_colors).then(|| (self.color | 0xff000000).to_le_bytes());
        model.visit(|face| {
            let world = face.vertices.map(rotate);
            let [a, b, c] = world.map(project);
            let edge = |p: Point, q: Point, x: f64, y: f64| {
                (x - p[0]) * (q[1] - p[1]) - (y - p[1]) * (q[0] - p[0])
            };
            let area = edge(a, b, c[0], c[1]);
            if area == 0. {
                return;
            }
            let bounds = |i: usize| {
                let lo = (a[i].min(b[i]).min(c[i]) - 0.5).ceil().max(0.) as usize;
                let hi = (a[i].max(b[i]).max(c[i]) + 0.5).floor().min(size as f64) as usize;
                lo..hi
            };
            let columns = bounds(0);
            let rows = bounds(1);
            if columns.is_empty() || rows.is_empty() {
                return;
            }
            // Считаем освещение только один раз на грань и только если она
            // дошла до записи в буфер глубины хотя бы в одном пикселе.
            let mut pixel = solid;
            for y in rows {
                for x in columns.clone() {
                    let (u, v) = (x as f64 + 0.5, y as f64 + 0.5);
                    let wa = edge(b, c, u, v) / area;
                    let wb = edge(c, a, u, v) / area;
                    let wc = 1. - wa - wb;
                    if wa.min(wb).min(wc) < -1e-8 {
                        continue;
                    }
                    let z = wa * a[2] + wb * b[2] + wc * c[2];
                    let index = y * size + x;
                    if z > depth[index] {
                        let value = pixel.get_or_insert_with(|| {
                            let rgb = face
                                .color
                                .filter(|_| self.source_colors)
                                .unwrap_or(self.color);
                            if flat {
                                (rgb | 0xff000000).to_le_bytes()
                            } else {
                                let normal =
                                    cross(sub(world[1], world[0]), sub(world[2], world[0]));
                                shade(rgb, normal, self.light)
                            }
                        });
                        depth[index] = z;
                        bgra[index * 4..index * 4 + 4].copy_from_slice(value);
                    }
                }
            }
        })?;
        if bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
            return Err(Error::Invalid);
        }
        Ok(bgra)
    }
}
