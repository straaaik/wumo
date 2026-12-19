//! Общие условия для двух тестовых окон M1.2. Только встроенный STL.
use std::time::Duration;
use wumo_preview::{Preview, SIDE, Source, View};

pub const DISPLAY: Duration = Duration::from_millis(900);

pub fn title() -> String {
    format!("Wumo M1 · STL · {}", std::process::id())
}

// Готовим один кадр до создания окна. Время подготовки не является замером запуска.
pub fn fixture() -> Result<Vec<u8>, String> {
    let worker = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("wumo-render.exe");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut preview = Preview::new(worker, move |f| {
        let _ = tx.send(f);
    });
    let id = preview.open(Source::Sample, View::default());
    let f = rx
        .recv_timeout(Duration::from_secs(12))
        .map_err(|e| e.to_string())?;
    let pixels = f.rgba?;
    if id != f.id
        || pixels.len() != (SIDE * SIDE * 4) as usize
        || !pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255)
    {
        return Err("Неверный кадр тестовой детали".into());
    }
    // Хеш только для сравнения исходных байтов между движками.
    let hash = pixels.iter().fold(0xcbf29ce484222325u64, |v, b| {
        (v ^ *b as u64).wrapping_mul(0x100000001b3)
    });
    println!("FRAME {SIDE}x{SIDE} {hash:016x}");
    Ok(pixels)
}
