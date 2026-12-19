//! Чтение двух потоков из старого документа SolidWorks только в памяти.
//! Ни имена файлов, ни CLSID из документа не передаются в функции активации.
use windows::{
    Win32::System::Com::{StructuredStorage::*, *},
    core::{PCWSTR, w},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    Limit,
    Memory,
    Missing,
}

pub const SIGNATURE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const READ: STGM = STGM_SHARE_EXCLUSIVE; // STGM_READ == 0

/// Не покидает поток, который успешно вызвал CoInitializeEx.
struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);
impl Apartment {
    fn enter() -> Result<Self, Failure> {
        // SAFETY: нет зарезервированных параметров. Успех S_FALSE также даёт
        // обязанность симметрично вызвать CoUninitialize при выходе.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(|_| Failure::Invalid)?;
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: объект не Send, создан только после успешной инициализации.
        unsafe { CoUninitialize() };
    }
}

fn read(root: &IStorage, name: PCWSTR, limit: usize) -> Result<Vec<u8>, Failure> {
    // SAFETY: внутренний вызов только с двумя статическими именами UTF-16 с NUL,
    // доступ только для чтения. Хранилище и апартамент живы до освобождения потока.
    let stream = unsafe { root.OpenStream(name, None, READ, 0) }.map_err(|e| {
        if e.code() == windows::Win32::Foundation::STG_E_FILENOTFOUND {
            Failure::Missing
        } else {
            Failure::Invalid
        }
    })?;
    let mut info = STATSTG::default();
    // SAFETY: указатель принадлежит стеку, STATFLAG_NONAME не выделяет строку имени.
    unsafe { stream.Stat(&mut info, STATFLAG_NONAME) }.map_err(|_| Failure::Invalid)?;
    if info.cbSize < 24 {
        return Err(Failure::Invalid);
    }
    if info.cbSize > limit as u64 {
        return Err(Failure::Limit);
    }
    let n = info.cbSize as usize;
    let mut bytes = Vec::<u8>::new();
    bytes.try_reserve_exact(n).map_err(|_| Failure::Memory)?;
    bytes.resize(n, 0);
    let mut read = 0;
    // SAFETY: n <= 8 МиБ, буфер принадлежит вызову, запись ограничена его размером.
    unsafe {
        stream
            .Read(bytes.as_mut_ptr().cast(), n as u32, Some(&mut read))
            .ok()
    }
    .map_err(|_| Failure::Invalid)?;
    if read as usize != n {
        return Err(Failure::Invalid);
    }
    Ok(bytes)
}

/// Потоки независимы. Ошибка PreviewPNG не отменяет попытку прочитать Preview.
pub fn previews(bytes: &[u8], limit: usize) -> Result<[Result<Vec<u8>, Failure>; 2], Failure> {
    if bytes.len() > 192 << 20 || limit > 8 << 20 {
        return Err(Failure::Limit);
    }
    if bytes.len() < 512 || !bytes.starts_with(SIGNATURE) {
        return Err(Failure::Invalid);
    }
    let _apartment = Apartment::enter()?;
    // SAFETY: передаём пустой дескриптор. OLE создаёт память и освобождает
    // при последнем Release. Все объекты локальны и уничтожаются до апартамента.
    let memory = unsafe { CreateILockBytesOnHGlobal(None, true) }.map_err(|_| Failure::Memory)?;
    let mut written = 0;
    // SAFETY: длина помещается в u32, источник доступен весь синхронный вызов.
    unsafe {
        memory.WriteAt(
            0,
            bytes.as_ptr().cast(),
            bytes.len() as u32,
            Some(&mut written),
        )
    }
    .map_err(|_| Failure::Memory)?;
    if written as usize != bytes.len() {
        return Err(Failure::Invalid);
    }
    // SAFETY: приоритетное хранилище и исключения не заданы. Поток закрыт
    // для других клиентов, во время чтения исходный ILockBytes не меняется.
    let root = unsafe { StgOpenStorageOnILockBytes(&memory, None, READ, None, None) }
        .map_err(|_| Failure::Invalid)?;
    Ok([
        read(&root, w!("PreviewPNG"), limit),
        read(&root, w!("Preview"), limit),
    ])
}

/// Сборка синтетического документа только для тестов декодера и адаптера.
#[cfg(any(test, feature = "test-compound"))]
pub fn test_document(png: &[u8], dib: &[u8]) -> Vec<u8> {
    let _apartment = Apartment::enter().unwrap();
    // SAFETY: все COM-объекты ограничены потоком. Буфер документа целиком
    // принадлежит OLE до последнего Release. Имена константны и завершаются NUL.
    let memory = unsafe { CreateILockBytesOnHGlobal(None, true) }.unwrap();
    let write = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
    // SAFETY: новый документ в пустом ILockBytes, без пути и регистрации.
    let storage = unsafe { StgCreateDocfileOnILockBytes(&memory, write, 0) }.unwrap();
    for (name, data) in [
        (w!("PreviewPNG"), png),
        (w!("Preview"), dib),
        (w!("Unused"), &[99; 80][..]),
    ] {
        if data.is_empty() {
            continue;
        }
        assert!(data.len() <= 8192);
        // SAFETY: статическое имя, открытое хранилище принадлежит тесту.
        let stream = unsafe { storage.CreateStream(name, write, 0, 0) }.unwrap();
        let mut n = 0;
        // SAFETY: длины ограничены, указатели живут до возврата метода.
        unsafe {
            stream
                .Write(data.as_ptr().cast(), data.len() as u32, Some(&mut n))
                .ok()
        }
        .unwrap();
        assert_eq!(n as usize, data.len());
    }
    // SAFETY: все дочерние потоки уже отпущены.
    unsafe { storage.Commit(0) }.unwrap();
    drop(storage);
    let mut info = STATSTG::default();
    // SAFETY: имя не запрашиваем, STATSTG принадлежит стеку.
    unsafe { memory.Stat(&mut info, STATFLAG_NONAME.0 as u32) }.unwrap();
    assert!(info.cbSize < 65536);
    let mut bytes = vec![0u8; info.cbSize as usize];
    let mut count = 0;
    // SAFETY: длина ограничена полным буфером назначения и проверена выше.
    unsafe {
        memory.ReadAt(
            0,
            bytes.as_mut_ptr().cast(),
            bytes.len() as u32,
            Some(&mut count),
        )
    }
    .unwrap();
    assert_eq!(count as usize, bytes.len());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn in_memory_document_uses_only_named_streams_and_limits_each() {
        let bytes = test_document(&[77; 5000], &[88; 56]);
        let [png, dib] = previews(&bytes, 5000).unwrap();
        assert_eq!(png.unwrap(), vec![77; 5000]);
        assert_eq!(dib.unwrap(), vec![88; 56]);
        let [png, dib] = previews(&bytes, 56).unwrap();
        assert_eq!(png, Err(Failure::Limit));
        assert_eq!(dib.unwrap(), vec![88; 56]);
        assert!(previews(&bytes[..512], 5000).is_err());
    }
}
