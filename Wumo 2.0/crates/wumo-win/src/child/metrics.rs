//! Показатели одного проверяемого процесса без перебора чужих процессов.
use super::{Worker, check};
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::GetProcessTimes,
    },
};

pub struct Meter(OwnedHandle);

impl Worker {
    pub fn meter(&self) -> io::Result<Meter> {
        Ok(Meter(self.process.try_clone()?))
    }
}

impl Meter {
    /// Текущие частное выделение и рабочий набор в байтах.
    pub fn memory(&self) -> io::Result<(usize, usize)> {
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut info = PROCESS_MEMORY_COUNTERS_EX {
            cb: size,
            ..Default::default()
        };
        // SAFETY: дескриптор остаётся открыт. API принимает начало расширенной
        // структуры счётчиков и её полный размер в байтах.
        unsafe {
            check(K32GetProcessMemoryInfo(
                self.0.as_raw_handle(),
                (&raw mut info).cast(),
                size,
            ))?;
        }
        Ok((info.PrivateUsage, info.WorkingSetSize))
    }

    pub fn cpu_us(&self) -> io::Result<u64> {
        let mut opened = FILETIME::default();
        let mut closed = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: четыре отдельных буфера FILETIME доступны для записи,
        // процесс закреплён дубликатом дескриптора на время запроса.
        unsafe {
            check(GetProcessTimes(
                self.0.as_raw_handle(),
                &mut opened,
                &mut closed,
                &mut kernel,
                &mut user,
            ))?;
        }
        let ticks = |value: FILETIME| {
            u64::from(value.dwHighDateTime) << 32 | u64::from(value.dwLowDateTime)
        };
        Ok((ticks(kernel) + ticks(user)) / 10)
    }
}
