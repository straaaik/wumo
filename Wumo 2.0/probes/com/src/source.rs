//! Верхняя граница ожидания для Stat, Seek и Read. Заблокированный COM-вызов
//! может завершиться позже. До возврата его слот занят, чужой поток не убиваем.
mod queue;
use std::{
    cell::Cell,
    io::{self, Read},
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::Instant,
};
use windows::Win32::{Foundation::*, System::Com::*};
use windows_core::{AgileReference, HRESULT, Result};
use wumo_preview::{MeshFormat, View, render_budget, render_mesh_stream_from};

pub static READERS: AtomicUsize = AtomicUsize::new(0);
const MAX_READERS: usize = 4;
const BLOCK: usize = 64 * 1024;
static THREADS: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> =
    std::sync::Mutex::new(Vec::new());

// Слот чтения освобождается до сообщения End. Код в DLL может ещё выполняться
// после End, поэтому перед выгрузкой дожидаемся завершения потока целиком.
pub fn readers_finished() -> bool {
    let mut threads = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let mut i = 0;
    while i < threads.len() {
        if threads[i].is_finished() {
            let done = threads.swap_remove(i);
            let _ = done.join();
        } else {
            i += 1;
        }
    }
    if threads.is_empty() {
        // При выгрузке DLL статический Vec не получит Drop.
        *threads = Vec::new();
        true
    } else {
        false
    }
}

// Резервируем конкретный источник до очереди. Повторный вызов для того же
// IStream не должен ждать самого себя или вмешиваться в незавершённое чтение.
struct Claim(Arc<AtomicBool>);
impl Claim {
    fn acquire(active: &Arc<AtomicBool>) -> Result<Self> {
        if active.swap(true, SeqCst) {
            return Err(ERROR_BUSY.to_hresult().into());
        }
        Ok(Self(active.clone()))
    }
    fn reader(self) -> Result<Arc<Slot>> {
        READERS
            .try_update(SeqCst, SeqCst, |n| (n < MAX_READERS).then_some(n + 1))
            .map_err(|_| ERROR_BUSY.to_hresult())?;
        Ok(Arc::new(Slot { _claim: self }))
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}
struct Slot {
    _claim: Claim,
}
impl Drop for Slot {
    fn drop(&mut self) {
        READERS.fetch_sub(1, SeqCst);
    }
}

pub struct Input {
    stream: AgileReference<IStream>,
    active: Arc<AtomicBool>,
}
enum Part {
    Size(u64),
    Block(Vec<u8>),
    End,
    Error(HRESULT),
}

fn receive(rx: &Receiver<Part>, until: Instant) -> Result<Part> {
    let Some(left) = until.checked_duration_since(Instant::now()) else {
        return Err(ERROR_TIMEOUT.to_hresult().into());
    };
    match rx.recv_timeout(left) {
        Ok(Part::Error(code)) => Err(code.into()),
        Ok(part) => Ok(part),
        Err(RecvTimeoutError::Disconnected) => Err(E_FAIL.into()),
        Err(RecvTimeoutError::Timeout) => Err(ERROR_TIMEOUT.to_hresult().into()),
    }
}

impl Input {
    pub fn new(stream: &IStream) -> Result<Self> {
        Ok(Self {
            stream: AgileReference::new(stream)?,
            active: Arc::default(),
        })
    }

    pub fn frame(&self, exe: &Path, format: MeshFormat) -> Result<Vec<u8>> {
        let claim = Claim::acquire(&self.active)?;
        let _turn = queue::acquire()?;
        // Срок рендера начинается после ожидания. До этого места нет ни
        // читателя, ни Stat/Seek/Read, ни процесса, ни удерживаемого Job.
        let start = Instant::now();
        let lease = claim.reader()?;
        let task = lease.clone();
        let source = self.stream.clone();
        let (tx, rx) = mpsc::sync_channel(0);
        let (allow, ready) = mpsc::channel();
        readers_finished();
        let reader = std::thread::Builder::new()
            .name("wumo-stream".into())
            .spawn(move || {
                let result = pump(source, &tx, ready, start, format.limit());
                // Терминальное сообщение отправляем только после освобождения всех ссылок.
                drop(task);
                let _ = tx.send(match result {
                    Ok(()) => Part::End,
                    Err(e) => Part::Error(e.code()),
                });
            })
            .map_err(|_| E_OUTOFMEMORY)?;
        THREADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(reader);
        let Part::Size(bytes) = receive(&rx, start + render_budget(0))? else {
            return Err(E_FAIL.into());
        };
        let until = start + render_budget(bytes);
        let fault = Rc::new(Cell::new(None));
        let input = Reader {
            allow: Some(allow),
            rx,
            until,
            block: io::Cursor::default(),
            fault: fault.clone(),
        };
        let result = render_mesh_stream_from(exe, input, bytes, format, View::default(), start);
        if Instant::now() >= until {
            return Err(ERROR_TIMEOUT.to_hresult().into());
        }
        if let Some(code) = fault.get() {
            return Err(code.into());
        }
        result.map_err(|_| E_FAIL.into())
    }
}

fn pump(
    source: AgileReference<IStream>,
    tx: &SyncSender<Part>,
    ready: Receiver<()>,
    start: Instant,
    limit: u64,
) -> Result<()> {
    // SAFETY: новый поток, после успешного входа Apartment вызовет CoUninitialize.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _apartment = crate::Apartment;
    let stream = source.resolve();
    drop(source);
    let stream = stream?;
    let mut stat = STATSTG::default();
    // SAFETY: локализованный в MTA интерфейс, STATFLAG_NONAME не выделяет имя.
    unsafe {
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
    }
    if stat.cbSize == 0 {
        return Err(STG_E_READFAULT.into());
    }
    if stat.cbSize > limit {
        return Err(ERROR_FILE_TOO_LARGE.to_hresult().into());
    }
    if start.elapsed() >= render_budget(0) {
        return Err(ERROR_TIMEOUT.to_hresult().into());
    }
    // SAFETY: действительный IStream принадлежит этому вызову, позиция не запрашивается.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
    }
    if tx.send(Part::Size(stat.cbSize)).is_err() || ready.recv().is_err() {
        return Ok(());
    }
    // Только первый Read после подключения Job открывает передачу. Не читаем
    // дальше лишнего контрольного байта даже при ошибочном размере источника.
    let mut remaining = stat.cbSize;
    loop {
        if start.elapsed() >= render_budget(stat.cbSize) {
            return Err(ERROR_TIMEOUT.to_hresult().into());
        }
        let mut data = vec![0u8; (remaining + 1).min(BLOCK as u64) as usize];
        let mut n = 0;
        // SAFETY: длина ограничена BLOCK, буфер и счётчик живы до возврата Read.
        unsafe {
            stream
                .Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut n))
                .ok()?;
        }
        // Сохраняем причину отказа IStream до передачи в общий протокол.
        // Нулевой Read допустим только после всех заявленных байтов.
        if n as usize > data.len() || u64::from(n) > remaining || (n == 0 && remaining != 0) {
            return Err(STG_E_READFAULT.into());
        }
        if n == 0 {
            break;
        }
        remaining -= u64::from(n);
        data.truncate(n as usize);
        if tx.send(Part::Block(data)).is_err() {
            break;
        }
    }
    Ok(())
}

struct Reader {
    allow: Option<mpsc::Sender<()>>,
    rx: Receiver<Part>,
    until: Instant,
    block: io::Cursor<Vec<u8>>,
    fault: Rc<Cell<Option<HRESULT>>>,
}
impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(allow) = self.allow.take() {
            allow.send(()).map_err(io::Error::other)?;
        }
        if self.block.position() == self.block.get_ref().len() as u64 {
            self.block = match receive(&self.rx, self.until) {
                Ok(Part::Block(bytes)) => io::Cursor::new(bytes),
                Ok(Part::End) => return Ok(0),
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
                Err(e) => {
                    self.fault.set(Some(e.code()));
                    return Err(io::Error::other(e));
                }
            }
        }
        self.block.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_stl_requires_permission_and_an_explicit_end() {
        use wumo_clipboard::virtual_files::{Encoding, Group, Medium};
        use wumo_preview::DEMO;
        let mut descriptor = [0; 4 + 592];
        descriptor[0] = 1;
        descriptor[4] = 64;
        descriptor[72..76].copy_from_slice(&(DEMO.len() as u32).to_le_bytes());
        for failed in [false, true] {
            let (allow, ready) = mpsc::channel();
            let (send, rx) = mpsc::channel();
            let fault = Rc::new(Cell::new(None));
            let mut reader = Some(Reader {
                allow: Some(allow),
                rx,
                until: Instant::now() + render_budget(0),
                block: io::Cursor::default(),
                fault: fault.clone(),
            });
            for bytes in DEMO.chunks(37) {
                send.send(Part::Block(bytes.to_vec())).unwrap();
            }
            send.send(if failed {
                Part::Error(STG_E_READFAULT)
            } else {
                Part::End
            })
            .unwrap();
            assert!(ready.try_recv().is_err());
            let group = Group::capture(
                &descriptor,
                Encoding::Unicode,
                descriptor.len() + DEMO.len(),
                |index, medium| {
                    if index == 0 && medium == Medium::Stream {
                        reader.take()
                    } else {
                        None
                    }
                },
            );
            assert_eq!(ready.try_iter().count(), 1);
            if failed {
                assert!(group.is_err());
                assert_eq!(fault.get(), Some(STG_E_READFAULT));
            } else {
                assert_eq!(group.unwrap().parts().nth(1).unwrap().data, DEMO);
                assert!(fault.get().is_none());
            }
        }
    }

    #[test]
    fn slots_bound_hung_calls_and_prevent_overlapping_reads() {
        let first = Arc::default();
        let lease = Claim::acquire(&first).unwrap().reader().unwrap();
        let worker = lease.clone();
        drop(lease);
        assert!(Claim::acquire(&first).is_err());
        let others: Vec<_> = (1..MAX_READERS)
            .map(|_| Claim::acquire(&Arc::default()).unwrap().reader().unwrap())
            .collect();
        let overflow = Arc::default();
        assert!(Claim::acquire(&overflow).unwrap().reader().is_err());
        assert!(!overflow.load(SeqCst));
        drop(worker);
        assert!(Claim::acquire(&first).unwrap().reader().is_ok());
        drop(others);
        assert_eq!(READERS.load(SeqCst), 0);
    }
}
