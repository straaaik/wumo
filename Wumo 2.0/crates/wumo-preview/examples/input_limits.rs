//! T06. Реальный процесс получает только заголовок, без камеры и модели.
//! Проверяем предел длины входа независимо от выделения памяти декодером.
#![forbid(unsafe_code)]
use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};
use wumo_core::ipc::{OPEN_EXT, RenderError, header};
use wumo_win::{Job, Worker};

fn probe(worker: &Path, id: u32, ext: &str, len: u32, expected: RenderError) -> io::Result<()> {
    let job = Job::new()?;
    let mut child = Worker::spawn(worker.as_os_str(), job)?;
    let mut request = header(37 + ext.len() as u32 + len, OPEN_EXT, id).to_vec();
    request.push(ext.len() as u8);
    request.extend(ext.as_bytes());
    request.extend(len.to_le_bytes());
    child.input.write_all(&request)?;
    if expected == RenderError::Truncated {
        // Для допустимой длины рендер должен перейти к чтению камеры.
        // Закрываем вход заменой единственного пишущего конца канала.
        child.input = File::options().write(true).open("NUL")?;
    }
    // При раннем отказе вход открыт. Любое ожидание содержимого зависнет
    // до ограниченного ожидания на дескрипторе процесса и провалит тест.
    assert_eq!(child.exit_for_test()?, 0, "{ext} len={len}");
    let mut response = Vec::new();
    Read::by_ref(&mut child.output)
        .take(37)
        .read_to_end(&mut response)?;
    let reference = [24, 0x80000001, id, expected as u32, 0, 0, 0, 1, 0];
    assert_eq!(
        response,
        reference
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
        "{ext} len={len} expected={expected:?}"
    );
    Ok(())
}

fn main() -> io::Result<()> {
    let worker = env::args_os().nth(1).ok_or(io::ErrorKind::InvalidInput)?;
    let worker = Path::new(&worker).canonicalize()?;
    let mut count = 0;
    for format in wumo_core::FORMATS {
        let ext = format.extension;
        // Эти значения взяты из REN-02. Не вычисляем ожидаемый ответ
        // через проверяемые функции MeshFormat::for_input и limit.
        let mib: u32 = match ext {
            ".stl" => 512,
            ".obj" | ".ply" | ".glb" => 128,
            ".gltf" => 24,
            ".step" | ".stp" | ".iges" | ".igs" | ".fbx" | ".3mf" | ".f3d" | ".f3z" | ".sldasm"
            | ".sldprt" | ".fcstd" | ".gcode" => 192,
            _ => panic!("Для {ext} отсутствует контрольное значение REN-02"),
        };
        let within = match ext {
            ".step" | ".stp" | ".iges" | ".igs" | ".fbx" => RenderError::F3dUnavailable,
            _ => RenderError::Truncated,
        };
        let limit = mib << 20;
        for spelling in [ext.to_owned(), ext.to_ascii_uppercase()] {
            for (len, code) in [
                (limit - 1, within),
                (limit, within),
                (limit + 1, RenderError::Limit),
            ] {
                count += 1;
                probe(&worker, count, &spelling, len, code)?;
            }
        }
        println!(
            "PASS {ext} mib={mib} both_cases=true below={within:?} exact={within:?} above=Limit"
        );
    }
    assert_eq!(count, 102);
    println!("PASS T06 header_checks={count} model_bytes_sent=0");
    Ok(())
}
