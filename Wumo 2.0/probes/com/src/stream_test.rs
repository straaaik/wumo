//! Изолированный IStream. Каждый сценарий блокирует одну операцию до снятия заслонки.
use super::{DEMO, SIDE, object, pixels, thumbnail};
use std::ffi::c_void;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::SeqCst},
};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::*,
    System::Com::*,
    UI::Shell::{PropertiesSystem::IInitializeWithStream, SHCreateMemStream},
};
use windows_core::{HRESULT, Interface, Ref, Result, implement};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Healthy,
    LongReadError,
    Empty,
    TooLarge,
    ReadError,
    EarlyEnd,
    ExtraByte,
    InvalidCount,
    Stat,
    Seek,
    Read,
}

#[implement(IStream)]
struct Source {
    stream: IStream,
    fault: Fault,
    gate: Arc<Gate>,
}

#[derive(Default)]
struct Gate {
    stat: AtomicBool,
    seek: AtomicBool,
    read: AtomicBool,
    entered: AtomicBool,
    release: AtomicBool,
}

impl Source_Impl {
    fn pause(&self, op: Fault) {
        if self.fault == op && !self.gate.entered.swap(true, SeqCst) {
            let start = Instant::now();
            while !self.gate.release.load(SeqCst) && start.elapsed() < Duration::from_secs(40) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
impl ISequentialStream_Impl for Source_Impl {
    fn Read(&self, buf: *mut c_void, count: u32, read: *mut u32) -> HRESULT {
        // Первый вызов задерживается или завершается ошибкой. Повторный рендер
        // проверяет чтение частями по 37 байтов с того же самого COM-объекта.
        if count > 0 {
            self.gate.read.store(true, SeqCst);
            self.pause(Fault::Read);
            self.pause(Fault::LongReadError);
            if self.fault == Fault::InvalidCount && !self.gate.entered.swap(true, SeqCst) {
                if !read.is_null() {
                    // SAFETY: намеренно неверно только значение счётчика.
                    // В буфер данных ничего не пишем.
                    unsafe { read.write(count.saturating_add(1)) };
                }
                return S_OK;
            }
            if self.fault == Fault::LongReadError
                || (self.fault == Fault::ReadError && !self.gate.entered.swap(true, SeqCst))
            {
                if !read.is_null() {
                    // SAFETY: при наличии указателя COM-клиент передаёт место под u32.
                    unsafe { read.write(0) };
                }
                return STG_E_READFAULT;
            }
        }
        // SAFETY: передаём исходный буфер клиента и не увеличиваем размер.
        // Внутренний поток SHCreateMemStream допускает доступ из MTA.
        unsafe {
            self.stream
                .Read(buf, count.min(37), (!read.is_null()).then_some(read))
        }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for Source_Impl {
    fn Seek(&self, delta: i64, origin: STREAM_SEEK, position: *mut u64) -> Result<()> {
        self.gate.seek.store(true, SeqCst);
        self.pause(Fault::Seek);
        // SAFETY: указатель принадлежит клиенту, вызов синхронный.
        unsafe {
            self.stream
                .Seek(delta, origin, (!position.is_null()).then_some(position))
        }
    }
    fn Stat(&self, stat: *mut STATSTG, flag: &STATFLAG) -> Result<()> {
        self.gate.stat.store(true, SeqCst);
        self.pause(Fault::Stat);
        // SAFETY: клиент передал место для STATSTG. Владение не меняется.
        unsafe {
            self.stream.Stat(stat, *flag)?;
            if self.fault == Fault::LongReadError {
                // Длинный срок для первой задачи. Само чтение завершится
                // контролируемой ошибкой, создавать большой файл не требуется.
                (*stat).cbSize = (16 << 20) + 1;
            }
            if matches!(
                self.fault,
                Fault::Empty | Fault::TooLarge | Fault::EarlyEnd | Fault::ExtraByte
            ) && !self.gate.entered.swap(true, SeqCst)
            {
                (*stat).cbSize = match self.fault {
                    Fault::Empty => 0,
                    Fault::TooLarge => wumo_preview::LIMIT + 1,
                    Fault::EarlyEnd => DEMO.len() as u64 + 1,
                    Fault::ExtraByte => DEMO.len() as u64 - 1,
                    _ => unreachable!(),
                };
            }
        }
        Ok(())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

mod contention;

pub use contention::{blocked_readers, check as check_queue, check_lengths};

pub fn check(factory: &IClassFactory, expected: &[u8]) -> Result<()> {
    for fault in [
        Fault::Empty,
        Fault::TooLarge,
        Fault::ReadError,
        Fault::Stat,
        Fault::Seek,
        Fault::Read,
    ] {
        let provider = object(factory)?;
        let init: IInitializeWithStream = provider.cast()?;
        let gate = Arc::new(Gate::default());
        // SAFETY: DEMO статичен, один MTA, состояние заслонки синхронизировано.
        unsafe {
            let stream: IStream = Source {
                stream: SHCreateMemStream(Some(DEMO)).ok_or(E_FAIL)?,
                fault,
                gate: gate.clone(),
            }
            .into();
            init.Initialize(&stream, 0)?;
        }
        let start = Instant::now();
        let code = thumbnail(&provider, SIDE).err().unwrap().code();
        let elapsed = start.elapsed().as_millis();
        assert!(gate.entered.load(SeqCst));
        if matches!(fault, Fault::Stat | Fault::Seek | Fault::Read) {
            assert_eq!(code, ERROR_TIMEOUT.to_hresult());
            assert!(
                (4900..7500).contains(&elapsed),
                "Время возврата {elapsed} мс"
            );
            assert_eq!(
                thumbnail(&provider, SIDE).err().unwrap().code(),
                ERROR_BUSY.to_hresult()
            );
            gate.release.store(true, SeqCst);
            let wait = Instant::now();
            while crate::source::READERS.load(SeqCst) != 0 {
                assert!(wait.elapsed() < Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(5));
            }
        } else if fault == Fault::TooLarge {
            assert_eq!(code, ERROR_FILE_TOO_LARGE.to_hresult());
        } else {
            assert_eq!(code, STG_E_READFAULT);
        }
        assert_eq!(
            gate.read.load(SeqCst),
            matches!(fault, Fault::Read | Fault::ReadError)
        );
        let image = thumbnail(&provider, SIDE)?;
        assert_eq!(pixels(&image, SIDE).as_slice(), expected);
        println!(
            "PASS IStream {fault:?} elapsed_ms={elapsed} bitmap_on_error=false retry=identical"
        );
    }
    Ok(())
}
