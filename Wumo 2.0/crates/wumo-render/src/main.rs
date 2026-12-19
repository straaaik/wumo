//! Эксперимент M0. Родитель стенда передаёт поток после подключения Job Object.
//! У процесса нет команды открытия пути, доступа к профилю и системной интеграции.
#![forbid(unsafe_code)]
mod archive;
mod gltf;
mod mesh;
mod picture;
mod raster;
mod solid;
mod stl;
#[cfg(test)]
mod tests;
mod three_mf;

use raster::View;
use std::io::{self, Read, Write};
use std::time::Instant;
use stl::Model;
use wumo_core::MeshFormat;
use wumo_core::ipc::{CONFIRM_SOURCE, CONFIRMED_MESH, CONFIRMED_PICTURE};
use wumo_core::ipc::{CONFIRM_TIMED, CONFIRMED_TIMED};

use wumo_core::ipc::{CONFIRM, CONFIRMED, FRAME, MAX_EXTENSION, OPEN, OPEN_EXT, VERSION, header};
const VIEW_SIZE: u32 = 32;
#[cfg(test)]
const STL_LIMIT: u32 = wumo_core::STL_LIMIT as u32;

use wumo_core::ipc::RenderError as Error;

fn read<const N: usize>(input: &mut impl Read) -> Result<[u8; N], Error> {
    let mut buffer = [0; N];
    input
        .read_exact(&mut buffer)
        .map_err(|_| Error::Truncated)?;
    Ok(buffer)
}

fn model_header(input: &mut impl Read, op: u16, length: u32) -> Result<(MeshFormat, u32), Error> {
    let (size, prefix) = match op {
        OPEN => (4, 0),
        OPEN_EXT if length >= 1 => (read::<1>(input)?[0] as usize, 1),
        _ => return Err(Error::BadFrame),
    };
    let fixed = VIEW_SIZE + prefix + size as u32 + 4;
    if !(2..=MAX_EXTENSION).contains(&size) || length < fixed {
        return Err(Error::BadFrame);
    }
    let mut name = [0; MAX_EXTENSION];
    input
        .read_exact(&mut name[..size])
        .map_err(|_| Error::Truncated)?;
    let suffix = name[..size].strip_prefix(b".").ok_or(Error::BadFrame)?;
    let len = u32::from_le_bytes(read(input)?);
    if length - fixed != len {
        return Err(Error::BadFrame);
    }
    Ok((MeshFormat::for_input(suffix, u64::from(len))?, len))
}

fn view(input: &mut impl Read, three_mf: bool) -> Result<(View, bool), Error> {
    let mut word = || read(input).map(u32::from_le_bytes);
    let mut parameter = || word().map(|n| f64::from(n as i32) / 1000.);
    let yaw = parameter()?;
    let pitch = parameter()?;
    let zoom = parameter()?;
    let light = parameter()?;
    let margin = parameter()?;
    let size = word()? as usize;
    let color = word()?;
    let flags = word()?;
    if flags > if three_mf { 3 } else { 1 } {
        return Err(Error::BadFrame);
    }
    Ok((
        View {
            size,
            yaw,
            pitch,
            zoom,
            light,
            margin,
            color,
            source_colors: flags & 1 != 0,
        },
        flags & 2 == 0,
    ))
}

fn reply(out: &mut impl Write, id: u32, status: u32, size: u32, pixels: &[u8]) -> io::Result<()> {
    let bytes = pixels.len() as u32;
    out.write_all(&(24 + bytes).to_le_bytes())?;
    out.write_all(&VERSION.to_le_bytes())?;
    out.write_all(&0x8000u16.to_le_bytes())?;
    // BGRA8, строки сверху вниз, прозрачный фон.
    for value in [id, status, size, size, size * 4, 1, bytes] {
        out.write_all(&value.to_le_bytes())?;
    }
    out.write_all(pixels)?;
    out.flush()
}

fn run(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let source = std::cell::OnceCell::new();
    let mut model = None;
    let mut unconfirmed = None;
    let mut stages = [0u64; 3];
    loop {
        let mut prefix = [0u8; 12];
        if input.read(&mut prefix[..1])? == 0 {
            return Ok(());
        }
        if input.read_exact(&mut prefix[1..]).is_err() {
            return reply(&mut output, 0, Error::Truncated as u32, 0, &[]);
        }
        let mut fields = &prefix[..];
        let length = u32::from_le_bytes(read(&mut fields).unwrap());
        let version = u16::from_le_bytes(read(&mut fields).unwrap());
        let op = u16::from_le_bytes(read(&mut fields).unwrap());
        let id = u32::from_le_bytes(read(&mut fields).unwrap());
        // Клиент M0 умеет только OPEN и FRAME. Новый клиент подтверждает
        // границу после каждого корректного кадра до его публикации.
        if matches!(op, CONFIRM | CONFIRM_TIMED | CONFIRM_SOURCE) {
            if prefix != header(0, op, id) || unconfirmed.take() != Some(id) {
                return reply(&mut output, id, Error::BadFrame as u32, 0, &[]);
            }
            if op == CONFIRM_TIMED {
                output.write_all(&header(24, CONFIRMED_TIMED, id))?;
                for elapsed in stages {
                    output.write_all(&elapsed.to_le_bytes())?;
                }
            } else if op == CONFIRM_SOURCE {
                let kind = if matches!(model, Some(Model::Picture(_))) {
                    CONFIRMED_PICTURE
                } else {
                    CONFIRMED_MESH
                };
                output.write_all(&header(0, kind, id))?;
            } else {
                output.write_all(&header(0, CONFIRMED, id))?;
            }
            output.flush()?;
            continue;
        }
        let result = (|| {
            if version != VERSION {
                return Err(Error::BadFrame);
            }
            stages = [0; 3];
            let camera = match op {
                OPEN | OPEN_EXT if model.is_none() => {
                    let (format, len) = model_header(&mut input, op, length)?;
                    let (camera, prefer_image) = view(&mut input, format == MeshFormat::ThreeMf)?;
                    let start = Instant::now();
                    model = Some(if format == MeshFormat::Stl && stl::large(len) {
                        // У крупного STL чтение и разбор совмещены.
                        let model = Model::read_large(&mut input, len)?;
                        stages[0] = start.elapsed().as_nanos() as u64;
                        model
                    } else {
                        // Для несмещаемого IStream пропускаем середину через
                        // ограниченный Reader. В памяти только два края и байт границы.
                        let keep = if format == MeshFormat::GCode {
                            (len as usize).min(picture::SCAN * 2 + 1)
                        } else {
                            len as usize
                        };
                        let mut bytes = Vec::new();
                        bytes.try_reserve_exact(keep).map_err(|_| Error::Memory)?;
                        bytes.resize(keep, 0);
                        let skip = u64::from(len) - keep as u64;
                        if skip > 0 {
                            input
                                .read_exact(&mut bytes[..picture::SCAN])
                                .map_err(|_| Error::Truncated)?;
                            if io::copy(&mut input.by_ref().take(skip), &mut io::sink())
                                .map_err(|_| Error::Truncated)?
                                != skip
                            {
                                return Err(Error::Truncated);
                            }
                            input
                                .read_exact(&mut bytes[picture::SCAN..])
                                .map_err(|_| Error::Truncated)?;
                        } else {
                            input.read_exact(&mut bytes).map_err(|_| Error::Truncated)?;
                        }
                        let received = Instant::now();
                        stages[0] = (received - start).as_nanos() as u64;
                        let model = match format {
                            MeshFormat::Stl => {
                                source.set(bytes).map_err(|_| Error::BadFrame)?;
                                Model::parse(source.get().ok_or(Error::BadFrame)?)?
                            }
                            MeshFormat::Obj => Model::Indexed(mesh::obj(&bytes)?),
                            MeshFormat::Ply => Model::Indexed(mesh::ply(&bytes)?),
                            MeshFormat::Glb | MeshFormat::Gltf => {
                                Model::Triangles(gltf::parse(&bytes, format == MeshFormat::Glb)?)
                            }
                            MeshFormat::ThreeMf => three_mf::open(&bytes, prefer_image)?,
                            MeshFormat::Fusion
                            | MeshFormat::FusionAssembly
                            | MeshFormat::FreeCad
                            | MeshFormat::SolidPart
                            | MeshFormat::SolidAssembly
                            | MeshFormat::GCode => {
                                Model::Picture(picture::embedded(format, &bytes)?)
                            }
                        };
                        stages[1] = received.elapsed().as_nanos() as u64;
                        model
                    });
                    camera
                }
                FRAME if model.is_some() && length == VIEW_SIZE => view(&mut input, false)?.0,
                _ => return Err(Error::BadFrame),
            };
            let start = Instant::now();
            let pixels = camera.render(model.as_ref().ok_or(Error::BadFrame)?)?;
            stages[2] = start.elapsed().as_nanos() as u64;
            Ok((camera.size as u32, pixels))
        })();
        match result {
            Ok((size, pixels)) => {
                reply(&mut output, id, 0, size, &pixels)?;
                unconfirmed = Some(id);
            }
            Err(error) => return reply(&mut output, id, error as u32, 0, &[]),
        }
    }
}

fn main() -> io::Result<()> {
    run(io::stdin().lock(), io::stdout().lock())
}
