//! Тестовый адаптер защиты WSC1 текущего пользователя. Используется только
//! отдельным примером. Профиль, путь к журналу и регистрацию форматов не знает.
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const MAX_BLOCK: usize = 98 << 20;

struct LocalBlob(CRYPT_INTEGER_BLOB);

impl Drop for LocalBlob {
    fn drop(&mut self) {
        // SAFETY: создаётся только для успешно полученного блока DPAPI.
        // Владелец единственный. Освобождаем через LocalFree также при ошибке.
        unsafe {
            if !self.0.pbData.is_null() {
                let len = self.0.cbData as usize;
                if len <= MAX_BLOCK {
                    for i in 0..len {
                        self.0.pbData.add(i).write_volatile(0);
                    }
                }
                LocalFree(self.0.pbData.cast());
            }
        }
    }
}

pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    convert(data, false)
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    convert(data, true)
}

fn convert(data: &[u8], decrypt: bool) -> io::Result<Vec<u8>> {
    if !(1..=MAX_BLOCK).contains(&data.len()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: входной буфер жив до возврата синхронного API, DPAPI читает
    // входные байты. Адрес вывода принадлежит этому вызову. Запрос описания
    // отсутствует, поэтому отдельную строку освобождать не нужно.
    let ok = unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let blob = LocalBlob(output);
    let len = blob.0.cbData as usize;
    if blob.0.pbData.is_null() || !(1..=MAX_BLOCK).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::ErrorKind::OutOfMemory)?;
    // SAFETY: после успешного вызова DPAPI буфер содержит cbData байт.
    // Данные копируются до освобождения LocalBlob, ссылок наружу не отдаём.
    bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(blob.0.pbData, len) });
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_empty_input_before_any_windows_call() {
        for operation in [super::protect, super::unprotect] {
            assert_eq!(
                operation(&[]).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput
            );
        }
    }
}
