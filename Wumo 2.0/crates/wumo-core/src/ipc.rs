//! Заголовок сообщений просмотра. Размер тела не включает сам заголовок.
pub const VERSION: u16 = 1;
pub const OPEN: u16 = 1;
pub const FRAME: u16 = 2;
pub const CONFIRM: u16 = 3;
/// OPEN оставляет прежнее поле из четырёх байтов. В OPEN_EXT перед
/// расширением с точкой находится его длина в байтах (u8).
pub const OPEN_EXT: u16 = 4;
/// Подтверждение для стенда. Три u64 в наносекундах, без имён и путей.
pub const CONFIRM_TIMED: u16 = 5;
pub const CONFIRMED_TIMED: u16 = 0x8005;
/// Подтверждение с указанием фактически выбранного источника для 3MF.
pub const CONFIRM_SOURCE: u16 = 6;
pub const CONFIRMED_MESH: u16 = 0x8006;
pub const CONFIRMED_PICTURE: u16 = 0x8007;
pub const MAX_EXTENSION: usize = 16;
pub const CONFIRMED: u16 = 0x8003;

/// Общие коды отрицательного ответа v1. Неизвестный код не принимается
/// за ошибку модели. Статус 0 зарезервирован для успешного кадра.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[repr(u32)]
pub enum RenderError {
    Invalid = 1,
    Memory = 2,
    BadFrame = 3,
    Truncated = 4,
    Limit = 5,
    MeshLimit = 6,
    PolygonLimit = 7,
    NoPreview = 8,
    F3dUnavailable = 9,
}

impl RenderError {
    pub fn from_status(status: u32) -> Option<Self> {
        [
            Self::Invalid,
            Self::Memory,
            Self::BadFrame,
            Self::Truncated,
            Self::Limit,
            Self::MeshLimit,
            Self::PolygonLimit,
            Self::NoPreview,
            Self::F3dUnavailable,
        ]
        .into_iter()
        .find(|code| *code as u32 == status)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => "Файл повреждён или не содержит видимых граней",
            Self::Memory => "Недостаточно памяти для рендера",
            Self::BadFrame => "Ошибка параметров кадра",
            Self::Truncated => "Передан неполный файл",
            Self::Limit => "Размер модели превышает допустимый предел",
            Self::MeshLimit => "Текстовый STL превышает 128 МиБ или миллион граней",
            Self::PolygonLimit => "Слишком много вершин, граней или свойств модели",
            Self::NoPreview => "В файле нет доступной миниатюры",
            Self::F3dUnavailable => {
                "Для просмотра этой модели нужен модуль F3D. В этой сборке он недоступен"
            }
        }
    }
}

pub fn header(length: u32, op: u16, id: u32) -> [u8; 12] {
    let mut data = [0; 12];
    data[..4].copy_from_slice(&length.to_le_bytes());
    data[4..6].copy_from_slice(&VERSION.to_le_bytes());
    data[6..8].copy_from_slice(&op.to_le_bytes());
    data[8..].copy_from_slice(&id.to_le_bytes());
    data
}
