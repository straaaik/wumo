//! Встроенные изображения. Максимум один декодированный кадр в сеансе модели.
use crate::{Error, archive::Archive};
use base64::{Engine, engine::general_purpose::STANDARD};
use wumo_core::MeshFormat;
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

pub const MAX_IMAGE: usize = 8 << 20;
pub const SCAN: usize = wumo_core::GCODE_SCAN;
const MAX_NESTED: usize = 64 << 20;
const MAX_METADATA: usize = 256 << 10;

pub struct Picture {
    width: usize,
    height: usize,
    // RGBA с предварительно умноженной альфой, чтобы прозрачные пиксели
    // не меняли цвет соседей при интерполяции.
    pixels: Vec<u8>,
}

pub(crate) fn dimensions(width: usize, height: usize) -> Result<(), Error> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 || width * height > 8_000_000 {
        return Err(Error::Limit);
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<Picture, Error> {
    if bytes.len() > MAX_IMAGE {
        return Err(Error::Limit);
    }
    let (width, height, pixels) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_limits(png::Limits { bytes: 64 << 20 });
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|_| Error::Invalid)?;
        let w = reader.info().width as usize;
        let h = reader.info().height as usize;
        dimensions(w, h)?;
        if reader.info().animation_control.is_some() {
            return Err(Error::Invalid);
        }
        let mut buffer = vec![0; reader.output_buffer_size().ok_or(Error::Limit)?];
        let frame = reader.next_frame(&mut buffer).map_err(|_| Error::Invalid)?;
        reader.finish().map_err(|_| Error::Invalid)?;
        if frame.width as usize != w
            || frame.height as usize != h
            || frame.bit_depth != png::BitDepth::Eight
        {
            return Err(Error::Invalid);
        }
        let rgba = match frame.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::Rgb => buffer
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::Grayscale => buffer.iter().flat_map(|&v| [v, v, v, 255]).collect(),
            png::ColorType::GrayscaleAlpha => buffer
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            _ => return Err(Error::Invalid),
        };
        (w, h, rgba)
    } else if bytes.starts_with(&[255, 216]) {
        let options = DecoderOptions::default()
            .set_max_width(4096)
            .set_max_height(4096)
            .jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        decoder.decode_headers().map_err(|_| Error::Invalid)?;
        let info = decoder.info().ok_or(Error::Invalid)?;
        let (w, h) = (info.width as usize, info.height as usize);
        dimensions(w, h)?;
        (w, h, decoder.decode().map_err(|_| Error::Invalid)?)
    } else {
        return Err(Error::Invalid);
    };
    from_rgba(width, height, pixels)
}

pub(crate) fn from_rgba(
    width: usize,
    height: usize,
    mut pixels: Vec<u8>,
) -> Result<Picture, Error> {
    dimensions(width, height)?;
    if pixels.len() != width * height * 4 {
        return Err(Error::Invalid);
    }
    if !pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
        return Err(Error::NoPreview);
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(p[3]);
        for v in &mut p[..3] {
            *v = ((u16::from(*v) * alpha + 127) / 255) as u8;
        }
    }
    Ok(Picture {
        width,
        height,
        pixels,
    })
}

impl Picture {
    pub fn draw(&self, size: usize, margin: f64, zoom: f64) -> Result<Vec<u8>, Error> {
        let mut out = vec![0; size * size * 4];
        let scale = size as f64 * (1. - 2. * margin) * zoom / self.width.max(self.height) as f64;
        let axis = |p: usize, len: usize| {
            let coord = (p as f64 + 0.5 - size as f64 / 2.) / scale + len as f64 / 2.;
            if coord < 0. || coord >= len as f64 {
                return None;
            }
            let n = (coord - 0.5).max(0.);
            let a = n as usize;
            Some((a, (a + 1).min(len - 1), n.fract()))
        };
        let pixel =
            |x: usize, y: usize, c: usize| f64::from(self.pixels[(y * self.width + x) * 4 + c]);
        for y in 0..size {
            let Some((a, b, fy)) = axis(y, self.height) else {
                continue;
            };
            for x in 0..size {
                let Some((l, r, fx)) = axis(x, self.width) else {
                    continue;
                };
                for (j, c) in [2, 1, 0, 3].into_iter().enumerate() {
                    let row = |i| pixel(l, i, c) * (1. - fx) + pixel(r, i, c) * fx;
                    out[(y * size + x) * 4 + j] = (row(a) * (1. - fy) + row(b) * fy).round() as u8;
                }
            }
        }
        if !out.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
            return Err(Error::NoPreview);
        }
        Ok(out)
    }
}

fn fusion(archive: &Archive<'_>) -> Result<Picture, Error> {
    let primary = "fusionassetname[active]/previews/small.png";
    let paths = archive
        .names()
        .filter(|&p| p != primary && p.ends_with("[active]/previews/small.png"))
        .take(4);
    let mut error = Error::NoPreview;
    for path in std::iter::once(primary).chain(paths) {
        match archive.read(path, MAX_IMAGE).and_then(|b| decode(&b)) {
            Ok(picture) => return Ok(picture),
            Err(Error::NoPreview) => (),
            Err(e) => error = e,
        }
    }
    Err(error)
}

fn assembly(archive: &Archive<'_>) -> Result<Picture, Error> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        root: Option<String>,
    }
    let root = match archive.read("Manifest.json", MAX_METADATA) {
        Ok(doc) => {
            serde_json::from_slice::<Manifest>(&doc)
                .map_err(|_| Error::Invalid)?
                .root
        }
        Err(Error::NoPreview) => None,
        Err(e) => return Err(e),
    };
    let mut designs = archive.names().filter(|s| s.ends_with(".f3d"));
    let selected = if let Some(root) = root.filter(|s| s.to_ascii_lowercase().ends_with(".f3d")) {
        crate::archive::name(&root)?
    } else {
        let only = designs.next().ok_or(Error::NoPreview)?;
        if designs.next().is_some() {
            return Err(Error::NoPreview);
        }
        only.to_owned()
    };
    let nested = archive.read(&selected, MAX_NESTED)?;
    fusion(&Archive::parse(&nested)?)
}

fn scan(block: &[u8], best: &mut Option<Picture>, attempts: &mut usize) {
    let mut tag = None;
    let mut payload = Vec::new();
    for line in block.split(|b| matches!(*b, b'\r' | b'\n')) {
        if line.is_empty() {
            continue;
        }
        let Some(text) = line.trim_ascii_start().strip_prefix(b";") else {
            tag = None;
            continue;
        };
        let text = text.trim_ascii();
        if let Some(marker) = [b"thumbnail".as_slice(), b"thumbnail_PNG", b"thumbnail_JPG"]
            .into_iter()
            .find(|&m| {
                text.get(..m.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(m))
                    && text
                        .get(m.len()..m.len() + 7)
                        .is_some_and(|s| s.eq_ignore_ascii_case(b" begin "))
            })
        {
            tag = Some(marker);
            payload.clear();
            continue;
        }
        let Some(prefix) = tag else { continue };
        if text.len() != prefix.len() + 4
            || !text[..prefix.len()].eq_ignore_ascii_case(prefix)
            || !text[prefix.len()..].eq_ignore_ascii_case(b" end")
        {
            payload.extend(text.iter().copied().filter(|b| !b.is_ascii_whitespace()));
            continue;
        }
        tag = None;
        if *attempts == 0 {
            break;
        }
        if let Ok(bytes) = STANDARD.decode(&payload) {
            *attempts -= 1;
            if let Ok(pic) = decode(&bytes)
                && best
                    .as_ref()
                    .is_none_or(|p| p.width * p.height < pic.width * pic.height)
            {
                *best = Some(pic);
            }
        }
    }
}

pub fn gcode(bytes: &[u8]) -> Result<Picture, Error> {
    let mut best = None;
    let mut attempts = 32;
    if bytes.len() <= SCAN * 2 {
        scan(bytes, &mut best, &mut attempts);
    } else {
        let head = &bytes[..SCAN];
        let tail = &bytes[bytes.len() - SCAN - 1..];
        let newline = |&b: &u8| b == b'\n' || b == b'\r';
        if let Some(i) = head.iter().rposition(newline) {
            scan(&head[..i], &mut best, &mut attempts);
        }
        if let Some(i) = tail.iter().position(newline) {
            attempts = 32;
            scan(&tail[i + 1..], &mut best, &mut attempts);
        }
    }
    best.ok_or(Error::NoPreview)
}

pub fn embedded(format: MeshFormat, bytes: &[u8]) -> Result<Picture, Error> {
    if format == MeshFormat::GCode {
        return gcode(bytes);
    }
    if matches!(format, MeshFormat::SolidPart | MeshFormat::SolidAssembly) {
        return crate::solid::open(bytes);
    }
    let archive = Archive::parse(bytes)?;
    match format {
        MeshFormat::Fusion => fusion(&archive),
        MeshFormat::FusionAssembly => assembly(&archive),
        MeshFormat::FreeCad => decode(&archive.read("thumbnails/thumbnail.png", MAX_IMAGE)?),
        _ => Err(Error::BadFrame),
    }
}
