use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::{
    ffi::OsStrExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation},
    Security::SECURITY_ATTRIBUTES,
    System::{JobObjects::*, Pipes::CreatePipe, Threading::*},
};

#[cfg(feature = "test-job")]
pub mod container;
#[cfg(feature = "test-job")]
pub mod metrics;
#[cfg(test)]
mod parent_exit;

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Job(Arc<OwnedHandle>);

impl Job {
    #[cfg(feature = "test-job")]
    pub fn peak_bytes(&self) -> io::Result<usize> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: дескриптор задания жив, размер и тип соответствуют классу запроса.
        unsafe {
            check(QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            ))?;
        }
        Ok(info.PeakJobMemoryUsed)
    }

    /// Счётчик всех живых процессов задания, включая потомков тестового рендера.
    #[cfg(feature = "test-job")]
    pub fn active_count(&self) -> io::Result<u32> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: задание живо до возврата, указаны точный тип и размер структуры.
        unsafe {
            check(QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            ))?;
        }
        Ok(info.ActiveProcesses)
    }

    /// Проба REN-01. Настоящее задание с дескриптором без права назначения процесса.
    #[cfg(feature = "test-job")]
    pub fn without_assignment() -> io::Result<Self> {
        let job = Self::new()?;
        let mut restricted = null_mut();
        // SAFETY: оба псевдодескриптора относятся к вызывающему процессу.
        // Исходный Job жив до конца дублирования. У копии нет прав доступа,
        // и единственный владелец, OwnedHandle, закроет её при выходе.
        unsafe {
            let process = GetCurrentProcess();
            check(windows_sys::Win32::Foundation::DuplicateHandle(
                process,
                job.0.as_raw_handle(),
                process,
                &mut restricted,
                0,
                0,
                0,
            ))?;
            Ok(Self(Arc::new(OwnedHandle::from_raw_handle(restricted))))
        }
    }

    /// Только локальный стенд. В задании вместе с консольной программой
    /// может оказаться системный процесс. Проверяем имена именно в своём Job.
    #[cfg(feature = "test-job")]
    pub fn test_images(&self) -> io::Result<Vec<String>> {
        // JOBOBJECT_BASIC_PROCESS_ID_LIST с местом под 16 идентификаторов.
        // При нехватке буфера останавливаем тест, частичный список не используем.
        #[repr(C)]
        #[derive(Default)]
        struct List {
            assigned: u32,
            count: u32,
            ids: [usize; 16],
        }
        let mut list = List::default();
        let mut names = Vec::new();
        let job = self.0.as_raw_handle();
        // SAFETY: Job заимствован до конца вызова. Передаём полный размер
        // выровненной структуры и проверяем длину перед чтением массива.
        unsafe {
            check(QueryInformationJobObject(
                job,
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                size_of_val(&list) as u32,
                null_mut(),
            ))?;
        }
        let ids = list
            .ids
            .get(..list.count as usize)
            .ok_or(io::ErrorKind::InvalidData)?;
        for &id in ids {
            let mut path = vec![0u16; 32768];
            let mut n = path.len() as u32;
            // SAFETY: запрашиваем только сведения о процессе в тестовом задании.
            // OwnedHandle получает уникальный ненулевой HANDLE и закрывает его
            // на всех путях выхода. Длина пути передаётся в элементах UTF-16.
            unsafe {
                let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id as u32);
                if raw.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let process = OwnedHandle::from_raw_handle(raw);
                let mut belongs = 0;
                check(IsProcessInJob(process.as_raw_handle(), job, &mut belongs))?;
                if belongs == 0 {
                    continue;
                }
                check(QueryFullProcessImageNameW(
                    process.as_raw_handle(),
                    0,
                    path.as_mut_ptr(),
                    &mut n,
                ))?;
            }
            let path = String::from_utf16_lossy(&path[..n as usize]);
            names.push(
                path.rsplit('\\')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
            );
        }
        names.sort();
        Ok(names)
    }

    pub fn new() -> io::Result<Self> {
        Self::with_process_limit(768 << 20)
    }

    #[cfg(feature = "test-job")]
    pub fn small_for_test() -> io::Result<Self> {
        Self::with_process_limit(64 << 20)
    }

    fn with_process_limit(bytes: usize) -> io::Result<Self> {
        // SAFETY: задание без имени, не наследуется. Владелец единственного
        // HANDLE — Arc. При сбое настройки последний владелец закрывает его.
        unsafe {
            let raw = CreateJobObjectW(null(), null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(Arc::new(OwnedHandle::from_raw_handle(raw)));
            let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
                BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                    LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
                        | JOB_OBJECT_LIMIT_JOB_MEMORY,
                    ..Default::default()
                },
                ProcessMemoryLimit: bytes,
                JobMemoryLimit: 1024 << 20,
                ..Default::default()
            };
            check(SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(job)
        }
    }

    pub fn terminate(&self) {
        // SAFETY: пока есть self, дескриптор остаётся доступен, включая
        // конкурентную отмену и срабатывание таймера.
        unsafe {
            TerminateJobObject(self.0.as_raw_handle(), 1);
        }
    }
}

fn pipe(parent_reads: bool) -> io::Result<(File, OwnedHandle)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: 1,
        lpSecurityDescriptor: null_mut(),
    };
    // SAFETY: CreatePipe при успехе возвращает два разных дескриптора,
    // владение каждым передаётся ровно один раз. Родительский конец закрыт для наследования.
    unsafe {
        check(CreatePipe(&mut r, &mut w, &sa, 65536))?;
        let (parent, child) = if parent_reads { (r, w) } else { (w, r) };
        let parent = File::from_raw_handle(parent);
        let child = OwnedHandle::from_raw_handle(child);
        check(SetHandleInformation(
            parent.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            0,
        ))?;
        Ok((parent, child))
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: экземпляр создаётся только после успешной инициализации списка.
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

pub struct Worker {
    pub input: File,
    pub output: File,
    job: Job,
    process: OwnedHandle,
}

impl Worker {
    #[cfg(feature = "test-job")]
    pub fn exit_for_test(&self) -> io::Result<u32> {
        let process = self.process.as_raw_handle();
        let mut code = 0;
        // SAFETY: дескриптор процесса принадлежит Worker до возврата метода.
        unsafe {
            if WaitForSingleObject(process, 2500) != windows_sys::Win32::Foundation::WAIT_OBJECT_0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            check(GetExitCodeProcess(process, &mut code))?;
        }
        Ok(code)
    }

    pub fn spawn(executable: &OsStr, job: Job) -> io::Result<Self> {
        let mut path: Vec<_> = executable.encode_wide().collect();
        if path.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        path.push(0);
        let (input, stdin) = pipe(false)?;
        let (output, stdout) = pipe(true)?;
        let (errors, stderr) = pipe(true)?;
        let handles = [
            stdin.as_raw_handle(),
            stdout.as_raw_handle(),
            stderr.as_raw_handle(),
        ];
        let jobs = [job.0.as_raw_handle()];
        // SAFETY: HANDLE_LIST и JOB_LIST указывают на живые массивы до удаления
        // списка. Его буфер выровнен под usize и не перераспределяется.
        // Файл задаётся абсолютным lpApplicationName, аргументов командной строки нет.
        // При отказе JOB_LIST процесс не создаётся. Модель открывает вызывающий код
        // только после успешного возврата CreateProcessW.
        unsafe {
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let ptr = storage.as_mut_ptr().cast();
            check(InitializeProcThreadAttributeList(ptr, 2, 0, &mut size))?;
            let _list = Attributes(storage);
            for (key, values) in [
                (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_slice()),
                (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice()),
            ] {
                check(UpdateProcThreadAttribute(
                    ptr,
                    0,
                    key as usize,
                    values.as_ptr().cast(),
                    size_of_val(values),
                    null_mut(),
                    null(),
                ))?;
            }
            let si = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdInput: handles[0],
                    hStdOutput: handles[1],
                    hStdError: handles[2],
                    ..Default::default()
                },
                lpAttributeList: ptr,
            };
            let mut info = PROCESS_INFORMATION::default();
            check(CreateProcessW(
                path.as_ptr(),
                null_mut(),
                null(),
                null(),
                1,
                CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                null(),
                null(),
                &si.StartupInfo,
                &mut info,
            ))?;
            // У дочернего процесса нет диагностического протокола на stderr.
            drop(errors);
            drop(OwnedHandle::from_raw_handle(info.hThread));
            Ok(Self {
                input,
                output,
                job,
                process: OwnedHandle::from_raw_handle(info.hProcess),
            })
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.job.terminate();
        // SAFETY: процесс ещё принадлежит self. Ожидает только поток рендера.
        unsafe {
            WaitForSingleObject(self.process.as_raw_handle() as HANDLE, 1500);
        }
    }
}
