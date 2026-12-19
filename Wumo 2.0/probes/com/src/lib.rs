//! Лабораторная DLL поставщика миниатюр. Не экспортирует функцию регистрации.
#![deny(unsafe_op_in_unsafe_fn)]
mod classes;
mod provider;
mod source;
use provider::{FACTORIES, Factory, LIVE, LOCKS};
use std::{
    ffi::{OsString, c_void},
    os::windows::ffi::OsStringExt,
    panic::catch_unwind,
    path::PathBuf,
    sync::atomic::Ordering::SeqCst,
};
use windows::Win32::{
    Foundation::*,
    System::{
        Com::{CoUninitialize, IClassFactory},
        LibraryLoader::*,
    },
};
use windows_core::{GUID, HRESULT, Interface, PCWSTR, Result};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: создаётся только после входа в COM на потоке чтения.
        unsafe { CoUninitialize() };
    }
}

fn renderer() -> Result<PathBuf> {
    let mut module = HMODULE::default();
    let mut buffer = vec![0u16; 32768];
    // SAFETY: передаём адрес функции этого модуля с FROM_ADDRESS. Ссылка
    // поставщика удерживает DLL. Заимствованный HMODULE освобождать нельзя.
    let len = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(DllGetClassObject as *const () as *const u16),
            &mut module,
        )?;
        GetModuleFileNameW(Some(module), &mut buffer)
    } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(E_FAIL.into());
    }
    let path = PathBuf::from(OsString::from_wide(&buffer[..len]));
    if !path.is_absolute() {
        return Err(E_FAIL.into());
    }
    Ok(path.with_file_name("wumo-render.exe"))
}

/// # Safety
/// Вызывающий соблюдает ABI COM. Оба GUID валидны до возврата, out указывает
/// на доступный для записи отдельный слот. Успех передаёт вызывающему одну ссылку.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    catch_unwind(|| {
        if out.is_null() {
            return E_POINTER;
        }
        // SAFETY: действительный слот по контракту. На любой ошибке он пуст.
        unsafe {
            out.write(std::ptr::null_mut());
        }
        if class.is_null() || iid.is_null() {
            return E_POINTER;
        }
        // SAFETY: оба GUID принадлежат вызывающему и проверены на null.
        let id = unsafe { *class };
        let Some((_, format)) = classes::CLASSES.iter().find(|(cls, _)| *cls == id) else {
            return CLASS_E_CLASSNOTAVAILABLE;
        };
        let factory: IClassFactory = Factory::new(*format).into();
        // SAFETY: QI создаёт самостоятельную ссылку, локальная освобождается при выходе.
        unsafe { factory.query(iid, out) }
    })
    .unwrap_or(E_UNEXPECTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    catch_unwind(|| {
        if FACTORIES.load(SeqCst) == 0
            && LIVE.load(SeqCst) == 0
            && LOCKS.load(SeqCst) == 0
            && source::READERS.load(SeqCst) == 0
            && source::readers_finished()
        {
            S_OK
        } else {
            S_FALSE
        }
    })
    .unwrap_or(S_FALSE)
}
