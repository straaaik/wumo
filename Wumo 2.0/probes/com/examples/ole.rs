//! Изолированный IDataObject. Не регистрирует форматы, не вызывает OleSetClipboard,
//! не получает данные Windows. Исполняется только с явным флагом тестового стенда.
#![deny(unsafe_op_in_unsafe_fn)]
use std::{
    io::{self, Read},
    mem::ManuallyDrop,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Memory::*, Ole::*},
    UI::Shell::SHCreateMemStream,
};
use windows_core::{BOOL, HRESULT, Ref, Result, implement};
use wumo_clipboard::virtual_files::{Encoding, Group, Medium};

// Идентификатор имеет смысл только внутри искусственной пары в одном STA.
const CONTENTS: u16 = 0xc010;
static GIVEN: AtomicUsize = AtomicUsize::new(0);
static RELEASED: AtomicUsize = AtomicUsize::new(0);

fn request(index: i32, medium: Medium) -> FORMATETC {
    FORMATETC {
        cfFormat: CONTENTS,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: match medium {
            Medium::Stream => TYMED_ISTREAM,
            Medium::Global => TYMED_HGLOBAL,
        }
        .0 as u32,
        ..Default::default()
    }
}

struct Storage(STGMEDIUM);
impl Drop for Storage {
    fn drop(&mut self) {
        // SAFETY: после успешного GetData структура передана одному владельцу.
        // В том же STA ReleaseStgMedium обрабатывает также pUnkForRelease.
        unsafe { ReleaseStgMedium(&mut self.0) };
        RELEASED.fetch_add(1, SeqCst);
    }
}

struct Source {
    storage: Storage,
    medium: Medium,
    position: usize,
}

impl Source {
    fn open(object: &IDataObject, index: i32, medium: Medium) -> Option<Self> {
        let format = request(index, medium);
        // SAFETY: объект и FORMATETC живы на протяжении вызова в текущем STA.
        let storage = Storage(unsafe { object.GetData(&format) }.ok()?);
        if storage.0.tymed != format.tymed {
            return None;
        }
        if medium == Medium::Stream {
            // SAFETY: проверен TYMED_ISTREAM. Ссылку не извлекаем из владельца.
            let stream = unsafe { storage.0.u.pstm.as_ref() }?;
            // SAFETY: валидный интерфейс потока. Позиция не запрашивается.
            // Некоторые поставщики не поддерживают перемотку, как и в 1.x.
            let _ = unsafe { stream.Seek(0, STREAM_SEEK_SET, None) };
        }
        Some(Self {
            storage,
            medium,
            position: 0,
        })
    }
}

impl Read for Source {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let raw = &self.storage.0;
        match self.medium {
            Medium::Stream => {
                let mut n = 0;
                let wanted = data.len().min(64 * 1024) as u32;
                // SAFETY: open проверил тип и наличие IStream. Буфер и счётчик
                // живут до возврата метода. Отдельно проверяем число байтов.
                unsafe {
                    let stream = raw.u.pstm.as_ref().ok_or(io::ErrorKind::InvalidData)?;
                    stream
                        .Read(data.as_mut_ptr().cast(), wanted, Some(&mut n))
                        .ok()
                        .map_err(|_| io::ErrorKind::InvalidData)?;
                }
                if n > wanted {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                Ok(n as usize)
            }
            Medium::Global => {
                // SAFETY: носитель проверен в open. После успешной блокировки
                // копируем диапазон не длиннее GlobalSize и снимаем блокировку
                // до возврата. Сам HGLOBAL освободит только ReleaseStgMedium.
                unsafe {
                    let handle = raw.u.hGlobal;
                    if handle.is_invalid() {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    let total = GlobalSize(handle);
                    let n = total.saturating_sub(self.position).min(data.len());
                    if n == 0 {
                        return Ok(0);
                    }
                    let base = GlobalLock(handle).cast::<u8>();
                    if base.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    std::ptr::copy_nonoverlapping(base.add(self.position), data.as_mut_ptr(), n);
                    let _ = GlobalUnlock(handle);
                    self.position += n;
                    Ok(n)
                }
            }
        }
    }
}

#[implement(IDataObject)]
struct Files;

fn available(format: &FORMATETC) -> HRESULT {
    if format.cfFormat != CONTENTS
        || format.dwAspect != DVASPECT_CONTENT.0
        || !format.ptd.is_null()
        || !matches!(format.lindex, 0 | 2)
    {
        return DV_E_FORMATETC;
    }
    if format.tymed
        & request(
            format.lindex,
            if format.lindex == 0 {
                Medium::Stream
            } else {
                Medium::Global
            },
        )
        .tymed
        == 0
    {
        return DV_E_TYMED;
    }
    S_OK
}

impl IDataObject_Impl for Files_Impl {
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        // SAFETY: контракт IDataObject требует доступный FORMATETC на время вызова.
        unsafe { format.as_ref() }.map_or(E_POINTER, available)
    }

    fn GetData(&self, format: *const FORMATETC) -> Result<STGMEDIUM> {
        // SAFETY: входной указатель предоставлен COM-клиентом на время вызова.
        let format = unsafe { format.as_ref() }.ok_or(E_POINTER)?;
        available(format).ok()?;
        let mut output = STGMEDIUM::default();
        if format.lindex == 0 {
            // SAFETY: исходный массив статичен. Намеренно оставляем позицию в конце.
            let stream = unsafe {
                let stream = SHCreateMemStream(Some(b"ABC")).ok_or(E_OUTOFMEMORY)?;
                stream.Seek(0, STREAM_SEEK_END, None)?;
                stream
            };
            output.tymed = TYMED_ISTREAM.0 as u32;
            output.u.pstm = ManuallyDrop::new(Some(stream));
        } else {
            // SAFETY: при неудаче блокировки освобождаем сами. При успехе
            // передаём единственный дескриптор в возвращаемый STGMEDIUM.
            unsafe {
                let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 2)?;
                let dest = GlobalLock(h).cast::<u8>();
                if dest.is_null() {
                    let _ = GlobalFree(Some(h));
                    return Err(E_OUTOFMEMORY.into());
                }
                std::ptr::copy_nonoverlapping(b"D!".as_ptr(), dest, 2);
                let _ = GlobalUnlock(h);
                output.tymed = TYMED_HGLOBAL.0 as u32;
                output.u.hGlobal = h;
            }
        }
        GIVEN.fetch_add(1, SeqCst);
        Ok(output)
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnumFormatEtc(&self, _: u32) -> Result<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: единственная успешная OleInitialize в потоке main, объекты уже освобождены.
        unsafe { OleUninitialize() };
    }
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() != Some("--isolated-ole") {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: основной поток теста ещё не инициализировал COM.
    unsafe {
        OleInitialize(None)?;
    }
    let _sta = Apartment;
    let object: IDataObject = Files.into();
    let mut descriptor = vec![0u8; 4 + 3 * 592];
    descriptor[0] = 3;
    for (i, n) in [3, 1, 2].into_iter().enumerate() {
        let start = 4 + i * 592;
        descriptor[start] = 0x40;
        descriptor[start + 68] = n;
        descriptor[start + 72] = b'A' + i as u8;
    }
    for _ in 0..100 {
        let group = Group::capture(
            &descriptor,
            Encoding::Unicode,
            descriptor.len() + 5,
            |i, m| Source::open(&object, i, m),
        )
        .map_err(|_| E_FAIL)?;
        let parts: Vec<_> = group.parts().collect();
        if !group.incomplete()
            || parts.len() != 3
            || parts[0].data[0] != 2
            || parts[1].index != 0
            || parts[1].data != b"ABC"
            || !parts[1].stream
            || parts[2].index != 1
            || parts[2].data != b"D!"
            || parts[2].stream
        {
            return Err(E_FAIL.into());
        }
    }
    drop(object);
    if GIVEN.load(SeqCst) != 200 || RELEASED.load(SeqCst) != 200 {
        return Err(E_FAIL.into());
    }
    println!("PASS OLE groups=100 issued=200 released=200 indexed=true partial=true");
    Ok(())
}

#[test]
fn format_and_medium_negotiation_uses_index_without_ole() {
    assert_eq!(available(&request(0, Medium::Stream)), S_OK);
    assert_eq!(available(&request(1, Medium::Stream)), DV_E_FORMATETC);
    assert_eq!(available(&request(2, Medium::Stream)), DV_E_TYMED);
    assert_eq!(available(&request(2, Medium::Global)), S_OK);
    assert_eq!(available(&request(-1, Medium::Stream)), DV_E_FORMATETC);
    let mut wrong = request(0, Medium::Stream);
    wrong.cfFormat = 0;
    assert_eq!(available(&wrong), DV_E_FORMATETC);
}
