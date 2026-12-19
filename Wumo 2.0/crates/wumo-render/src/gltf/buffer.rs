//! GLB 2.0 и встроенные буферы. Этот модуль принимает только байты, без базового пути.
use super::{Error, MAX_VERTICES};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::borrow::Cow;
use wumo_core::{GLTF_JSON_LIMIT, MESH_LIMIT};

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], Error> {
    let (value, rest) = input.split_at_checked(len).ok_or(Error::Truncated)?;
    *input = rest;
    Ok(value)
}

fn word(input: &mut &[u8]) -> Result<usize, Error> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into().unwrap()) as usize)
}

pub fn chunks(mut input: &[u8]) -> Result<(&[u8], Option<&[u8]>), Error> {
    let total = input.len();
    if take(&mut input, 4)? != b"glTF" || word(&mut input)? != 2 || word(&mut input)? != total {
        return Err(Error::Invalid);
    }
    let mut json = None;
    let mut payload = None;
    let mut count = 0;
    while !input.is_empty() {
        count += 1;
        if count > 33 {
            return Err(Error::Limit);
        }
        let length = word(&mut input)?;
        let tag = take(&mut input, 4)?;
        if !length.is_multiple_of(4) || (json.is_none() && tag != b"JSON") {
            return Err(Error::Invalid);
        }
        let bytes = take(&mut input, length)?;
        match tag {
            b"JSON" if count == 1 => json = Some(bytes),
            b"BIN\0" if payload.is_none() => payload = Some(bytes),
            b"JSON" | b"BIN\0" => return Err(Error::Invalid),
            _ => {}
        }
    }
    Ok((json.ok_or(Error::Invalid)?, payload))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Buffer {
    byte_length: usize,
    uri: Option<String>,
}

pub fn load<'a>(
    buffers: &[Buffer],
    payload: Option<&'a [u8]>,
) -> Result<Vec<Cow<'a, [u8]>>, Error> {
    let mut result = Vec::new();
    let mut decoded = 0u64;
    let mut embedded = 0;
    for (i, buffer) in buffers.iter().enumerate() {
        let len = buffer.byte_length;
        if len == 0 || len as u64 > MESH_LIMIT {
            return Err(Error::Invalid);
        }
        let bytes = if let Some(uri) = &buffer.uri {
            embedded += 1;
            if embedded > 32 {
                return Err(Error::Limit);
            }
            let (prefix, data) = uri.split_once(',').ok_or(Error::Invalid)?;
            if !prefix
                .get(..5)
                .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
                || !prefix
                    .rsplit_once(';')
                    .is_some_and(|(_, s)| s.eq_ignore_ascii_case("base64"))
            {
                return Err(Error::Invalid);
            }
            // JSON уже ограничен при входе. Никаких запросов к URI или соседним файлам.
            if data.len() as u64 > GLTF_JSON_LIMIT {
                return Err(Error::Limit);
            }
            let bytes = STANDARD.decode(data).map_err(|_| Error::Invalid)?;
            decoded += bytes.len() as u64;
            if decoded > MESH_LIMIT {
                return Err(Error::Limit);
            }
            if bytes.len() != len {
                return Err(Error::Invalid);
            }
            Cow::Owned(bytes)
        } else {
            let bytes = payload.ok_or(Error::Invalid)?;
            if i != 0 || !(len..=len + 3).contains(&bytes.len()) {
                return Err(Error::Invalid);
            }
            Cow::Borrowed(&bytes[..len])
        };
        result.push(bytes);
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BufferView {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
    sparse: Option<serde::de::IgnoredAny>,
}

#[derive(Clone, Copy)]
pub struct Values<'a> {
    bytes: &'a [u8],
    stride: usize,
    scalar: u32,
    pub count: usize,
}

#[derive(Clone, Copy)]
pub enum Role {
    Position,
    Index,
    Color,
}

impl Accessor {
    pub fn bind<'a>(
        &self,
        role: Role,
        views: &[BufferView],
        data: &'a [Cow<'_, [u8]>],
    ) -> Result<Values<'a>, Error> {
        if self.sparse.is_some() || self.count == 0 {
            return Err(Error::Invalid);
        }
        if self.count
            > match role {
                Role::Index => MAX_VERTICES * 3,
                _ => MAX_VERTICES,
            }
        {
            return Err(Error::PolygonLimit);
        }
        let scalar = self.component_type;
        let width = match (role, self.kind.as_str(), scalar) {
            (Role::Position, "VEC3", 5126) => 12,
            (Role::Index, "SCALAR", 5121 | 5123 | 5125) => scalar_bytes(scalar),
            (Role::Color, kind @ ("VEC3" | "VEC4"), 5121 | 5123 | 5126) => {
                scalar_bytes(scalar) * if kind == "VEC3" { 3 } else { 4 }
            }
            _ => return Err(Error::Invalid),
        };
        let view = views
            .get(self.buffer_view.ok_or(Error::Invalid)?)
            .ok_or(Error::Invalid)?;
        let stride = view.byte_stride.unwrap_or(width);
        let bytes = data
            .get(view.buffer)
            .and_then(|b| b.get(view.byte_offset..))
            .and_then(|b| b.get(..view.byte_length))
            .and_then(|b| b.get(self.byte_offset..))
            .ok_or(Error::Invalid)?;
        // Проверяем всю серию до вычисления смещений. Деление исключает переполнение.
        if stride < width || bytes.len() < width || self.count - 1 > (bytes.len() - width) / stride
        {
            return Err(Error::Invalid);
        }
        Ok(Values {
            bytes,
            stride,
            scalar,
            count: self.count,
        })
    }
}

fn scalar_bytes(kind: u32) -> usize {
    match kind {
        5121 => 1,
        5123 => 2,
        _ => 4,
    }
}

impl Values<'_> {
    // Порядковый номер проверен при обходе примитива. bind гарантирует длину строки.
    fn element(&self, index: usize) -> &[u8] {
        &self.bytes[index * self.stride..]
    }
    pub fn index(&self, index: usize) -> usize {
        let b = self.element(index);
        match self.scalar {
            5121 => b[0] as usize,
            5123 => u16::from_le_bytes(b[..2].try_into().unwrap()) as usize,
            _ => u32::from_le_bytes(b[..4].try_into().unwrap()) as usize,
        }
    }
    pub fn vector(&self, index: usize) -> Result<[f32; 3], Error> {
        let b = self.element(index);
        let v: [f32; 3] = std::array::from_fn(|i| {
            let b = &b[i * scalar_bytes(self.scalar)..];
            match self.scalar {
                5121 => f32::from(b[0]) / 255.,
                5123 => f32::from(u16::from_le_bytes(b[..2].try_into().unwrap())) / 65535.,
                _ => f32::from_le_bytes(b[..4].try_into().unwrap()),
            }
        });
        if !v.iter().all(|n| n.is_finite()) {
            return Err(Error::Invalid);
        }
        Ok(v)
    }
}
