//! REN-01. Проверяем обрыв родителя независимо от EOF канала и Drop у Worker.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, WAIT_OBJECT_0, WAIT_TIMEOUT,
};

const ROLE: &str = "WUMO_TEST_UPLOAD_PARENT";
const SENT: usize = 128 * 1024;
const DECLARED: u32 = 84 + 50 * 10000;
const EXIT: i32 = 41;

fn uploader() -> io::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/release/wumo-render.exe")
        .canonicalize()?;
    let mut worker = Worker::spawn(path.as_os_str(), Job::new()?)?;
    // Заголовок OPEN v1 и префикс бинарного STL. Первые 128 КиБ проходят
    // через канал ёмкостью 64 КиБ, оставшуюся часть намеренно не передаём.
    let mut data = Vec::with_capacity(SENT + 52);
    for word in [
        40 + DECLARED,
        0x0001_0001,
        7,
        u32::from_le_bytes(*b".stl"),
        DECLARED,
        35000,
        25000,
        1000,
        650,
        120,
        512,
        0x75f2bf,
        0,
    ] {
        data.extend(word.to_le_bytes());
    }
    data.extend([0; 80]);
    data.extend(10000u32.to_le_bytes());
    data.resize(52 + SENT, 0);
    worker.input.write_all(&data)?;
    // Этот stdout — отдельный канал от тестового родителя к наблюдателю.
    // Дескриптор Job никогда не передаётся.
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "READY {} {}",
        worker.process.as_raw_handle() as usize,
        worker.input.as_raw_handle() as usize
    )?;
    out.flush()?;
    let mut ack = [0];
    io::stdin().read_exact(&mut ack)?;
    assert_eq!(ack, *b"X");
    // Уходим без раскрутки стека, обычный Worker::drop не вызывается.
    std::process::exit(EXIT);
}

fn duplicate(parent: &Child, raw: usize) -> io::Result<OwnedHandle> {
    let mut handle = null_mut();
    // SAFETY: parent — наш тестовый дочерний процесс. Пока ждёт ACK, он
    // удерживает процесс рендера и запись в канал. При успехе OwnedHandle
    // единолично владеет созданной ненаследуемой копией в текущем процессе.
    unsafe {
        check(DuplicateHandle(
            parent.as_raw_handle(),
            raw as HANDLE,
            GetCurrentProcess(),
            &mut handle,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ))?;
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

fn wait(process: &OwnedHandle, ms: u32) -> u32 {
    // SAFETY: на время ожидания есть живая копия дескриптора процесса.
    unsafe { WaitForSingleObject(process.as_raw_handle(), ms) }
}

#[test]
#[ignore = "Требуется Release wumo-render.exe из qa/Check.ps1"]
fn parent_exit_during_upload() -> io::Result<()> {
    if std::env::var_os(ROLE).is_some() {
        return uploader();
    }
    let mut parent = Command::new(std::env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "child::parent_exit::parent_exit_during_upload",
            "--nocapture",
        ])
        .env(ROLE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let stream = parent.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if let Some(fields) = line.strip_prefix("READY ")
                && let Some((process, pipe)) = fields.split_once(' ')
                && let (Ok(process), Ok(pipe)) = (process.parse::<usize>(), pipe.parse::<usize>())
            {
                let _ = tx.send((process, pipe));
                return;
            }
        }
    });
    let outcome = (|| {
        let (process, pipe) = rx
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| io::Error::other("Родитель не передал часть STL"))?;
        let worker = duplicate(&parent, process)?;
        let writer = duplicate(&parent, pipe)?;
        if wait(&worker, 100) != WAIT_TIMEOUT {
            return Err(io::Error::other("Рендер завершился до обрыва родителя"));
        }
        parent.stdin.take().unwrap().write_all(b"X")?;
        // SAFETY: Child владеет HANDLE родителя до завершения ожидания.
        if unsafe { WaitForSingleObject(parent.as_raw_handle(), 3000) } != WAIT_OBJECT_0
            || parent.wait()?.code() != Some(EXIT)
        {
            return Err(io::Error::other("Не подтверждён выход тестового родителя"));
        }
        // Записывающий конец остаётся открыт. EOF не может завершить чтение в рендере.
        let stopped = wait(&worker, 2000) == WAIT_OBJECT_0;
        drop(writer);
        if !stopped {
            let _ = wait(&worker, 2000);
            return Err(io::Error::other("Рендер пережил родителя"));
        }
        println!(
            "PASS REN-01 sent={SENT}/{DECLARED} parent_exit={EXIT} pipe_open=true worker_exited=true"
        );
        Ok(())
    })();
    if parent.try_wait()?.is_none() {
        let _ = parent.kill();
        parent.wait()?;
    }
    reader.join().unwrap();
    outcome
}
