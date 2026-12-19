//! Разбор выполняется только в дочернем процессе. В бинарном STL
//! переходим от записи к записи без развёртывания всей сетки в объекты.
use crate::{Error, mesh::MAX_TRIANGLES};
use std::io::Read;

const BATCH: usize = 8192;
const RECORD: usize = 50;
const PACKED: usize = RECORD - 12;
const HEADER: usize = 84;

/// Свыше миллиона граней входной STL не сохраняем целиком даже тогда,
/// когда он ещё помещается в лимит для текстовых сеток.
pub fn large(len: u32) -> bool {
    // У текстового STL с заведомо неподходящей для двоичного формата
    // длиной сохраняем проверку выделения памяти до первого чтения.
    u64::from(len) > wumo_core::MESH_LIMIT
        || (len as usize > HEADER + RECORD * MAX_TRIANGLES
            && (len as usize - HEADER).is_multiple_of(RECORD))
}

pub type Point = [f64; 3];

#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub vertices: [Point; 3],
    pub color: Option<u32>,
}

pub enum Model<'a> {
    Binary {
        records: &'a [u8],
        base: Option<u32>,
    },
    Streamed {
        blocks: Vec<Vec<[u8; PACKED]>>,
        base: Option<u32>,
    },
    Triangles(Vec<Triangle>),
    Indexed(crate::mesh::Mesh),
    Picture(crate::picture::Picture),
}

fn u32_le(data: &[u8]) -> u32 {
    u32::from_le_bytes([data[0], data[1], data[2], data[3]])
}

fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (r << 16) | (g << 8) | b
}

struct Header {
    count: usize,
    base: Option<u32>,
}

fn binary_header(header: &[u8], len: u64) -> Option<Header> {
    let count = u32_le(&header[80..]);
    if count == 0 || HEADER as u64 + RECORD as u64 * u64::from(count) != len {
        return None;
    }
    let base = header[..80]
        .windows(10)
        .find(|w| w.starts_with(b"COLOR="))
        .map(|w| rgb(w[6].into(), w[7].into(), w[8].into()));
    Some(Header {
        count: count as usize,
        base,
    })
}

fn decode(record: &[u8], base: Option<u32>) -> Result<Triangle, Error> {
    let mut vertices = [[0.; 3]; 3];
    for (point, bytes) in vertices.iter_mut().zip(record[..36].as_chunks::<12>().0) {
        for (coordinate, word) in point.iter_mut().zip(bytes.as_chunks::<4>().0) {
            let value = f32::from_bits(u32_le(word));
            if !value.is_finite() {
                return Err(Error::Invalid);
            }
            *coordinate = value.into();
        }
    }
    let flags = u16::from_le_bytes([record[36], record[37]]);
    let channel = |shift: u32| ((u32::from(flags) >> shift) & 31) * 255 / 31;
    let color = match (base, flags & 0x8000 != 0) {
        (None, true) => Some(rgb(channel(10), channel(5), channel(0))),
        (Some(_), false) => Some(rgb(channel(0), channel(5), channel(10))),
        _ => base,
    };
    Ok(Triangle { vertices, color })
}

impl<'a> Model<'a> {
    /// Крупный STL читаем ровно до границы команды. Для следующих ракурсов
    /// оставляем только исходные байты координат и атрибутов в блоках.
    /// Нормаль рассчитывает растеризатор по вершинам, как и для малых STL.
    pub fn read_large(input: &mut impl Read, len: u32) -> Result<Self, Error> {
        if (len as usize) < HEADER {
            return Err(Error::Invalid);
        }
        let header = crate::read::<HEADER>(input)?;
        let Some(Header { count, base }) = binary_header(&header, len.into()) else {
            // Длина сама по себе не доказывает двоичный формат. Не теряем
            // уже прочитанное начало ASCII STL и не захватываем следующую команду.
            if u64::from(len) <= wumo_core::MESH_LIMIT {
                let mut text = Vec::new();
                text.try_reserve_exact(len as usize)
                    .map_err(|_| Error::Memory)?;
                text.extend_from_slice(&header);
                text.resize(len as usize, 0);
                input
                    .read_exact(&mut text[HEADER..])
                    .map_err(|_| Error::Truncated)?;
                return Self::parse_text(&text);
            }
            return Err(
                if header
                    .trim_ascii_start()
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case(b"solid"))
                {
                    Error::MeshLimit
                } else {
                    Error::Invalid
                },
            );
        };
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(count.div_ceil(BATCH))
            .map_err(|_| Error::Memory)?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(BATCH * RECORD)
            .map_err(|_| Error::Memory)?;
        buf.resize(BATCH * RECORD, 0);
        for start in (0..count).step_by(BATCH) {
            let n = (count - start).min(BATCH);
            let batch = &mut buf[..n * RECORD];
            input.read_exact(batch).map_err(|_| Error::Truncated)?;
            let mut block = Vec::new();
            block.try_reserve_exact(n).map_err(|_| Error::Memory)?;
            for record in batch.as_chunks::<RECORD>().0 {
                let mut packed = [0; PACKED];
                packed.copy_from_slice(&record[12..]);
                block.push(packed);
            }
            blocks.push(block);
        }
        Ok(Self::Streamed { blocks, base })
    }

    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if let Some(header) = bytes.get(..HEADER)
            && let Some(Header { base, .. }) = binary_header(header, bytes.len() as u64)
        {
            return Ok(Self::Binary {
                records: &bytes[HEADER..],
                base,
            });
        }
        Self::parse_text(bytes)
    }

    fn parse_text(bytes: &[u8]) -> Result<Self, Error> {
        let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
        let mut lines = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let next = |line: Option<&str>, word: &str| {
            line.and_then(|s| s.split_ascii_whitespace().next())
                .is_some_and(|s| s.eq_ignore_ascii_case(word))
        };
        if !next(lines.next(), "solid") {
            return Err(Error::Invalid);
        }
        let mut triangles = Vec::new();
        while let Some(line) = lines.next() {
            if next(Some(line), "endsolid") {
                if triangles.is_empty() || lines.next().is_some() {
                    return Err(Error::Invalid);
                }
                return Ok(Self::Triangles(triangles));
            }
            if triangles.len() == MAX_TRIANGLES {
                return Err(Error::MeshLimit);
            }
            parse_vector(line, &["facet", "normal"])?;
            require(lines.next(), &["outer", "loop"])?;
            let mut vertices = [[0.; 3]; 3];
            for v in &mut vertices {
                *v = parse_vector(lines.next().ok_or(Error::Invalid)?, &["vertex"])?;
            }
            require(lines.next(), &["endloop"])?;
            require(lines.next(), &["endfacet"])?;
            triangles.try_reserve(1).map_err(|_| Error::Memory)?;
            triangles.push(Triangle {
                vertices,
                color: None,
            });
        }
        Err(Error::Invalid)
    }

    pub fn visit(&self, mut f: impl FnMut(Triangle)) -> Result<(), Error> {
        match self {
            Self::Triangles(faces) => faces.iter().copied().for_each(f),
            Self::Indexed(mesh) => mesh.visit(f),
            Self::Picture(_) => return Err(Error::BadFrame),
            Self::Binary { records, base } => {
                for record in records.as_chunks::<RECORD>().0 {
                    f(decode(&record[12..], *base)?);
                }
            }
            Self::Streamed { blocks, base } => {
                for record in blocks.iter().flatten() {
                    f(decode(record, *base)?);
                }
            }
        }
        Ok(())
    }
}

fn require(line: Option<&str>, prefix: &[&str]) -> Result<(), Error> {
    let mut words = line.ok_or(Error::Invalid)?.split_ascii_whitespace();
    for keyword in prefix {
        if !words
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(keyword))
        {
            return Err(Error::Invalid);
        }
    }
    if words.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn parse_vector(line: &str, prefix: &[&str]) -> Result<Point, Error> {
    let mut words = line.split_ascii_whitespace();
    for keyword in prefix {
        if !words
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(keyword))
        {
            return Err(Error::Invalid);
        }
    }
    let mut point = [0.; 3];
    for value in &mut point {
        let v = words
            .next()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .ok_or(Error::Invalid)?;
        *value = v.into();
    }
    if words.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const TEXT: &str = "solid A\nfacet normal 0 0 1\nouter loop\n vertex 0 0 0\nvertex 2e-24 0 0\nvertex 0 2e-24 0\nendloop\nendfacet\nendsolid A";

    #[test]
    fn text_rejects_nonfinite_truncated_and_empty() {
        assert!(Model::parse(TEXT.as_bytes()).is_ok());
        for data in [
            String::new(),
            TEXT.replace("2e-24", "NaN"),
            TEXT.replace("endfacet", ""),
            TEXT.replace("endsolid A", ""),
        ] {
            assert!(Model::parse(data.as_bytes()).is_err());
        }
    }

    #[test]
    fn large_text_keeps_its_prefix_and_does_not_consume_the_next_message() {
        let last = (HEADER + RECORD * MAX_TRIANGLES) as u32;
        assert_eq!(last, 50_000_084);
        assert!(!large(last - RECORD as u32));
        assert!(!large(last));
        assert!(!large(last + 1));
        assert!(large(last + RECORD as u32));
        assert!(!large(96 << 20));
        assert!(large(wumo_core::MESH_LIMIT as u32 + 1));
        let mut stream = TEXT.as_bytes().chain(&b"NEXT"[..]);
        let model = Model::read_large(&mut stream, TEXT.len() as u32).unwrap();
        assert!(matches!(model, Model::Triangles(ref v) if v.len() == 1));
        assert_eq!(crate::read::<4>(&mut stream), Ok(*b"NEXT"));
        let mut short = TEXT.as_bytes();
        assert!(matches!(
            Model::read_large(&mut short, (TEXT.len() + 1) as u32),
            Err(Error::Truncated)
        ));
        let mut too_big = TEXT.as_bytes();
        assert!(matches!(
            Model::read_large(&mut too_big, wumo_core::MESH_LIMIT as u32 + 1),
            Err(Error::MeshLimit)
        ));
        assert_eq!(too_big.len(), TEXT.len() - HEADER);
    }

    #[test]
    #[ignore = "Реальные размеры на границе потокового чтения, запускать в Release"]
    fn large_binary_and_ascii_with_equal_lengths() {
        let count = MAX_TRIANGLES + 1;
        let len = (HEADER + RECORD * count) as u32;
        let mut header = [0; HEADER];
        header[..5].copy_from_slice(b"solid");
        header[80..].copy_from_slice(&(count as u32).to_le_bytes());
        let mut stream = header
            .as_slice()
            .chain(std::io::repeat(0).take((count * RECORD) as u64))
            .chain(&b"NEXT"[..]);
        let binary = Model::read_large(&mut stream, len).unwrap();
        assert_eq!(crate::read::<4>(&mut stream), Ok(*b"NEXT"));
        let Model::Streamed { blocks, .. } = binary else {
            panic!("Ожидаются блоки")
        };
        assert_eq!(blocks.iter().map(Vec::len).sum::<usize>(), count);
        assert!(blocks.iter().all(|block| block.len() <= BATCH));
        drop(blocks);
        let mut stream = TEXT
            .as_bytes()
            .chain(std::io::repeat(b' ').take(u64::from(len) - TEXT.len() as u64))
            .chain(&b"NEXT"[..]);
        let text = Model::read_large(&mut stream, len).unwrap();
        assert!(matches!(text, Model::Triangles(ref v) if v.len() == 1));
        assert_eq!(crate::read::<4>(&mut stream), Ok(*b"NEXT"));
        println!(
            "PASS STL bytes={len} binary={count} packed={} text=1 boundary=ok",
            count * PACKED
        );
    }

    #[test]
    fn streamed_records_preserve_order_color_and_next_command() {
        let count = BATCH * 2 + 1;
        let mut bytes = vec![0u8; 84 + RECORD * count];
        bytes[..10].copy_from_slice(b"COLOR=\x10\x20\x30\xff");
        bytes[80..84].copy_from_slice(&(count as u32).to_le_bytes());
        for (i, face) in bytes[84..]
            .as_chunks_mut::<RECORD>()
            .0
            .iter_mut()
            .enumerate()
        {
            face[12..16].copy_from_slice(&(i as f32).to_le_bytes());
            face[48..].copy_from_slice(&((i as u16) | 0x8000).to_le_bytes());
        }
        let len = bytes.len() as u32;
        let mut stream = bytes.as_slice().chain(&b"NEXT"[..]);
        let model = Model::read_large(&mut stream, len).unwrap();
        assert_eq!(crate::read::<4>(&mut stream), Ok(*b"NEXT"));
        let mut n = 0;
        model
            .visit(|t| {
                assert_eq!(t.vertices[0][0], n as f64);
                assert_eq!(t.color, Some(0x102030));
                n += 1;
            })
            .unwrap();
        assert_eq!(n, count);
        assert!(matches!(
            Model::read_large(&mut &bytes[..bytes.len() - 1], len),
            Err(Error::Truncated)
        ));
        assert!(matches!(
            Model::read_large(&mut &bytes[..], len - 1),
            Err(Error::Invalid)
        ));
        let last = bytes.len() - 6;
        bytes[last..last + 4].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert_eq!(
            Model::read_large(&mut &bytes[..], len)
                .unwrap()
                .visit(|_| {}),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn binary_solid_and_color_formats() {
        let mut data = [0u8; 134];
        data[..5].copy_from_slice(b"solid");
        data[80] = 1;
        data[132..].copy_from_slice(&0xfc00u16.to_le_bytes());
        Model::parse(&data)
            .unwrap()
            .visit(|t| assert_eq!(t.color, Some(0xff0000)))
            .unwrap();
        data[..10].copy_from_slice(b"COLOR=\x01\x02\x03\xff");
        Model::parse(&data)
            .unwrap()
            .visit(|t| assert_eq!(t.color, Some(0x010203)))
            .unwrap();
        data[132..].copy_from_slice(&31u16.to_le_bytes());
        Model::parse(&data)
            .unwrap()
            .visit(|t| assert_eq!(t.color, Some(0xff0000)))
            .unwrap();
        for end in 0..data.len() {
            assert!(Model::parse(&data[..end]).is_err());
        }
        data[96..100].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            Model::parse(&data).unwrap().visit(|_| {}),
            Err(Error::Invalid)
        );
        data[80..84].fill(255);
        assert!(Model::parse(&data).is_err());
    }
}
