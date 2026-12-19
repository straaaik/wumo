//! Негативная проверка с теми же атрибутами запуска, что и у F3D.
//! Единственный адрес — локальный слушатель на случайном порту стенда.
use std::{
    env, fs, io,
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};
use wumo_win::{Job, container::Container};

fn denied<T>(result: io::Result<T>) -> i32 {
    result
        .err()
        .and_then(|e| e.raw_os_error())
        .unwrap_or_default()
}

pub fn canary(directory: &Path) -> io::Result<()> {
    let port = env::args()
        .nth(2)
        .unwrap_or_default()
        .parse::<u16>()
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    let protected = directory.parent().unwrap().join("outside.dat");
    let allowed = directory.join("inside.dat");
    let positive = fs::read(&allowed).is_ok_and(|v| v == b"inside");
    let read = denied(fs::File::open(protected));
    let write = denied(fs::File::options().write(true).open(allowed));
    let net = denied(TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_secs(2),
    ));
    println!("inside={positive} outside={read} write={write} loopback={net}");
    Ok(())
}

pub fn check(root: &Path) -> io::Result<()> {
    let runner = root.join("runner");
    assert_eq!(fs::read(root.join("outside.dat"))?, b"outside");
    assert_eq!(fs::read(runner.join("inside.dat"))?, b"inside");
    drop(
        fs::File::options()
            .write(true)
            .open(runner.join("inside.dat"))?,
    );
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let addr = listener.local_addr()?;
    let control = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    drop(listener.accept()?);
    drop(control);
    listener.set_nonblocking(true)?;
    let system = env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(runner.join("canary.exe"));
    command
        .env_clear()
        .env("SystemRoot", &system)
        .env("WINDIR", &system)
        .env("PATH", Path::new(&system).join("System32"))
        .current_dir(&runner)
        .arg("--canary")
        .arg(addr.port().to_string());
    let id = fs::read_to_string(root.join("kit-id.log"))?;
    let job = Job::new()?;
    let app = Container::for_kit(id.trim())?;
    let process = app.spawn(&command, Some(&job))?;
    let (tx, rx) = mpsc::channel::<()>();
    let watch = job.clone();
    let guard = thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(8)).is_err() {
            watch.terminate();
        }
    });
    let (code, data) = process.read(1024)?;
    let _ = tx.send(());
    guard.join().unwrap();
    let output = String::from_utf8_lossy(&data);
    println!("CANARY code={code:#x} {}", output.trim());
    assert_eq!(code, 0);
    assert_eq!(
        output.trim(),
        "inside=true outside=5 write=5 loopback=10013"
    );
    assert!(matches!(listener.accept(),Err(e) if e.kind()==io::ErrorKind::WouldBlock));
    println!(
        "PASS LPAC identity=verified capabilities=0 outside=denied write=denied loopback=denied"
    );
    Ok(())
}
