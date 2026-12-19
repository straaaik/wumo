//! Только стенд qa/Test-CadKit.ps1. Вход — проверенные копии из M0.
//! Не участвует в приложении и не принимает пользовательских имён файлов.
#![forbid(unsafe_code)]
#[path = "cad_probe/boundary.rs"]
mod boundary;
#[path = "cad_probe/stage.rs"]
mod stage;
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use wumo_win::{Job, Worker, container::Container};

const NO_WINDOW: u32 = 0x0800_0000;
const LIMIT: usize = 4 << 20;
const EXT: [&str; 5] = ["step", "stp", "iges", "igs", "fbx"];

fn valid(case: u8) -> bool {
    matches!(case,5..=9|15..=19)
}

fn entry(root: &Path, case: u8) -> (PathBuf, PathBuf) {
    let folder = root.join(format!("case-{case}"));
    let ext = EXT[case as usize % 5];
    let ext = if case >= 15 {
        ext.to_ascii_uppercase()
    } else {
        ext.to_string()
    };
    (folder.join(format!("input.{ext}")), folder.join("temp"))
}

fn worker(root: &Path) -> io::Result<()> {
    let mut id = [0; 1];
    io::stdin().read_exact(&mut id)?;
    let case = id[0];
    if !matches!(case,0..=12|14..=24) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // У повторного прогона может быть тот же проверенный комплект. Допускается
    // лишь короткое имя соседнего прогона внутри каталога стенда.
    let id = fs::read_to_string(root.join("kit-id.log"))?;
    let id = id.trim();
    if !(1..=29).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let bin = root
        .parent()
        .ok_or(io::ErrorKind::InvalidInput)?
        .join(id)
        .join("f3d/bin");
    let app = Container::for_kit(id)?;
    let (source, tmp) = stage::paths(root, case);
    let system = PathBuf::from(env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?);
    let plugin = if source.extension().unwrap().eq_ignore_ascii_case("fbx") {
        "assimp"
    } else {
        "occt"
    };
    let mut out = io::stdout().lock();
    // У некоторых сцен из Assimp камера обрезает силуэт при исходном масштабе.
    // Пробуем ещё один ракурс с теми же углами и меньшим приближением.
    // Оба вызова ограничивает исходный таймер задания.
    for (attempt, zoom) in ["0.76", "0.50"].into_iter().enumerate() {
        let mut command = Command::new(bin.join("f3d.exe"));
        command
            .env_clear()
            .env("SystemRoot", &system)
            .env("WINDIR", &system)
            .env("PATH", system.join("System32"))
            .env("LP_NUM_THREADS", "2")
            .current_dir(&bin)
            .arg(&source)
            .args([
                "--output=-",
                "--no-config",
                "--no-cache",
                "--no-background",
                "--rendering-backend=osmesa",
                "--resolution=512,512",
                "--camera-azimuth-angle=35",
                "--camera-elevation-angle=25",
                "--light-intensity=1.05",
                "--color=0.4588,0.9490,0.7490",
            ])
            .arg(format!("--camera-zoom-factor={zoom}"))
            .arg(format!("--load-plugins={plugin}"));
        for key in [
            "TEMP",
            "TMP",
            "USERPROFILE",
            "HOME",
            "APPDATA",
            "LOCALAPPDATA",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
        ] {
            command.env(key, &tmp);
        }
        let f3d = match app.spawn(&command, None) {
            Ok(child) => child,
            Err(error) => {
                out.write_all(&[0])?;
                out.write_all(error.to_string().as_bytes())?;
                return out.flush();
            }
        };
        if attempt == 0 {
            out.write_all(&[1])?;
            out.flush()?;
            if case == stage::LOST_WORKER {
                let mut ack = [0];
                io::stdin().read_exact(&mut ack)?;
                assert_eq!(&ack, b"A");
                std::process::exit(42);
            }
            if case == stage::TIMEOUT {
                thread::sleep(Duration::from_secs(30));
            }
        }
        let (status, mut data) = f3d.read(LIMIT)?;
        if status != 0 {
            data.clear();
        }
        if attempt == 0 && !data.is_empty() {
            let mut png = data.clone();
            binary_png(&mut png);
            if visible(&png).is_some_and(|(_, pixels)| inset(&pixels) == 0) {
                continue;
            }
        }
        out.write_all(&[attempt as u8 + 1])?;
        out.write_all(&status.to_le_bytes())?;
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(&data)?;
        return out.flush();
    }
    unreachable!()
}

// В stdout комплектного F3D 4.0.1 на Windows каждый LF дополнен CR.
// Преобразуем только поток с однозначным признаком в сигнатуре. Проверка
// структуры PNG и контрольных сумм затем обязательна в обоих случаях.
fn binary_png(bytes: &mut Vec<u8>) -> bool {
    if !bytes.starts_with(b"\x89PNG\r\r\n\x1a\r\n") {
        return false;
    }
    // Смешанный поток не исправляем частично. Он сохранит ошибочную
    // сигнатуру и будет отклонён декодером.
    if bytes.windows(2).any(|p| p[1] == b'\n' && p[0] != b'\r') {
        return false;
    }
    let mut write = 0;
    for read in 0..bytes.len() {
        if bytes[read] == b'\n' {
            write -= 1;
        }
        bytes[write] = bytes[read];
        write += 1;
    }
    bytes.truncate(write);
    true
}

#[test]
fn binary_and_translated_png_are_distinct() {
    let expected = b"\x89PNG\r\n\x1a\nabc\n\r\r\n\0\xff";
    let mut raw = expected.to_vec();
    assert!(!binary_png(&mut raw));
    assert_eq!(raw, expected);
    let mut crlf = Vec::new();
    for &byte in expected {
        if byte == b'\n' {
            crlf.push(b'\r');
        }
        crlf.push(byte);
    }
    let mut mixed = crlf.clone();
    mixed.extend(b"bad\n");
    let before = mixed.clone();
    assert!(!binary_png(&mut mixed));
    assert_eq!(mixed, before);
    assert!(visible(&mixed).is_none());
    assert!(binary_png(&mut crlf));
    assert_eq!(crlf, expected);
}

// Каждый успешный ответ проверяем до сохранения кадра стенда.
fn visible(data: &[u8]) -> Option<(usize, Vec<u8>)> {
    let mut decoder = png::Decoder::new(io::Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: 8 << 20 });
    let mut reader = decoder.read_info().ok()?;
    if (reader.info().width, reader.info().height) != (512, 512)
        || reader.info().animation_control.is_some()
    {
        return None;
    }
    let mut pixels = vec![0; 512 * 512 * 4];
    let frame = reader.next_frame(&mut pixels).ok()?;
    reader.finish().ok()?;
    if frame.bit_depth != png::BitDepth::Eight || frame.color_type != png::ColorType::Rgba {
        return None;
    }
    let filled = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] != 0)
        .count();
    (filled > 0 && pixels[3] == 0).then_some((filled, pixels))
}

fn inset(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, p)| p[3] != 0)
        .map(|(i, _)| {
            let (x, y) = (i % 512, i / 512);
            x.min(y).min(511 - x).min(511 - y)
        })
        .min()
        .unwrap_or(0)
}

fn run(root: &Path, exe: &Path, case: u8) -> io::Result<Option<Vec<u8>>> {
    let job = Job::new()?;
    let mut child = Worker::spawn(exe.as_os_str(), job.clone())?;
    let lease = stage::Lease::start(case)?;
    let (tx, rx) = mpsc::channel::<()>();
    let watch = job.clone();
    let guard = thread::spawn(move || {
        let duration = if case == stage::TIMEOUT {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(15)
        };
        if rx.recv_timeout(duration).is_err() {
            watch.terminate();
            true
        } else {
            false
        }
    });
    let started = Instant::now();
    child.input.write_all(&[case])?;
    let mut marker = [0; 1];
    child.output.read_exact(&mut marker)?;
    if marker[0] == 0 {
        let mut note = String::new();
        (&mut child.output).take(1024).read_to_string(&mut note)?;
        return Err(io::Error::other(note));
    }
    assert_eq!(marker, [1]);
    let ext = EXT[stage::origin(case) as usize % 5];
    let cancel = case == 4;
    let observed = job
        .test_images()
        .is_ok_and(|images| images.iter().any(|name| name == "f3d.exe"));
    let mut result = None;
    if case == stage::LOST_PARENT {
        assert!(observed && stage::paths(root, case).0.is_file());
        std::process::exit(41);
    } else if matches!(case, stage::LOST_WORKER | stage::TIMEOUT) {
        assert!(observed);
        if case == stage::LOST_WORKER {
            child.input.write_all(b"A")?;
        }
        assert!(matches!(child.output.read(&mut marker), Ok(0) | Err(_)));
        assert_eq!(
            child.exit_for_test()?,
            if case == stage::LOST_WORKER { 42 } else { 1 }
        );
    } else if cancel {
        assert!(observed, "Нет процесса F3D в тестовом задании");
        job.terminate();
    } else {
        let mut attempt = [0; 1];
        child.output.read_exact(&mut attempt)?;
        assert!((1..=2).contains(&attempt[0]));
        let mut len = [0; 4];
        child.output.read_exact(&mut len)?;
        let status = u32::from_le_bytes(len);
        assert!(
            status < 0x80000000 && (!valid(case) || status == 0),
            "F3D {ext} exit={status:#x}"
        );
        child.output.read_exact(&mut len)?;
        let n = u32::from_le_bytes(len) as usize;
        assert!(n <= LIMIT);
        let mut data = vec![0; n];
        child.output.read_exact(&mut data)?;
        let translated = binary_png(&mut data);
        if let Some((count, pixels)) = visible(&data) {
            assert!(valid(case), "Некорректный {ext} дал изображение");
            let border = inset(&pixels);
            assert!(
                border > 0,
                "{ext} касается края даже после повторной отрисовки"
            );
            let name = if case >= 15 {
                format!("{ext}.upper.png")
            } else {
                format!("{ext}.png")
            };
            fs::File::create_new(root.join(name))?.write_all(&data)?;
            println!(
                "FRAME {ext} bytes={n} png={} crlf={translated} occupied={count} attempts={} border={border}",
                data.len(),
                attempt[0]
            );
            result = Some(pixels);
        }
        assert_eq!(
            result.is_some(),
            valid(case),
            "{ext} bytes={n}, сигнатура {:?}",
            &data[..n.min(8)]
        );
    }
    let _ = tx.send(());
    assert_eq!(
        guard.join().unwrap(),
        case == stage::TIMEOUT,
        "Неожиданный результат таймера"
    );
    drop(child);
    let until = Instant::now() + Duration::from_secs(2);
    while job.active_count()? != 0 {
        assert!(Instant::now() < until, "В задании остались процессы");
        thread::sleep(Duration::from_millis(5));
    }
    lease.close(root, case)?;
    let leftovers = fs::read_dir(root.join("slots"))?.count();
    println!(
        "PASS {ext} case={case} observed={observed} cancel={cancel} active=0 temp_entries={leftovers} elapsed_ms={} peak_job_bytes={}",
        started.elapsed().as_millis(),
        job.peak_bytes()?
    );
    Ok(result)
}

fn main() -> io::Result<()> {
    let exe = env::current_exe()?;
    let root = exe.parent().unwrap();
    let mode = env::args_os().nth(1);
    if mode.as_deref() == Some(std::ffi::OsStr::new("--sid")) {
        let id = env::args().nth(2).ok_or(io::ErrorKind::InvalidInput)?;
        println!("{}", Container::for_kit(&id)?.sid_string()?);
        return Ok(());
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--canary")) {
        return boundary::canary(root);
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--boundary")) {
        return boundary::check(root);
    }
    if matches!(
        mode.as_deref().and_then(|s| s.to_str()),
        Some("--vm-boundary" | "--vm-check")
    ) {
        let id = fs::read_to_string(root.join("kit-id.log"))?;
        let check_models = mode.as_deref() == Some(std::ffi::OsStr::new("--vm-check"));
        Container::in_disposable_vm(id.trim(), || {
            // Отдельный процесс проверок может завершиться аварийно.
            // Владельцу тестового профиля всё равно надо выполнить уборку.
            let run = |arg: &str| -> io::Result<()> {
                let status = Command::new(&exe)
                    .creation_flags(NO_WINDOW)
                    .arg(arg)
                    .stdin(std::process::Stdio::null())
                    .status()?;
                if !status.success() {
                    return Err(io::Error::other(format!("{arg} {status}")));
                }
                Ok(())
            };
            run("--boundary")?;
            if check_models {
                run("--check")?;
            }
            Ok(())
        })?;
        println!("PASS vm profile=removed");
        return Ok(());
    }
    if root.join("stage-only.log").is_file() {
        return match mode.as_deref().and_then(|s| s.to_str()) {
            Some("--stage") => stage::serve(root),
            Some("--test-stage") => stage::self_test(root),
            Some("--exit-during-stage") => {
                let _lease = stage::Lease::start(9)?;
                std::process::exit(43);
            }
            _ => Err(io::ErrorKind::InvalidInput.into()),
        };
    }
    if !root.join("verified-qa-inputs.log").is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    match env::args_os().nth(1) {
        None => worker(root),
        Some(mode) if mode == "--stage" => stage::serve(root),
        Some(mode) if mode == "--exit-during-import" => {
            run(root, &exe, stage::LOST_PARENT).map(|_| ())
        }
        Some(mode) if mode == "--check" => {
            stage::lost_parent(root)?;
            run(root, &exe, stage::LOST_WORKER)?;
            run(root, &exe, stage::TIMEOUT)?;
            println!("PASS worker_exit=42 timeout=forced staged_models=removed");
            // case 4 — отмена исправного FBX. case 14 — отдельный повреждённый FBX.
            run(root, &exe, 4)?;
            let mut last = None;
            for i in 0..5 {
                run(root, &exe, if i == 4 { 14 } else { i })?;
                run(root, &exe, 20 + i)?;
                let image = run(root, &exe, 5 + i)?;
                let upper = run(root, &exe, 15 + i)?;
                assert!(image == upper, "Изображение зависит от регистра расширения");
                if matches!(i, 1 | 3) {
                    assert!(image == last, "Расхождение пар расширений");
                }
                last = image;
            }
            println!("PASS CAD aliases=identical uppercase=identical isolation=lpac_job");
            Ok(())
        }
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}
