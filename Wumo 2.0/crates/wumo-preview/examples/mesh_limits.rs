//! Реальные строки OBJ и PLY через одноразовый процесс, без файлов моделей.
#![forbid(unsafe_code)]
use std::{env, io, path::Path, time::Instant};
use wumo_core::ipc::RenderError;
use wumo_preview::{MeshFormat, SIDE, View, render_mesh_stream_from};

fn model(format: MeshFormat, vertices: usize, faces: usize) -> Vec<u8> {
    let ply = format == MeshFormat::Ply;
    let mut bytes = Vec::with_capacity(vertices * 8 + faces * 8 + 512);
    if ply {
        bytes.extend(format!(
            "ply\nformat ascii 1.0\nelement vertex {vertices}\nproperty float x\nproperty float y\nproperty float z\nelement face {faces}\nproperty list uchar int vertex_indices\nend_header\n"
        ).as_bytes());
    }
    // Крупный треугольник для проверки видимости и маленький для повторов.
    // Держим площадь закраски в разумных пределах даже на миллионе граней.
    for point in [
        "0 0 0",
        "10 0 0",
        "0 10 0",
        "1 1 0",
        "1.001 1 0",
        "1 1.001 0",
    ] {
        if !ply {
            bytes.extend(b"v ");
        }
        bytes.extend(point.as_bytes());
        bytes.push(b'\n');
    }
    let padding = if ply {
        &b"0 0 0\n"[..]
    } else {
        &b"v 0 0 0\n"[..]
    };
    for _ in 6..vertices {
        bytes.extend_from_slice(padding);
    }
    bytes.extend(if ply { b"3 0 1 2\n" } else { b"f 1 2 3\n" });
    for _ in 1..faces {
        bytes.extend_from_slice(if ply { b"3 3 4 5\n" } else { b"f 4 5 6\n" });
    }
    bytes
}

struct NoRead;
impl io::Read for NoRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("Чтение потока после превышения лимита длины");
    }
}

fn check(worker: &Path) {
    for format in [MeshFormat::Obj, MeshFormat::Ply] {
        let size_error = render_mesh_stream_from(
            worker,
            NoRead,
            (128 << 20) + 1,
            format,
            View::default(),
            Instant::now(),
        )
        .unwrap_err();
        assert_eq!(size_error, "Размер потока модели вне допустимого диапазона");
    }
    println!("PASS stream_size=134217729 rejected_before_read=2");
    for (vertices, faces) in [
        (1_999_999, 1),
        (2_000_000, 1),
        (2_000_001, 1),
        (6, 1),
        (6, 999_999),
        (6, 1_000_000),
        (6, 1_000_001),
        (6, 1),
    ] {
        let over = vertices > 2_000_000 || faces > 1_000_000;
        let mut reference = None;
        for format in [MeshFormat::Obj, MeshFormat::Ply] {
            let bytes = model(format, vertices, faces);
            let len = bytes.len() as u64;
            let result = render_mesh_stream_from(
                worker,
                io::Cursor::new(bytes),
                len,
                format,
                View::default(),
                Instant::now(),
            );
            if over {
                assert_eq!(result.unwrap_err(), RenderError::PolygonLimit.message());
            } else {
                let pixels = result.unwrap();
                assert_eq!(pixels.len(), (SIDE * SIDE * 4) as usize);
                assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
                if let Some(other) = &reference {
                    assert!(other == &pixels, "Расхождение OBJ и PLY");
                } else {
                    reference = Some(pixels);
                }
            }
        }
        println!("PASS OBJ+PLY vertices={vertices} triangles={faces} limited={over}");
    }
}

fn main() -> io::Result<()> {
    let worker = env::args_os().nth(1).ok_or(io::ErrorKind::InvalidInput)?;
    check(&Path::new(&worker).canonicalize()?);
    println!("PASS T06 mesh_inputs=16 visible=12 rejected=4 matching_pairs=6");
    Ok(())
}
