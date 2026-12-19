//! Владелец временной модели вне задания импорта. Ему не передаются пути.
//! При обрыве родителя читающий конец канала получает EOF и начинает уборку.
use super::{NO_WINDOW, entry};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub const LOST_PARENT: u8 = 10;
pub const LOST_WORKER: u8 = 11;
pub const TIMEOUT: u8 = 12;

pub fn origin(case: u8) -> u8 {
    if matches!(case, LOST_PARENT | LOST_WORKER | TIMEOUT) {
        9
    } else {
        case
    }
}

fn folder(root: &Path, case: u8) -> PathBuf {
    root.join("slots").join(format!("job-{case}"))
}

pub fn paths(root: &Path, case: u8) -> (PathBuf, PathBuf) {
    let dir = folder(root, case);
    let ext = entry(root, origin(case)).0;
    (dir.join(ext.file_name().unwrap()), dir.join("tmp"))
}

use wumo_win::pin_directory;

fn retry(mut cleanup: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        match cleanup() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
}

pub fn serve(root: &Path) -> io::Result<()> {
    let mut pipe = io::stdin().lock();
    let mut msg = [0; 1];
    pipe.read_exact(&mut msg)?;
    let case = msg[0];
    if !matches!(case,0..=12|14..=24) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let _slots = pin_directory(&root.join("slots"))?;
    let dir = folder(root, case);
    let (source, tmp) = paths(root, case);
    let fixture = entry(root, origin(case)).0;
    fs::create_dir(&dir)?;
    let pinned = pin_directory(&dir)?;
    let mut created = false;
    let mut has_temp = false;
    let result = (|| -> io::Result<()> {
        fs::create_dir(&tmp)?;
        has_temp = true;
        let _tmp = pin_directory(&tmp)?;
        let mut input = fs::File::open(fixture)?;
        let mut staged = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&source)?;
        created = true;
        let length = input.metadata()?.len();
        if !(1..=192 << 20).contains(&length)
            || io::copy(&mut Read::by_ref(&mut input).take(length + 1), &mut staged)? != length
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        drop(staged);
        let _guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&source)?;
        let mut ready = io::stdout().lock();
        ready.write_all(b"R")?;
        ready.flush()?;
        // Единственный пишущий дескриптор остаётся у клиента.
        if pipe.read(&mut msg)? != 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    })();
    // Удаляем поимённо только то, что создали в новом каталоге.
    // При отмене F3D может ещё закрывать свой дескриптор.
    if created {
        retry(|| fs::remove_file(&source))?;
    }
    if has_temp {
        retry(|| fs::remove_dir(&tmp))?;
    }
    drop(pinned);
    retry(|| fs::remove_dir(&dir))?;
    result
}

pub struct Lease(Child);
impl Lease {
    pub fn start(case: u8) -> io::Result<Self> {
        let mut child = Command::new(env::current_exe()?)
            .arg("--stage")
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        child.stdin.as_mut().unwrap().write_all(&[case])?;
        let mut answer = [0];
        child.stdout.take().unwrap().read_exact(&mut answer)?;
        if answer != *b"R" {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self(child))
    }
    pub fn close(mut self, root: &Path, case: u8) -> io::Result<()> {
        drop(self.0.stdin.take());
        let until = Instant::now() + Duration::from_secs(6);
        while self.0.try_wait()?.is_none() {
            if Instant::now() >= until {
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !self.0.wait()?.success() || folder(root, case).try_exists()? {
            return Err(io::Error::other("Не удалось убрать каталог задания"));
        }
        Ok(())
    }
}

fn check_copy(root: &Path, case: u8) -> io::Result<()> {
    let dir = folder(root, case);
    let (source, tmp) = paths(root, case);
    assert_eq!(fs::read(&source)?, b"fixture");
    assert_eq!(fs::read_dir(tmp)?.count(), 0);
    assert_eq!(
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap_err()
            .raw_os_error(),
        Some(32)
    );
    assert!(fs::rename(&dir, dir.with_file_name("renamed")).is_err());
    Ok(())
}

/// Самостоятельная проверка владельца модели. Не требует F3D и AppContainer.
pub fn self_test(root: &Path) -> io::Result<()> {
    let input = entry(root, 9).0;
    assert_eq!(fs::read(&input)?, b"fixture");
    let lease = Lease::start(9)?;
    check_copy(root, 9)?;
    // Второй запрос не должен затирать файл или убирать каталог первого.
    assert!(Lease::start(9).is_err());
    check_copy(root, 9)?;
    lease.close(root, 9)?;
    assert_eq!(fs::read(&input)?, b"fixture");
    println!("PASS stage write=denied rename=denied collision=denied cleanup=ok");

    // У двух клиентов отдельные каталоги с копиями одного и того же входа.
    // Выход первого не должен снять блокировку или удалить копию второго.
    let sibling = Lease::start(LOST_WORKER)?;
    check_copy(root, LOST_WORKER)?;
    let status = Command::new(env::current_exe()?)
        .arg("--exit-during-stage")
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .status()?;
    assert_eq!(status.code(), Some(43));
    wait_removed(root, 9)?;
    assert_eq!(fs::read_dir(root.join("slots"))?.count(), 1);
    check_copy(root, LOST_WORKER)?;
    let again = Lease::start(9)?;
    check_copy(root, 9)?;
    assert_eq!(fs::read_dir(root.join("slots"))?.count(), 2);
    sibling.close(root, LOST_WORKER)?;
    check_copy(root, 9)?;
    println!("PASS stage parallel=2 sibling=protected reuse=ok");

    // Отказ после создания каталога и файла, но до сигнала готовности.
    assert_eq!(fs::metadata(entry(root, 8).0)?.len(), 0);
    assert!(Lease::start(8).is_err());
    assert!(!folder(root, 8).try_exists()?);
    check_copy(root, 9)?;
    println!("PASS stage empty=denied partial_copy=removed sibling=protected");
    again.close(root, 9)?;
    assert_eq!(fs::read_dir(root.join("slots"))?.count(), 0);
    assert_eq!(fs::read(input)?, b"fixture");
    println!("PASS stage parent_exit=43 original=unchanged temp_entries=0");
    Ok(())
}

pub fn lost_parent(root: &Path) -> io::Result<()> {
    let status = Command::new(env::current_exe()?)
        .arg("--exit-during-import")
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .status()?;
    assert_eq!(status.code(), Some(41));
    wait_removed(root, LOST_PARENT)?;
    assert_eq!(fs::read_dir(root.join("slots"))?.count(), 0);
    println!("PASS parent_exit=41 active_at_exit=f3d.exe staged_model=removed");
    Ok(())
}

fn wait_removed(root: &Path, case: u8) -> io::Result<()> {
    let until = Instant::now() + Duration::from_secs(6);
    while folder(root, case).try_exists()? {
        assert!(
            Instant::now() < until,
            "Временная модель осталась после обрыва родителя"
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
