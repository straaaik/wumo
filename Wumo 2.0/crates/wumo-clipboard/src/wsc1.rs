//! Представление WSC1 по HistoryJournal.cs версии 1.1.0.
//! Нет доступа к профилю, файловой системе, DPAPI и регистрации форматов.
//! Оболочка содержит уже защищённые блоки. Расшифрованные записи занимают
//! память вызывающей стороны и разбираются по ссылке, без копий содержимого.

pub const FILE_LIMIT: usize = 98 << 20;
pub const ITEM_LIMIT: usize = 64 << 20;
pub const COUNT_LIMIT: usize = 30;
const PAYLOAD_LIMIT: usize = 1200;
const PATH_LIMIT: usize = ITEM_LIMIT / 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Invalid,
    Truncated,
    Limit,
    Memory,
    Trailing,
}
type Result<T> = std::result::Result<T, Error>;

pub use wumo_core::privacy::Kind;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format<'a> {
    Standard(u32),
    Named(&'a str),
}

#[derive(PartialEq, Eq)]
pub struct Part<'a> {
    pub format: Format<'a>,
    pub index: i32,
    pub stream: bool,
    pub data: &'a [u8],
}

#[derive(PartialEq, Eq)]
pub struct Entry<'a> {
    pub kind: Kind,
    /// Сохраняем полные 64 бита DateTime.ToBinary(), включая признаки Kind.
    pub time_binary: i64,
    pub copies: i32,
    pub key: &'a str,
    pub label: &'a str,
    pub preview: &'a str,
    pub incomplete: bool,
    pub paths: Vec<&'a str>,
    pub image: Option<usize>,
    pub parts: Vec<Part<'a>>,
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        if data.len() > FILE_LIMIT {
            return Err(Error::Limit);
        }
        Ok(Self(data))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        self.0.split_off(..n).ok_or(Error::Truncated)
    }

    fn number<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| Error::Truncated)
    }

    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.number()?))
    }

    fn flag(&mut self) -> Result<bool> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Invalid),
        }
    }

    fn count(&mut self, max: usize) -> Result<usize> {
        let n = usize::try_from(self.int()?).map_err(|_| Error::Invalid)?;
        if n > max {
            return Err(Error::Limit);
        }
        Ok(n)
    }

    fn block(&mut self, max: usize) -> Result<&'a [u8]> {
        let len = self.count(max)?;
        self.take(len)
    }

    fn string(&mut self) -> Result<&'a str> {
        // BinaryWriter кодирует длину UTF-8 в байтах семибитными группами.
        let mut len = 0usize;
        for shift in [0, 7, 14, 21, 28] {
            let b = self.take(1)?[0];
            if (shift == 28 && b > 7) || (shift > 0 && b == 0) {
                return Err(Error::Invalid);
            }
            len |= usize::from(b & 0x7f) << shift;
            if b < 0x80 {
                if len > FILE_LIMIT {
                    return Err(Error::Limit);
                }
                return std::str::from_utf8(self.take(len)?).map_err(|_| Error::Invalid);
            }
        }
        Err(Error::Invalid)
    }

    fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::Trailing)
        }
    }
}

pub fn protected_blocks(data: &[u8]) -> Result<Vec<&[u8]>> {
    let mut input = Input::new(data)?;
    if input.take(4)? != b"WSC1" {
        return Err(Error::Invalid);
    }
    let count = input.count(COUNT_LIMIT)?;
    let mut blocks = Vec::with_capacity(count);
    for _ in 0..count {
        let block = input.block(FILE_LIMIT)?;
        if block.is_empty() {
            return Err(Error::Invalid);
        }
        blocks.push(block);
    }
    input.finish()?;
    Ok(blocks)
}

impl Format<'_> {
    fn check(&self) -> Result<()> {
        match self {
            Self::Standard(1..=0xbfff) => Ok(()),
            Self::Named(s) if !s.is_empty() && !s.contains('\0') => Ok(()),
            _ => Err(Error::Invalid),
        }
    }
}

impl<'a> Entry<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut input = Input::new(data)?;
        let kind = match input.int()? {
            1 => Kind::Text,
            2 => Kind::Image,
            4 => Kind::Files,
            8 => Kind::Other,
            _ => return Err(Error::Invalid),
        };
        let time_binary = i64::from_le_bytes(input.number()?);
        let copies = input.int()?.max(1);
        let key = input.string()?;
        let label = input.string()?;
        let preview = input.string()?;
        let incomplete = input.flag()?;
        let count = input.count(PATH_LIMIT)?;
        if count > input.0.len().saturating_sub(8) {
            return Err(Error::Truncated);
        }
        let mut paths = Vec::new();
        for _ in 0..count {
            let path = input.string()?;
            paths.try_reserve(1).map_err(|_| Error::Memory)?;
            paths.push(path);
        }
        let count = input.count(PAYLOAD_LIMIT)?;
        let image = match input.int()? {
            -1 => None,
            n if (0..count as i32).contains(&n) => Some(n as usize),
            _ => return Err(Error::Invalid),
        };
        let mut parts = Vec::new();
        for _ in 0..count {
            let format = if input.flag()? {
                Format::Named(input.string()?)
            } else {
                Format::Standard(u32::from_le_bytes(input.number()?))
            };
            format.check()?;
            let part = Part {
                format,
                index: input.int()?,
                stream: input.flag()?,
                data: input.block(ITEM_LIMIT)?,
            };
            parts.try_reserve(1).map_err(|_| Error::Memory)?;
            parts.push(part);
        }
        input.finish()?;
        Ok(Self {
            kind,
            time_binary,
            copies,
            key,
            label,
            preview,
            incomplete,
            paths,
            image,
            parts,
        })
    }

    /// Буфер только для передачи в защиту записи. Не сохранять на диск.
    pub fn to_plain_bytes(&self) -> Result<Vec<u8>> {
        if self.copies < 1 || self.image.is_some_and(|i| i >= self.parts.len()) {
            return Err(Error::Invalid);
        }
        let mut out = Output(Vec::new());
        out.int(self.kind as i32)?;
        out.put(&self.time_binary.to_le_bytes())?;
        out.int(self.copies)?;
        for s in [self.key, self.label, self.preview] {
            out.string(s)?;
        }
        out.flag(self.incomplete)?;
        out.count(self.paths.len(), PATH_LIMIT)?;
        for path in &self.paths {
            out.string(path)?;
        }
        out.count(self.parts.len(), PAYLOAD_LIMIT)?;
        out.int(self.image.map_or(-1, |i| i as i32))?;
        for part in &self.parts {
            part.format.check()?;
            match part.format {
                Format::Standard(n) => {
                    out.flag(false)?;
                    out.put(&n.to_le_bytes())?;
                }
                Format::Named(name) => {
                    out.flag(true)?;
                    out.string(name)?;
                }
            }
            out.int(part.index)?;
            out.flag(part.stream)?;
            out.count(part.data.len(), ITEM_LIMIT)?;
            out.put(part.data)?;
        }
        Ok(out.0)
    }
}

struct Output(Vec<u8>);
impl Output {
    fn put(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > FILE_LIMIT - self.0.len() {
            return Err(Error::Limit);
        }
        self.0.try_reserve(data.len()).map_err(|_| Error::Memory)?;
        self.0.extend_from_slice(data);
        Ok(())
    }

    fn int(&mut self, value: i32) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    fn count(&mut self, n: usize, max: usize) -> Result<()> {
        if n > max {
            return Err(Error::Limit);
        }
        self.int(n as i32)
    }

    fn flag(&mut self, value: bool) -> Result<()> {
        self.put(&[u8::from(value)])
    }

    fn string(&mut self, s: &str) -> Result<()> {
        let mut len = s.len();
        if len > FILE_LIMIT {
            return Err(Error::Limit);
        }
        while len >= 128 {
            self.put(&[(len as u8) | 0x80])?;
            len >>= 7;
        }
        self.put(&[len as u8])?;
        self.put(s.as_bytes())
    }
}

pub fn wrap_protected(blocks: &[&[u8]]) -> Result<Vec<u8>> {
    let mut out = Output(Vec::new());
    out.put(b"WSC1")?;
    out.count(blocks.len(), COUNT_LIMIT)?;
    for block in blocks {
        if block.is_empty() {
            return Err(Error::Invalid);
        }
        out.count(block.len(), FILE_LIMIT)?;
        out.put(block)?;
    }
    Ok(out.0)
}

#[cfg(test)]
mod tests;
