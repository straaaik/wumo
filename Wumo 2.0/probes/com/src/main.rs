//! Изолированный тест M1.3, без регистрации классов и загрузки DLL Проводником.
#![deny(unsafe_op_in_unsafe_fn)]
mod classes;
mod dll;
mod provider;
mod source;
mod stream_test;
use provider::{Bitmap, Factory, GDI_ERRORS, LIVE, LOCKS, info};
use std::sync::atomic::Ordering::SeqCst;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Com::*,
    UI::Shell::{PropertiesSystem::*, *},
};
use windows_core::{IUnknown, Interface, Result};
use wumo_preview::{DEMO, MeshFormat, SIDE};

struct Apartment;
fn renderer() -> Result<std::path::PathBuf> {
    Ok(std::env::current_exe()
        .map_err(|_| E_FAIL)?
        .with_file_name("wumo-render.exe"))
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: создан только после успешного CoInitializeEx в этом же потоке.
        unsafe { CoUninitialize() };
    }
}

fn object(factory: &IClassFactory) -> Result<IThumbnailProvider> {
    // SAFETY: локальная фабрика передаёт одну ссылку запрошенного типа.
    unsafe { factory.CreateInstance(None::<&IUnknown>) }
}

fn initialize(provider: &IThumbnailProvider, bytes: &[u8]) -> Result<()> {
    let init: IInitializeWithStream = provider.cast()?;
    // SAFETY: синтетический массив жив до завершения вызова, SHCreateMemStream
    // создаёт собственное содержимое. Initialize сохраняет ссылку через AddRef.
    unsafe {
        let stream = SHCreateMemStream(Some(bytes)).ok_or(E_FAIL)?;
        init.Initialize(&stream, 0)
    }
}

fn thumbnail(provider: &IThumbnailProvider, side: u32) -> Result<Bitmap> {
    let mut handle = HBITMAP::default();
    let mut alpha = WTSAT_RGB;
    // SAFETY: оба выходных поля принадлежат этому вызову. При успехе
    // получаем владение GDI-объектом до Drop у Bitmap.
    let result = unsafe { provider.GetThumbnail(side, &mut handle, &mut alpha) };
    if result.is_err() {
        assert!(handle.is_invalid() && alpha == WTSAT_UNKNOWN);
    }
    result?;
    let bmp = Bitmap(handle);
    assert!(!bmp.0.is_invalid() && alpha == WTSAT_ARGB);
    Ok(bmp)
}

fn pixels(bitmap: &Bitmap, side: u32) -> Vec<u8> {
    pixels_with_alpha(bitmap, side, 255)
}

fn pixels_with_alpha(bitmap: &Bitmap, side: u32, peak: u8) -> Vec<u8> {
    let mut dib = DIBSECTION::default();
    let len = size_of::<DIBSECTION>() as i32;
    // SAFETY: GetObjectW получает правильный размер структуры. Объект не
    // освобождается, пока действуют ссылки на буфер его пикселей.
    let n = unsafe { GetObjectW(bitmap.0.into(), len, Some((&raw mut dib).cast())) };
    assert_eq!(n, len);
    let b = dib.dsBm;
    assert_eq!(
        (b.bmWidth, b.bmHeight, b.bmWidthBytes, b.bmBitsPixel),
        (side as i32, side as i32, 4 * side as i32, 32)
    );
    assert!(!b.bmBits.is_null());
    // SAFETY: длина и формат подтверждены через DIBSECTION, доступ только на чтение.
    let raw =
        unsafe { std::slice::from_raw_parts(b.bmBits.cast::<u8>(), (side * side * 4) as usize) };
    let mut top_down = vec![0u8; raw.len()];
    // SAFETY: отдельный DC текущего потока. HBITMAP не выбран в DC.
    // Буфер на side строк по side*4 байт, принудительно запрашиваем порядок сверху вниз.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let count = GetDIBits(
            dc,
            bitmap.0,
            0,
            side,
            Some(top_down.as_mut_ptr().cast()),
            &mut info(side),
            DIB_RGB_COLORS,
        );
        assert!(DeleteDC(dc).as_bool());
        count
    };
    assert_eq!(rows, side as i32);
    let mut rgba = raw.to_vec();
    let (mut clear, mut max_alpha) = (false, 0);
    for (p, gdi) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(top_down.as_chunks::<4>().0)
    {
        assert_eq!(p[..3], gdi[..3], "Неверный порядок строк");
        p.swap(0, 2);
        clear |= p[3] == 0;
        assert!(p[..3].iter().all(|&v| v <= p[3]));
        max_alpha = max_alpha.max(p[3]);
    }
    assert!(clear);
    assert_eq!(max_alpha, peak);
    rgba
}

fn check(factory: &IClassFactory) -> Result<Vec<u8>> {
    // SAFETY: вызовы через COM ABI в одном апартаменте, у всех аргументов
    // действительные ссылки, проверяем отказ агрегации и неизвестного IID.
    unsafe {
        let outer: IUnknown = factory.cast()?;
        assert_eq!(
            factory
                .CreateInstance::<_, IThumbnailProvider>(&outer)
                .unwrap_err()
                .code(),
            CLASS_E_NOAGGREGATION
        );
        assert_eq!(
            factory
                .CreateInstance::<_, IStream>(None::<&IUnknown>)
                .unwrap_err()
                .code(),
            E_NOINTERFACE
        );
        factory.LockServer(true)?;
        assert_eq!(LOCKS.load(SeqCst), 1);
        factory.LockServer(false)?;
    }
    assert_eq!(LIVE.load(SeqCst), 0);
    {
        let bad = object(factory)?;
        assert_eq!(
            thumbnail(&bad, 512).err().unwrap().code(),
            CO_E_NOTINITIALIZED
        );
        initialize(&bad, &DEMO[..85])?;
        assert_eq!(thumbnail(&bad, 512).err().unwrap().code(), E_FAIL);
    }
    assert_eq!(LIVE.load(SeqCst), 0);
    let provider = object(factory)?;
    initialize(&provider, DEMO)?;
    assert_eq!(
        initialize(&provider, DEMO).unwrap_err().code(),
        ERROR_ALREADY_INITIALIZED.to_hresult()
    );
    for size in [0, 15] {
        assert_eq!(
            thumbnail(&provider, size).err().unwrap().code(),
            E_INVALIDARG
        );
    }
    for (request, side) in [(16, 16), (256, 256), (1024, 512)] {
        let bmp = thumbnail(&provider, request)?;
        let _ = pixels(&bmp, side);
        println!("DIB requested={request} size={side}x{side} BGRA32 top_down=true alpha=true");
    }
    let bitmap = thumbnail(&provider, SIDE)?;
    drop(provider);
    assert_eq!(LIVE.load(SeqCst), 0);
    Ok(pixels(&bitmap, SIDE))
}

fn sample_name(format: MeshFormat) -> &'static str {
    if format.image_only() || format == MeshFormat::ThreeMf {
        "preview"
    } else {
        "triangle"
    }
}

fn check_formats(dir: &std::path::Path) -> std::result::Result<(), Box<dyn std::error::Error>> {
    // У Проводника формат будет задаваться CLSID. Здесь проверяем отдельные
    // локальные фабрики без регистрации и без передачи имени файла в COM.
    let mut triangle = None;
    let mut picture = None;
    for (_, format) in classes::CLASSES
        .into_iter()
        .filter(|(_, f)| *f != MeshFormat::Stl)
    {
        let name = std::str::from_utf8(&format.extension()[1..])?;
        let sample = sample_name(format);
        let reference = if sample == "preview" {
            &mut picture
        } else {
            &mut triangle
        };
        let factory: IClassFactory = Factory::new(format).into();
        let bad = object(&factory)?;
        initialize(&bad, b"invalid")?;
        assert_eq!(thumbnail(&bad, SIDE).err().unwrap().code(), E_FAIL);
        drop(bad);
        let bytes = std::fs::read(dir.join(format!("{sample}.{name}")))?;
        let provider = object(&factory)?;
        initialize(&provider, &bytes)?;
        let rgba = pixels(&thumbnail(&provider, SIDE)?, SIDE);
        drop(provider);
        if let Some(first) = &*reference {
            assert!(first == &rgba, "Отличается кадр {name}");
        } else {
            *reference = Some(rgba);
        }
        assert_eq!(LIVE.load(SeqCst), 0);
        println!("PASS COM {name} bad_stream=false_bitmap {sample}=identical");
    }
    if let Some(samples) = std::env::args_os().nth(3) {
        let samples = std::path::Path::new(&samples);
        let picture = picture.unwrap();
        let render = |name: &str,
                      format,
                      peak|
         -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
            let factory: IClassFactory = Factory::new(format).into();
            let provider = object(&factory)?;
            initialize(&provider, &std::fs::read(samples.join(name))?)?;
            Ok(pixels_with_alpha(&thumbnail(&provider, SIDE)?, SIDE, peak))
        };
        assert!(render("assembly.3MF", MeshFormat::ThreeMf, 255)? == picture);
        let mesh = render("missing-cover.3mf", MeshFormat::ThreeMf, 255)?;
        assert!(mesh != picture);
        assert!(render("broken-cover.3mf", MeshFormat::ThreeMf, 255)? == mesh);
        assert!(render("tail.GCODE", MeshFormat::GCode, 255)? == picture);
        let alpha = render("alpha.fcstd", MeshFormat::FreeCad, 128)?;
        let center = ((SIDE + 1) * SIDE * 2) as usize;
        assert_eq!(&alpha[center..center + 4], &[64, 20, 40, 128]);
        assert_eq!(LIVE.load(SeqCst), 0);
        println!("PASS COM 3mf=cover_and_mesh gcode=tail rgba_premultiplied=64,20,40,128");
    }
    Ok(())
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("Укажите новый PNG")?;
    // SAFETY: клиент инициализирует COM ровно один раз на текущем потоке.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _apartment = Apartment;
    if path == "--dll" {
        return dll::check();
    }
    let factory: IClassFactory = Factory::new(MeshFormat::Stl).into();
    let frame = check(&factory)?;
    if let Some(dir) = std::env::args_os().nth(2) {
        check_formats(std::path::Path::new(&dir))?;
    }
    stream_test::check_lengths(&factory)?;
    stream_test::check_queue(&factory, || Ok(Factory::new(MeshFormat::Stl).into()))?;
    stream_test::check(&factory, &frame)?;
    let sta = std::thread::spawn(|| -> Result<Vec<u8>> {
        // SAFETY: отдельный поток со своей инициализацией и парным CoUninitialize.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _apartment = Apartment;
        let factory: IClassFactory = Factory::new(MeshFormat::Stl).into();
        let provider = object(&factory)?;
        initialize(&provider, DEMO)?;
        let image = thumbnail(&provider, SIDE)?;
        Ok(pixels(&image, SIDE))
    })
    .join()
    .map_err(|_| "Сбой теста STA")??;
    assert!(sta == frame);
    println!("PASS STA and MTA identical");
    drop(factory);
    assert_eq!(provider::FACTORIES.load(SeqCst), 0);
    assert_eq!(LOCKS.load(SeqCst), 0);
    assert_eq!(LIVE.load(SeqCst), 0);
    assert_eq!(GDI_ERRORS.load(SeqCst), 0);
    assert_eq!(source::READERS.load(SeqCst), 0);
    let hash = frame.iter().fold(0xcbf29ce484222325u64, |v, b| {
        (v ^ *b as u64).wrapping_mul(0x100000001b3)
    });
    println!("FRAME {SIDE}x{SIDE} {hash:016x}");
    wumo_preview::save(std::path::Path::new(&path), SIDE, SIDE, &frame)?;
    println!("PASS COM live=0 locks=0");
    Ok(())
}
