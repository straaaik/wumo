//! Потоки PreviewPNG и Preview в документах SolidWorks.
//! Формат записей и ротация имени как в EmbeddedSolidWorks версии 1.1.0.
use crate::{
    Error,
    archive::unpack,
    picture::{self, MAX_IMAGE, Picture},
};

const MARK: &[u8] = b"\x14\0\x06\0\x08\0";
const SCAN: usize = 16 << 20;

// У обоих форматов поля читаются только после проверки длины заголовка.
fn dword(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn dib(data: &[u8]) -> Result<Picture, Error> {
    if !(40..=MAX_IMAGE).contains(&data.len()) {
        return Err(Error::Invalid);
    }
    // У обычного DIB 1×1 без префикса длина тоже может быть 40 + 4.
    let bytes = if data.len() >= 44
        && dword(data, 0) as usize == data.len() - 4
        && matches!(dword(data, 4), 40 | 108 | 124)
    {
        &data[4..]
    } else {
        data
    };
    let header = dword(bytes, 0) as usize;
    let width = dword(bytes, 4) as usize;
    let signed = dword(bytes, 8) as i32;
    let height = signed.unsigned_abs() as usize;
    picture::dimensions(width, height)?;
    let bits = usize::from(u16::from_le_bytes([bytes[14], bytes[15]]));
    let mode = dword(bytes, 16);
    let mut count = dword(bytes, 32) as usize;
    if !matches!(header, 40 | 108 | 124)
        || header > bytes.len()
        || bytes[12..14] != [1, 0]
        || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32)
        || !(mode == 0 || mode == 3 && matches!(bits, 16 | 32))
        || count > 256
    {
        return Err(Error::Invalid);
    }
    if bits <= 8 {
        if count == 0 {
            count = 1 << bits;
        }
        if count > 1 << bits {
            return Err(Error::Invalid);
        }
    }
    let masks = if mode == 3 {
        if bytes.len() < 52 {
            return Err(Error::Invalid);
        }
        let mut used = 0;
        let masks = [40, 44, 48].map(|off| dword(bytes, off));
        for mask in masks {
            if mask == 0 || bits == 16 && mask > 65535 || used & mask != 0 {
                return Err(Error::Invalid);
            }
            let value = mask >> mask.trailing_zeros();
            if value & value.wrapping_add(1) != 0 {
                return Err(Error::Invalid);
            }
            used |= mask;
        }
        masks
    } else if bits == 16 {
        [0x7c00, 0x3e0, 0x1f]
    } else {
        [0xff0000, 0xff00, 0xff]
    };
    let palette_at = header + if header == 40 && mode == 3 { 12 } else { 0 };
    let offset = palette_at + count * 4;
    let stride = (width * bits).div_ceil(32) * 4;
    let pixels = bytes
        .get(offset..offset + stride * height)
        .ok_or(Error::Invalid)?;
    let palette = &bytes[palette_at..offset];
    let mut result = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let start = if signed < 0 { y } else { height - 1 - y } * stride;
        let row = &pixels[start..start + stride];
        for x in 0..width {
            let rgb = match bits {
                1 | 4 | 8 => {
                    let shift = 8 - bits - ((x * bits) % 8);
                    let index = (usize::from(row[x * bits / 8]) >> shift) & ((1 << bits) - 1);
                    let color = palette
                        .get(index * 4..index * 4 + 4)
                        .ok_or(Error::Invalid)?;
                    [color[2], color[1], color[0]]
                }
                24 => [row[x * 3 + 2], row[x * 3 + 1], row[x * 3]],
                _ => {
                    let value = if bits == 16 {
                        u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]) as u32
                    } else {
                        dword(row, x * 4)
                    };
                    masks.map(|mask| {
                        let shift = mask.trailing_zeros();
                        let max = u64::from(mask >> shift);
                        ((u64::from((value & mask) >> shift) * 255 + max / 2) / max) as u8
                    })
                }
            };
            result.extend(rgb);
            // У BI_RGB старший байт зарезервирован, он не задаёт прозрачность.
            result.push(255);
        }
    }
    picture::from_rgba(width, height, result)
}

fn compound(data: &[u8]) -> Result<Picture, Error> {
    use wumo_win::compound::{Failure, previews};
    let error = |failure| match failure {
        Failure::Invalid => Error::Invalid,
        Failure::Limit => Error::Limit,
        Failure::Memory => Error::Memory,
        Failure::Missing => Error::NoPreview,
    };
    let [png, bitmap] = previews(data, MAX_IMAGE).map_err(error)?;
    let picture = png.map_err(error).and_then(|b| picture::decode(&b));
    picture.or_else(|first| {
        bitmap
            .map_err(error)
            .and_then(|b| dib(&b))
            .map_err(|other| {
                if other == Error::NoPreview {
                    first
                } else {
                    other
                }
            })
    })
}

pub fn open(data: &[u8]) -> Result<Picture, Error> {
    if data.starts_with(wumo_win::compound::SIGNATURE) {
        return compound(data);
    }
    let prefix = data.get(..64).ok_or(Error::Invalid)?;
    if !prefix.windows(MARK.len()).any(|s| s == MARK) {
        return Err(Error::NoPreview);
    }
    let rot = u32::from(prefix[7] & 7);
    let mut fallback = None;
    let mut invalid = false;
    let tail = data
        .len()
        .saturating_sub(SCAN)
        .max(SCAN - MARK.len() + 1)
        .min(data.len());
    for window in [0..data.len().min(SCAN), tail..data.len()] {
        let start = window.start;
        let mut attempts = 0;
        for (rel, _) in data[window]
            .windows(MARK.len())
            .enumerate()
            .filter(|(_, s)| *s == MARK)
            .take(32_768)
        {
            let record = &data[start + rel..];
            let Some(header) = record.get(..26) else {
                break;
            };
            let crc = dword(header, 10);
            let packed = dword(header, 14) as usize;
            let size = dword(header, 18) as usize;
            let n = dword(header, 22) as usize;
            let name = match n {
                7 => b"Preview".as_slice(),
                10 => b"PreviewPNG".as_slice(),
                _ => continue,
            };
            let Some(key) = record.get(26..26 + n) else {
                continue;
            };
            if !key
                .iter()
                .copied()
                .map(|b| b.rotate_left(rot))
                .eq(name.iter().copied())
            {
                continue;
            }
            invalid = true;
            if !(2..=MAX_IMAGE).contains(&packed)
                || !(24..=MAX_IMAGE).contains(&size)
                || (crc as usize == size * 2 && packed == size / 2)
            {
                continue;
            }
            let Some(payload) = record.get(26 + n..26 + n + packed) else {
                continue;
            };
            if n == 7 {
                fallback.get_or_insert((payload, size, crc));
            } else if attempts < 6 {
                attempts += 1;
                if let Ok(pic) =
                    unpack(payload, false, size, crc, MAX_IMAGE).and_then(|b| picture::decode(&b))
                {
                    return Ok(pic);
                }
            }
        }
    }
    if let Some((payload, size, crc)) = fallback {
        return dib(&unpack(payload, false, size, crc, MAX_IMAGE)?);
    }
    Err(if invalid {
        Error::Invalid
    } else {
        Error::NoPreview
    })
}
