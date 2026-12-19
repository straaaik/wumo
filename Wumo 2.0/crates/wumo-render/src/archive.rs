//! Чтение отдельных записей ZIP из памяти. Не извлекаем файлы на диск.
//! Подмножество APPNOTE 4.3.7, 4.3.12 и 4.3.16, методы Store и Deflate.
use crate::Error;
use flate2::{Decompress, FlushDecompress, Status};
use std::collections::BTreeMap;

const MAX_DIR: usize = 12 << 20;
const MAX_ENTRIES: usize = 16_000;

fn u16_at(bytes: &[u8], offset: usize) -> usize {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize
}
fn u32_at(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

pub fn name(path: &str) -> Result<String, Error> {
    if path.is_empty()
        || path.len() > 2048
        || path.contains(['\\', ':', '\0', '?', '#'])
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return Err(Error::Invalid);
    }
    Ok(path.to_ascii_lowercase())
}

struct Entry<'a> {
    data: &'a [u8],
    stored: bool,
    size: usize,
    crc: u32,
}

pub struct Archive<'a> {
    entries: BTreeMap<String, Entry<'a>>,
}

impl<'a> Archive<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        let start = data.len().saturating_sub(22 + 65535);
        let last = data.len().checked_sub(22).ok_or(Error::Invalid)?;
        let end = (start..=last)
            .rev()
            .find(|&at| {
                data[at..].starts_with(b"PK\x05\x06")
                    && at + 22 + u16_at(data, at + 20) == data.len()
            })
            .ok_or(Error::Invalid)?;
        let trailer = &data[end..];
        let count = u16_at(trailer, 10);
        let dir_len = u32_at(trailer, 12);
        let offset = u32_at(trailer, 16);
        if count > MAX_ENTRIES || dir_len > MAX_DIR {
            return Err(Error::Limit);
        }
        if u32_at(trailer, 4) != 0
            || count != u16_at(trailer, 8)
            || offset.checked_add(dir_len) != Some(end)
        {
            return Err(Error::Invalid);
        }
        let (body, rest) = data.split_at(offset);
        let mut dir = &rest[..dir_len];
        let mut entries = BTreeMap::new();
        let mut ranges = Vec::with_capacity(count);
        for _ in 0..count {
            let header = dir.get(..46).ok_or(Error::Invalid)?;
            if &header[..4] != b"PK\x01\x02" || u16_at(header, 34) != 0 {
                return Err(Error::Invalid);
            }
            let flags = u16_at(header, 8);
            let method = u16_at(header, 10);
            let crc = u32_at(header, 16) as u32;
            let compressed = u32_at(header, 20);
            let size = u32_at(header, 24);
            let n = u16_at(header, 28);
            let local = u32_at(header, 42);
            if flags & !0x80e != 0
                || !matches!(method, 0 | 8)
                || (method == 0 && compressed != size)
            {
                return Err(Error::Invalid);
            }
            let filename = dir.get(46..46 + n).ok_or(Error::Invalid)?;
            let text = std::str::from_utf8(filename).map_err(|_| Error::Invalid)?;
            let key = name(text.strip_suffix('/').unwrap_or(text))?;
            dir = dir
                .get(46 + n + u16_at(header, 30) + u16_at(header, 32)..)
                .ok_or(Error::Invalid)?;

            let record = body.get(local..).ok_or(Error::Invalid)?;
            let fields = record.get(..30).ok_or(Error::Invalid)?;
            if &fields[..4] != b"PK\x03\x04"
                || u16_at(fields, 6) != flags
                || u16_at(fields, 8) != method
                || u16_at(fields, 26) != n
                || record.get(30..30 + n) != Some(filename)
            {
                return Err(Error::Invalid);
            }
            if flags & 8 == 0
                && (u32_at(fields, 14) as u32 != crc
                    || u32_at(fields, 18) != compressed
                    || u32_at(fields, 22) != size)
            {
                return Err(Error::Invalid);
            }
            let begin = 30 + n + u16_at(fields, 28);
            let finish = begin.checked_add(compressed).ok_or(Error::Limit)?;
            let bytes = record.get(begin..finish).ok_or(Error::Invalid)?;
            ranges.push((local, local + finish));
            if text.ends_with('/') {
                continue;
            }
            if entries
                .insert(
                    key,
                    Entry {
                        data: bytes,
                        stored: method == 0,
                        size,
                        crc,
                    },
                )
                .is_some()
            {
                return Err(Error::Invalid);
            }
        }
        ranges.sort_unstable();
        if !dir.is_empty() || ranges.windows(2).any(|p| p[0].1 > p[1].0) {
            return Err(Error::Invalid);
        }
        Ok(Self { entries })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn read(&self, path: &str, limit: usize) -> Result<Vec<u8>, Error> {
        let entry = self.entries.get(&name(path)?).ok_or(Error::NoPreview)?;
        unpack(entry.data, entry.stored, entry.size, entry.crc, limit)
    }
}

pub(crate) fn unpack(
    data: &[u8],
    stored: bool,
    size: usize,
    crc: u32,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    if size > limit || (stored && size != data.len()) {
        return Err(Error::Limit);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size + 1)
        .map_err(|_| Error::Memory)?;
    if stored {
        bytes.extend_from_slice(data);
    } else {
        // Один лишний байт позволяет обнаружить ложный распакованный размер.
        bytes.resize(size + 1, 0);
        let mut decoder = Decompress::new(false);
        let status = decoder
            .decompress(data, &mut bytes, FlushDecompress::Finish)
            .map_err(|_| Error::Invalid)?;
        if status != Status::StreamEnd
            || decoder.total_in() != data.len() as u64
            || decoder.total_out() != size as u64
        {
            return Err(Error::Invalid);
        }
        bytes.truncate(size);
    }
    if crc32fast::hash(&bytes) != crc {
        return Err(Error::Invalid);
    }
    Ok(bytes)
}

#[cfg(test)]
pub(crate) fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    test_zip(entries, false)
}

#[cfg(test)]
pub(crate) fn test_zip(entries: &[(&str, &[u8])], stored: bool) -> Vec<u8> {
    use std::{borrow::Cow, io::Write};
    let mut body = Vec::new();
    let mut directory = Vec::new();
    for &(name, data) in entries {
        let packed = if stored {
            Cow::Borrowed(data)
        } else {
            let mut compressor =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            compressor.write_all(data).unwrap();
            Cow::Owned(compressor.finish().unwrap())
        };
        let offset = body.len() as u32;
        let mut fields = Vec::new();
        fields.extend([20, 0, 0, 0, if stored { 0 } else { 8 }, 0, 0, 0, 0, 0]);
        fields.extend(crc32fast::hash(data).to_le_bytes());
        fields.extend((packed.len() as u32).to_le_bytes());
        fields.extend((data.len() as u32).to_le_bytes());
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0; 2]);
        body.extend(b"PK\x03\x04");
        body.extend(&fields);
        body.extend(name.as_bytes());
        body.extend_from_slice(&packed);
        directory.extend(b"PK\x01\x02");
        directory.extend([20, 0]);
        directory.extend(&fields);
        directory.extend([0; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = body.len() as u32;
    body.extend(&directory);
    body.extend(b"PK\x05\x06");
    body.extend([0; 4]);
    for _ in 0..2 {
        body.extend((entries.len() as u16).to_le_bytes());
    }
    body.extend((directory.len() as u32).to_le_bytes());
    body.extend(start.to_le_bytes());
    body.extend([0; 2]);
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_paths_crc_and_lengths_are_checked() {
        let good = zip(&[("a/file", b"data")]);
        let archive = Archive::parse(&good).unwrap();
        assert_eq!(archive.read("A/FILE", 4).unwrap(), b"data");
        assert_eq!(archive.read("a/file", 3), Err(Error::Limit));
        for n in 0..good.len() {
            assert!(Archive::parse(&good[..n]).is_err());
        }
        for path in ["../a", "/a", "d:/a", "a\\b", "x//a", "a/../b", "./a"] {
            assert!(Archive::parse(&zip(&[(path, b"data")])).is_err());
        }
        assert!(Archive::parse(&zip(&[("a", b"1"), ("A", b"2")])).is_err());
        let mut damaged = good.clone();
        damaged[37] ^= 2;
        assert!(Archive::parse(&damaged).unwrap().read("a/file", 4).is_err());
        let mut size = good.clone();
        let dir = u32_at(&size, size.len() - 6);
        for n in [0u32, 3, 5, u32::MAX] {
            size[22..26].copy_from_slice(&n.to_le_bytes());
            size[dir + 24..dir + 28].copy_from_slice(&n.to_le_bytes());
            assert!(Archive::parse(&size).unwrap().read("a/file", 5).is_err());
        }
    }
}
