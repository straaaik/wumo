//! Изоляция процесса рендера в Windows.
mod child;
#[cfg(feature = "test-job")]
pub use child::{container, metrics};
#[cfg(feature = "compound")]
pub mod compound;
#[cfg(feature = "test-dpapi")]
pub mod dpapi;
#[cfg(feature = "local-models")]
pub mod local;
pub mod shelf;
mod window;
pub use child::{Job, Worker};
pub use window::{high_contrast, reduced_motion};

/// Удерживает каталог стенда от удаления или переименования без перехода по ссылке.
#[cfg(feature = "test-job")]
pub fn pin_directory(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::{
        fs, io,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}
