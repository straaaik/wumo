use windows_sys::Win32::UI::{
    Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
    WindowsAndMessaging::*,
};

pub fn reduced_motion() -> bool {
    let mut enabled = 0i32;
    // SAFETY: только чтение в BOOL требуемой длины, никаких системных записей.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0);
    }
    enabled == 0
}

pub fn high_contrast() -> bool {
    let mut config = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: структура содержит корректный cbSize, указатель ограничен вызовом.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            config.cbSize,
            (&raw mut config).cast(),
            0,
        );
    }
    config.dwFlags & HCF_HIGHCONTRASTON != 0
}
