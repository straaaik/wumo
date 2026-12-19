//! Локальная фабрика. Через границу потоков передаётся только AgileReference.
use crate::source::Input;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Com::*,
    UI::Shell::{PropertiesSystem::*, *},
};
use windows_core::{BOOL, GUID, IUnknown, Interface, Ref, Result, implement};
use wumo_preview::{MeshFormat, SIDE};

pub static LIVE: AtomicUsize = AtomicUsize::new(0);
pub static FACTORIES: AtomicUsize = AtomicUsize::new(0);
pub static LOCKS: AtomicUsize = AtomicUsize::new(0);
pub static GDI_ERRORS: AtomicUsize = AtomicUsize::new(0);

fn boundary(f: impl FnOnce() -> Result<()>) -> Result<()> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
}

#[implement(IClassFactory)]
pub struct Factory(MeshFormat);
impl Factory {
    pub fn new(format: MeshFormat) -> Self {
        FACTORIES.fetch_add(1, SeqCst);
        Self(format)
    }
}
impl Drop for Factory {
    fn drop(&mut self) {
        FACTORIES.fetch_sub(1, SeqCst);
    }
}
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        boundary(|| {
            if out.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: контракт IClassFactory даёт слот результата. До успешного QI он пуст.
            unsafe { out.write(null_mut()) };
            if iid.is_null() {
                return Err(E_POINTER.into());
            }
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            LIVE.fetch_add(1, SeqCst);
            let provider: IThumbnailProvider = Provider {
                stream: OnceLock::new(),
                format: self.0,
            }
            .into();
            // SAFETY: COM-клиент передаёт действительный IID и выходной слот.
            // QueryInterface отдаёт клиенту свою ссылку, локальная освобождается.
            unsafe { provider.query(iid, out).ok() }
        })
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        boundary(|| {
            LOCKS
                .try_update(SeqCst, SeqCst, |n| {
                    if lock.as_bool() {
                        n.checked_add(1)
                    } else {
                        n.checked_sub(1)
                    }
                })
                .map(|_| ())
                .map_err(|_| E_UNEXPECTED.into())
        })
    }
}

#[implement(IInitializeWithStream, IThumbnailProvider)]
struct Provider {
    stream: OnceLock<Input>,
    format: MeshFormat,
}

impl Drop for Provider {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, SeqCst);
    }
}

impl IInitializeWithStream_Impl for Provider_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> Result<()> {
        boundary(|| {
            let stream = stream.as_ref().ok_or(E_POINTER)?;
            self.stream
                .set(Input::new(stream)?)
                .map_err(|_| ERROR_ALREADY_INITIALIZED.to_hresult().into())
        })
    }
}

impl IThumbnailProvider_Impl for Provider_Impl {
    fn GetThumbnail(&self, cx: u32, bitmap: *mut HBITMAP, alpha: *mut WTS_ALPHATYPE) -> Result<()> {
        boundary(|| {
            if bitmap.is_null() || alpha.is_null() {
                return Err(E_POINTER.into());
            }
            // SAFETY: два отдельных выходных поля принадлежат вызывающему коду.
            unsafe {
                bitmap.write(HBITMAP::default());
                alpha.write(WTSAT_UNKNOWN);
            }
            if cx < 16 {
                return Err(E_INVALIDARG.into());
            }
            let stream = self.stream.get().ok_or(CO_E_NOTINITIALIZED)?;
            let exe = crate::renderer()?;
            let pixels = stream.frame(&exe, self.format)?;
            let result = make_bitmap(&pixels, cx.min(SIDE))?;
            // SAFETY: только при успехе передаём единоличное владение HBITMAP клиенту.
            unsafe {
                bitmap.write(result);
                alpha.write(WTSAT_ARGB);
            }
            Ok(())
        })
    }
}

pub struct Bitmap(pub HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: объект создан CreateDIBSection и не выбран в контекст устройства.
        if !unsafe { DeleteObject(self.0.into()) }.as_bool() {
            GDI_ERRORS.fetch_add(1, SeqCst);
        }
    }
}

pub fn info(side: u32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn make_bitmap(rgba: &[u8], side: u32) -> Result<HBITMAP> {
    if !(1..=SIDE).contains(&side) || rgba.len() != (SIDE * SIDE * 4) as usize {
        return Err(E_INVALIDARG.into());
    }
    let mut bits = null_mut();
    // SAFETY: размер ограничен SIDE. У 32-битного DIB шаг строки side*4,
    // заголовок и выходной указатель живы во время вызова.
    let bitmap =
        Bitmap(unsafe { CreateDIBSection(None, &info(side), DIB_RGB_COLORS, &mut bits, None, 0)? });
    if bits.is_null() {
        return Err(E_FAIL.into());
    }
    // SAFETY: до передачи HBITMAP нет других пользователей выделенного буфера.
    let out =
        unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), (side * side * 4) as usize) };
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = i as u32 % side;
        let y = i as u32 / side;
        let j = ((y * SIDE / side * SIDE + x * SIDE / side) * 4) as usize;
        let a = u16::from(rgba[j + 3]);
        let premultiply = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
        p.copy_from_slice(&[
            premultiply(rgba[j + 2]),
            premultiply(rgba[j + 1]),
            premultiply(rgba[j]),
            rgba[j + 3],
        ]);
    }
    let result = bitmap.0;
    std::mem::forget(bitmap);
    Ok(result)
}
