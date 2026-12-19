//! Разбор FileGroupDescriptor и получение FileContents через адаптер источника.
//! Имена файлов остаются байтами. Создание файлов и обращение к путям исключены.
use crate::wsc1::{Format, ITEM_LIMIT, Part};
use std::io::Read;

pub const CAPTURE_LIMIT: usize = ITEM_LIMIT - 256 * 1024;
pub const FILES_LIMIT: usize = 1024;
const PREFIX: usize = 72;
const FLAG_ATTRIBUTES: u32 = 4;
const FLAG_SIZE: u32 = 64;
const DIRECTORY: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Unicode,
    Ansi,
}

impl Encoding {
    fn width(self) -> usize {
        PREFIX
            + match self {
                Self::Unicode => 520,
                Self::Ansi => 260,
            }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Medium {
    Stream,
    Global,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Descriptor,
    Limit,
    NoFiles,
    Memory,
}

pub struct Group {
    descriptor: Vec<u8>,
    encoding: Encoding,
    contents: Vec<Content>,
    incomplete: bool,
}

struct Content {
    index: i32,
    medium: Medium,
    data: Vec<u8>,
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

// Короткое чтение допустимо. Неполные данные потока при ошибке не возвращаем.
// HGLOBAL может иметь выравнивание после логического конца файла.
fn read_part(
    input: &mut dyn Read,
    medium: Medium,
    expected: Option<usize>,
    budget: usize,
) -> Result<Option<Vec<u8>>, Error> {
    let limit = expected.unwrap_or(budget);
    let mut data = Vec::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        if medium == Medium::Global && expected == Some(data.len()) {
            return Ok(Some(data));
        }
        let extra = usize::from(medium == Medium::Stream || expected.is_none());
        let request = (limit - data.len() + extra).min(buffer.len());
        let Ok(read) = input.read(&mut buffer[..request]) else {
            return Ok(None);
        };
        if read == 0 {
            return Ok(expected.is_none_or(|len| len == data.len()).then_some(data));
        }
        if read > request || read > limit - data.len() {
            return Ok(None);
        }
        data.try_reserve(read).map_err(|_| Error::Memory)?;
        data.extend_from_slice(&buffer[..read]);
    }
}

impl Group {
    /// Бюджет включает дескриптор и все полученные части. Сначала пробуем
    /// поток, затем глобальную память. Индекс -1 допустим только для одного файла.
    pub fn capture<R: Read>(
        bytes: &[u8],
        encoding: Encoding,
        remaining: usize,
        mut fetch: impl FnMut(i32, Medium) -> Option<R>,
    ) -> Result<Self, Error> {
        let count = word(bytes.get(..4).ok_or(Error::Descriptor)?) as usize;
        let width = encoding.width();
        if !(1..=FILES_LIMIT).contains(&count) || bytes.len() < 4 + count * width {
            return Err(Error::Descriptor);
        }
        let mut budget = remaining
            .min(CAPTURE_LIMIT)
            .checked_sub(bytes.len())
            .ok_or(Error::Limit)?;
        let mut descriptor = Vec::new();
        descriptor
            .try_reserve_exact(4 + count * width)
            .map_err(|_| Error::Memory)?;
        descriptor.extend_from_slice(&[0; 4]);
        let mut contents = Vec::new();
        contents
            .try_reserve_exact(count)
            .map_err(|_| Error::Memory)?;
        let mut kept = 0i32;
        for (index, record) in bytes[4..].chunks_exact(width).take(count).enumerate() {
            let flags = word(record);
            if flags & FLAG_ATTRIBUTES == 0 || word(&record[36..]) & DIRECTORY == 0 {
                let size = (flags & FLAG_SIZE != 0)
                    .then(|| ((word(&record[64..]) as usize) << 32) | word(&record[68..]) as usize);
                if size.is_some_and(|n| n > budget) {
                    continue;
                }
                let mut found = None;
                'attempt: for source_index in
                    [index as i32, -1]
                        .into_iter()
                        .take(if count == 1 { 2 } else { 1 })
                {
                    for medium in [Medium::Stream, Medium::Global] {
                        if let Some(mut input) = fetch(source_index, medium)
                            && let Some(data) = read_part(&mut input, medium, size, budget)?
                        {
                            found = Some(Content {
                                index: kept,
                                medium,
                                data,
                            });
                            break 'attempt;
                        }
                    }
                }
                let Some(content) = found else { continue };
                budget -= content.data.len();
                contents.push(content);
            }
            descriptor.extend_from_slice(record);
            kept += 1;
        }
        if kept == 0 {
            return Err(Error::NoFiles);
        }
        descriptor[..4].copy_from_slice(&kept.to_le_bytes());
        Ok(Self {
            descriptor,
            encoding,
            contents,
            incomplete: kept as usize != count,
        })
    }

    pub fn incomplete(&self) -> bool {
        self.incomplete
    }

    pub fn parts(&self) -> impl Iterator<Item = Part<'_>> {
        let descriptor = Part {
            format: Format::Named(match self.encoding {
                Encoding::Unicode => "FileGroupDescriptorW",
                Encoding::Ansi => "FileGroupDescriptor",
            }),
            index: -1,
            stream: false,
            data: &self.descriptor,
        };
        std::iter::once(descriptor).chain(self.contents.iter().map(|file| Part {
            format: Format::Named("FileContents"),
            index: file.index,
            stream: file.medium == Medium::Stream,
            data: &file.data,
        }))
    }
}

#[cfg(test)]
mod tests;
