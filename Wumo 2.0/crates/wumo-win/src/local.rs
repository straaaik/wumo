//! Метаданные локальной модели. Вызывать на фоновом потоке, не из обработчика ввода.
use std::os::windows::ffi::OsStrExt;
use std::{
    fs::{File, Metadata},
    io,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    System::Threading::WaitForSingleObject,
};

/// Однократный сигнал инвалидирует кэш даже при изменении без смены размера
/// и с той же отметкой времени. Имена файлов и содержимое не запрашиваются.
#[derive(Debug)]
pub struct DirectoryChange(isize);

impl DirectoryChange {
    pub fn for_file(path: &Path) -> Option<Self> {
        let mut directory: Vec<u16> = path.parent()?.as_os_str().encode_wide().collect();
        if directory.contains(&0) {
            return None;
        }
        directory.push(0);
        // SAFETY: нуль-терминированный буфер жив до возврата. Поддеревья исключены.
        // Ненулевой действительный дескриптор принадлежит единственному владельцу.
        let handle = unsafe {
            FindFirstChangeNotificationW(
                directory.as_ptr(),
                0,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            None
        } else {
            Some(Self(handle as isize))
        }
    }

    pub fn unchanged(&self) -> bool {
        // SAFETY: дескриптор действителен до Drop. Нулевой таймаут не блокирует ввод.
        unsafe { WaitForSingleObject(self.0 as _, 0) == WAIT_TIMEOUT }
    }
}
impl Drop for DirectoryChange {
    fn drop(&mut self) {
        // SAFETY: закрываем только собственный дескриптор сигнала и только один раз.
        unsafe {
            FindCloseChangeNotification(self.0 as _);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Version {
    pub bytes: u64,
    pub written: u64,
    pub created: u64,
    pub changed: Option<i64>,
    pub identity: Option<(u64, [u8; 16])>,
}

impl Version {
    pub fn cacheable(self) -> bool {
        self.identity.is_some() && self.changed.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    Folder,
    Offline,
    File(Version),
}

fn unavailable(attributes: u32) -> bool {
    attributes
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

fn classify(meta: &Metadata) -> Option<Entry> {
    if !meta.is_file() {
        Some(Entry::Folder)
    } else if unavailable(meta.file_attributes()) {
        Some(Entry::Offline)
    } else {
        None
    }
}

fn identify(file: &File) -> io::Result<Entry> {
    let meta = file.metadata()?;
    if let Some(other) = classify(&meta) {
        return Ok(other);
    }
    let mut id = FILE_ID_INFO::default();
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: заимствованный дескриптор остаётся жив на время вызовов. У каждого
    // класса сведений своя структура и точная длина. Владение не передаётся.
    let (has_id, has_basic) = unsafe {
        (
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            ) != 0,
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) != 0,
        )
    };
    Ok(Entry::File(Version {
        bytes: meta.file_size(),
        written: meta.last_write_time(),
        created: meta.creation_time(),
        changed: has_basic.then_some(basic.ChangeTime),
        identity: (has_id && id.FileId.Identifier != [0; 16])
            .then_some((id.VolumeSerialNumber, id.FileId.Identifier)),
    }))
}

/// Запрос только атрибутов. Известные облачные заглушки отсекаем до открытия.
pub fn inspect(path: &Path) -> io::Result<Entry> {
    let meta = std::fs::symlink_metadata(path)?;
    if let Some(other) = classify(&meta) {
        return Ok(other);
    }
    let handle = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_NO_RECALL)
        .open(path)?;
    identify(&handle)
}

/// Получаем поток только после назначения Job. Версия проверяется на самом
/// дескрипторе, из которого будут прочитаны байты, до первого Read.
pub fn open_checked(path: &Path, version: Version) -> io::Result<File> {
    if inspect(path)? != Entry::File(version) {
        return Err(io::Error::other("Файл изменился или недоступен"));
    }
    let file = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_NO_RECALL)
        .open(path)?;
    if identify(&file)? != Entry::File(version) {
        return Err(io::Error::other("Файл изменился перед чтением"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_and_recall_flags_prevent_open() {
        for flag in [
            FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        ] {
            assert!(unavailable(FILE_ATTRIBUTE_ARCHIVE | flag));
        }
        assert!(!unavailable(FILE_ATTRIBUTE_ARCHIVE));
    }
}
