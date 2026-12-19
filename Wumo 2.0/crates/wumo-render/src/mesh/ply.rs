//! PLY с произвольным порядком объявленных свойств. Имена не используются
//! как пути. Неизвестные свойства читаются по типу для сохранения смещения.
use super::{Error, MAX_FACE, MAX_VERTICES, Mesh, color};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Text,
    Little,
    Big,
}
#[derive(Clone, Copy)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn parse(name: &str) -> Result<Self, Error> {
        Ok(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return Err(Error::Invalid),
        })
    }

    fn read(self, row: &mut Row<'_>) -> Result<f64, Error> {
        macro_rules! read {
            ($ty:ty) => {{
                let value = match row {
                    Row::Text(tokens) => tokens
                        .next()
                        .ok_or(Error::Truncated)?
                        .parse::<$ty>()
                        .map_err(|_| Error::Invalid)?,
                    Row::Binary(bytes, encoding) => {
                        let field = bytes
                            .split_off(..size_of::<$ty>())
                            .ok_or(Error::Truncated)?;
                        let raw = field.try_into().map_err(|_| Error::Truncated)?;
                        if *encoding == Encoding::Big {
                            <$ty>::from_be_bytes(raw)
                        } else {
                            <$ty>::from_le_bytes(raw)
                        }
                    }
                };
                f64::from(value)
            }};
        }
        let value = match self {
            Self::I8 => read!(i8),
            Self::U8 => read!(u8),
            Self::I16 => read!(i16),
            Self::U16 => read!(u16),
            Self::I32 => read!(i32),
            Self::U32 => read!(u32),
            Self::F32 => read!(f32),
            Self::F64 => read!(f64),
        };
        if !value.is_finite() {
            return Err(Error::Invalid);
        }
        Ok(value)
    }
}

enum Row<'a> {
    Text(std::str::SplitAsciiWhitespace<'a>),
    Binary(&'a [u8], Encoding),
}

struct Property<'a> {
    name: &'a str,
    scalar: Scalar,
    length: Option<Scalar>,
}

struct Element<'a> {
    name: &'a str,
    count: usize,
    properties: Vec<Property<'a>>,
}

fn header_line<'a>(data: &mut &'a [u8]) -> Result<&'a str, Error> {
    let n = data
        .iter()
        .take(4096)
        .position(|&b| b == b'\n')
        .ok_or(Error::Invalid)?;
    let line = data.split_off(..=n).ok_or(Error::Truncated)?;
    if line.starts_with(b"comment ") || line.starts_with(b"obj_info ") {
        return Ok("comment");
    }
    Ok(std::str::from_utf8(line)
        .map_err(|_| Error::Invalid)?
        .trim_ascii_end())
}

fn header<'a>(data: &mut &'a [u8]) -> Result<(Encoding, Vec<Element<'a>>), Error> {
    if header_line(data)? != "ply" {
        return Err(Error::Invalid);
    }
    let mut encoding = None;
    let mut elements: Vec<Element<'a>> = Vec::new();
    let mut vertices = 0;
    for _ in 0..1024 {
        let line = header_line(data)?;
        let mut words = line.split_ascii_whitespace();
        let kind = words.next().unwrap_or_default();
        let mut next = || words.next().ok_or(Error::Invalid);
        match kind {
            "format" if encoding.is_none() => {
                encoding = Some(match next()? {
                    "ascii" => Encoding::Text,
                    "binary_big_endian" => Encoding::Big,
                    "binary_little_endian" => Encoding::Little,
                    _ => return Err(Error::Invalid),
                });
                if next()? != "1.0" {
                    return Err(Error::Invalid);
                }
            }
            "element" => {
                let name = next()?;
                let count = next()?.parse::<usize>().map_err(|_| Error::Invalid)?;
                if count > MAX_VERTICES {
                    return Err(Error::PolygonLimit);
                }
                if name == "vertex" {
                    vertices += count;
                    if vertices > MAX_VERTICES {
                        return Err(Error::PolygonLimit);
                    }
                }
                elements.push(Element {
                    name,
                    count,
                    properties: Vec::new(),
                });
            }
            "property" => {
                let element = elements.last_mut().ok_or(Error::Invalid)?;
                let first = next()?;
                let (length, scalar) = if first == "list" {
                    (Some(Scalar::parse(next()?)?), Scalar::parse(next()?)?)
                } else {
                    (None, Scalar::parse(first)?)
                };
                element.properties.push(Property {
                    name: next()?,
                    scalar,
                    length,
                });
            }
            "end_header" => {
                if elements
                    .iter()
                    .any(|e| e.count != 0 && e.properties.is_empty())
                    || vertices == 0
                    || words.next().is_some()
                {
                    return Err(Error::Invalid);
                }
                return Ok((encoding.ok_or(Error::Invalid)?, elements));
            }
            "comment" | "obj_info" | "" => continue,
            _ => return Err(Error::Invalid),
        }
        if words.next().is_some() {
            return Err(Error::Invalid);
        }
    }
    Err(Error::PolygonLimit)
}

pub fn parse(mut data: &[u8]) -> Result<Mesh, Error> {
    let (encoding, elements) = header(&mut data)?;
    let mut mesh = Mesh::default();
    let mut face = Vec::with_capacity(MAX_FACE);
    for element in elements {
        for _ in 0..element.count {
            let mut row = if encoding == Encoding::Text {
                let n = data
                    .iter()
                    .position(|&c| c == b'\n')
                    .map_or(data.len(), |i| i + 1);
                let line = data.split_off(..n).ok_or(Error::Truncated)?;
                Row::Text(
                    std::str::from_utf8(line)
                        .map_err(|_| Error::Invalid)?
                        .split_ascii_whitespace(),
                )
            } else {
                Row::Binary(data, encoding)
            };
            let mut xyz = [None; 3];
            let mut rgb = [None; 3];
            face.clear();
            for prop in &element.properties {
                if let Some(size_type) = prop.length {
                    let count = size_type.read(&mut row)?;
                    if count.fract() != 0. || count < 0. {
                        return Err(Error::Invalid);
                    }
                    if count > MAX_FACE as f64 {
                        return Err(Error::PolygonLimit);
                    }
                    let indices = element.name == "face"
                        && matches!(prop.name, "vertex_indices" | "vertex_index");
                    if indices && !face.is_empty() {
                        return Err(Error::Invalid);
                    }
                    for _ in 0..count as usize {
                        let value = prop.scalar.read(&mut row)?;
                        if indices {
                            if value.fract() != 0.
                                || value < 0.
                                || value >= mesh.vertices.len() as f64
                            {
                                return Err(Error::Invalid);
                            }
                            face.push(value as u32);
                        }
                    }
                    continue;
                }
                let value = prop.scalar.read(&mut row)?;
                if element.name != "vertex" {
                    continue;
                }
                match prop.name {
                    "x" => xyz[0] = Some(value),
                    "y" => xyz[1] = Some(value),
                    "z" => xyz[2] = Some(value),
                    "red" | "green" | "blue" => {
                        let i = match prop.name {
                            "red" => 0,
                            "green" => 1,
                            _ => 2,
                        };
                        rgb[i] = Some(
                            if matches!(prop.scalar, Scalar::F32 | Scalar::F64) && value <= 1. {
                                value * 255.
                            } else {
                                value
                            },
                        );
                    }
                    _ => (),
                }
            }
            match row {
                Row::Text(mut tokens) => {
                    if tokens.next().is_some() {
                        return Err(Error::Invalid);
                    }
                }
                Row::Binary(tail, _) => data = tail,
            }
            if element.name == "vertex" {
                let [Some(x), Some(y), Some(z)] = xyz else {
                    return Err(Error::Invalid);
                };
                let tint = match rgb {
                    [Some(r), Some(g), Some(b)] if r >= 0. && g >= 0. && b >= 0. => {
                        Some(color([r, g, b]))
                    }
                    _ => None,
                };
                mesh.vertex([x, y, z], tint)?;
            } else if element.name == "face" {
                mesh.polygon(&mut face)?;
            }
        }
    }
    if !data.trim_ascii().is_empty() {
        return Err(Error::Invalid);
    }
    mesh.finish()
}
