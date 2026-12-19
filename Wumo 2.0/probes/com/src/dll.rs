//! Испытание экспортов реальной DLL без DllRegisterServer и без запуска Проводника.
use super::{classes::CLASSES, initialize, object, pixels, stream_test, thumbnail};
use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{Com::IClassFactory, LibraryLoader::*, Threading::*},
};
use windows_core::{GUID, HRESULT, Interface, PCWSTR, Result, s};
use wumo_preview::{DEMO, MeshFormat, SIDE};
type GetClass = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type CanUnload = unsafe extern "system" fn() -> HRESULT;

fn usage() -> Result<(u32, u32)> {
    let mut count = 0;
    // SAFETY: псевдодескриптор текущего процесса, счётчик принадлежит вызову.
    unsafe {
        let process = GetCurrentProcess();
        GetProcessHandleCount(process, &mut count)?;
        Ok((count, GetGuiResources(process, GR_GDIOBJECTS)))
    }
}

fn idle(can: CanUnload) {
    let start = Instant::now();
    loop {
        // SAFETY: экспорт загруженного модуля, до FreeLibrary.
        let state = unsafe { can() };
        if state == S_OK {
            return;
        }
        assert_eq!(state, S_FALSE);
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "Остались ссылки DLL"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn cycle(path: PCWSTR, index: usize, bytes: &[u8], block: bool) -> Result<u64> {
    let (class, _) = CLASSES[index];
    // SAFETY: абсолютный путь к подготовленной локальной DLL, блок path жив до
    // конца цикла. Типы функций соответствуют двум проверенным экспортам COM.
    let (module, get, can) = unsafe {
        let module = LoadLibraryExW(
            path,
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?;
        let get = GetProcAddress(module, s!("DllGetClassObject")).ok_or(E_FAIL)?;
        let can = GetProcAddress(module, s!("DllCanUnloadNow")).ok_or(E_FAIL)?;
        assert!(GetProcAddress(module, s!("DllRegisterServer")).is_none());
        (
            module,
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClass>(get),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CanUnload>(can),
        )
    };
    let mut raw = std::ptr::null_mut();
    // SAFETY: действительные GUID и указатель результата. from_raw забирает
    // ссылку только после успешного запроса фабрики.
    let factory = unsafe {
        assert_eq!(can(), S_OK);
        assert_eq!(
            get(&GUID::zeroed(), &IClassFactory::IID, &mut raw),
            CLASS_E_CLASSNOTAVAILABLE
        );
        assert!(raw.is_null());
        assert_eq!(get(&class, &GUID::zeroed(), &mut raw), E_NOINTERFACE);
        assert!(raw.is_null());
        get(&class, &IClassFactory::IID, &mut raw).ok()?;
        assert!(!raw.is_null());
        IClassFactory::from_raw(raw)
    };
    // SAFETY: активная DLL, проверка блокировки после освобождения фабрики.
    unsafe {
        assert_eq!(can(), S_FALSE);
        factory.LockServer(true)?;
        drop(factory);
        assert_eq!(can(), S_FALSE);
    }
    let factory = unsafe {
        // SAFETY: вызывающий владеет новым слотом и одной полученной ссылкой.
        get(&class, &IClassFactory::IID, &mut raw).ok()?;
        let f = IClassFactory::from_raw(raw);
        f.LockServer(false)?;
        f
    };
    if block {
        stream_test::check_lengths(&factory)?;
        stream_test::check_queue(&factory, move || {
            let mut slot = std::ptr::null_mut();
            // SAFETY: модуль загружен до конца check_queue. Второй поток
            // получает свою фабрику из того же экспорта в своём MTA.
            unsafe {
                get(&class, &IClassFactory::IID, &mut slot).ok()?;
                if slot.is_null() {
                    return Err(E_FAIL.into());
                }
                Ok(IClassFactory::from_raw(slot))
            }
        })?;
        let release = stream_test::blocked_readers(&factory)?;
        drop(factory);
        // SAFETY: библиотека остаётся загруженной, читатель ещё работает.
        assert_eq!(unsafe { can() }, S_FALSE);
        release();
        idle(can);
        println!("PASS DLL timeout references=0 reader=busy unload=deferred");
        // SAFETY: заново получаем одну ссылку по корректной паре GUID.
        unsafe { get(&class, &IClassFactory::IID, &mut raw).ok()? };
    } else {
        // SAFETY: перенос ссылки в сырой слот до восстановления типа ниже.
        raw = factory.into_raw();
    }
    // SAFETY: ровно одна переданная ссылка на IClassFactory.
    let factory = unsafe { IClassFactory::from_raw(raw) };
    let failed = object(&factory)?;
    initialize(&failed, b"invalid")?;
    assert_eq!(thumbnail(&failed, SIDE).err().unwrap().code(), E_FAIL);
    drop(failed);
    let provider = object(&factory)?;
    drop(factory);
    // SAFETY: интерфейс подписан на модуль до освобождения provider.
    assert_eq!(unsafe { can() }, S_FALSE);
    initialize(&provider, bytes)?;
    let image = thumbnail(&provider, SIDE)?;
    drop(provider);
    idle(can);
    // SAFETY: последняя COM-ссылка отпущена, завершение читателей проверено.
    // Владение HBITMAP уже у клиента. При ошибке до этого пункта тестовый
    // процесс выходит без принудительной выгрузки работающего кода.
    unsafe {
        FreeLibrary(module)?;
        assert!(GetModuleHandleW(path).is_err());
    }
    let rgba = pixels(&image, SIDE);
    Ok(rgba.iter().fold(0xcbf29ce484222325u64, |h, p| {
        (h ^ u64::from(*p)).wrapping_mul(0x100000001b3)
    }))
}

pub fn check() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(2);
    let path = std::path::PathBuf::from(args.next().ok_or("Нет DLL")?).canonicalize()?;
    let fixtures = std::path::PathBuf::from(args.next().ok_or("Нет каталога примеров")?);
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    name.push(0);
    let mut models = Vec::new();
    for (_, format) in CLASSES {
        models.push(if format == MeshFormat::Stl {
            DEMO.to_vec()
        } else {
            std::fs::read(fixtures.join(format!(
                "{}{}",
                super::sample_name(format),
                std::str::from_utf8(format.extension())?
            )))?
        });
    }
    let mut triangle = None;
    let mut picture = None;
    let mut baseline = (0, 0);
    let warmup = CLASSES.len();
    for pass in 0..(warmup + 100) {
        let i = pass % CLASSES.len();
        let hash = cycle(PCWSTR(name.as_ptr()), i, &models[i], pass == 0)?;
        if i == 0 {
            assert_eq!(hash, 0xe9f42ca3a28ad5f7);
        } else {
            let sample = super::sample_name(CLASSES[i].1);
            let previous = if sample == "preview" {
                &mut picture
            } else {
                &mut triangle
            };
            assert_eq!(
                hash,
                *previous.get_or_insert(hash),
                "{sample} {:?}",
                CLASSES[i].1
            );
        }
        if pass + 1 >= warmup && (pass + 1 - warmup).is_multiple_of(10) {
            let counts = usage()?;
            if pass + 1 == warmup {
                baseline = counts;
            }
            println!(
                "DLL cycles={} handles={} gdi={}",
                pass + 1 - warmup,
                counts.0,
                counts.1
            );
        }
    }
    let end = usage()?;
    assert_eq!(end.1, baseline.1);
    assert!(end.0 <= baseline.0 + 2);
    println!(
        "PASS DLL load_unload=100 formats={} failures=100 hashes=identical gdi_delta=0",
        CLASSES.len()
    );
    Ok(())
}
