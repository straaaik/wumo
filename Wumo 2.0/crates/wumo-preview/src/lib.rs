//! Общая модель двух экспериментальных окон Wumo.
#![forbid(unsafe_code)]
#[cfg(feature = "model-files")]
pub mod quick;
mod session;
pub use session::*;
pub use wumo_core::{FORMATS, MeshFormat};
pub use wumo_win::shelf;
pub use wumo_win::{high_contrast, reduced_motion};

/// Снимок для проверки интерфейса или сравнения с эталоном. Перезапись исключена.
pub fn save(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("Укажите расширение .png".into());
    }
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut output = encoder.write_header().map_err(|e| e.to_string())?;
        output.write_image_data(rgba).map_err(|e| e.to_string())?;
        output.finish().map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::File::create_new(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "Файл уже есть. Выберите другое имя"
        } else {
            "Ошибка создания файла"
        }
    })?;
    use std::io::Write;
    file.write_all(&encoded)
        .map_err(|_| "Не удалось записать PNG".into())
}
