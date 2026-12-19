//! Проба REN-03. Дочерний процесс без сетевых возможностей, без разрешения
//! создавать потомков. При отказе любой проверки обычного запуска нет.
use super::{Attributes, Job, check, pipe};
use std::{
    ffi::{OsStr, c_void},
    fs::File,
    io::{self, Read},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0},
    Security::{
        Authorization::ConvertSidToStringSidW,
        Isolation::{
            CreateAppContainerProfile, DeleteAppContainerProfile,
            DeriveAppContainerSidFromAppContainerName,
        },
        *,
    },
    System::{
        Threading::*,
        WindowsProgramming::{
            PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
            PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
        },
    },
};

fn wide(s: &OsStr) -> io::Result<Vec<u16>> {
    let mut v: Vec<_> = s.encode_wide().collect();
    if v.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    v.push(0);
    Ok(v)
}

fn command_line(command: &Command) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    for arg in std::iter::once(command.get_program()).chain(command.get_args()) {
        let mut words = wide(arg)?;
        words.pop();
        // Стенд использует только файлы и фиксированные параметры. Сложные
        // случаи экранирования не поддерживаются и отклоняются до запуска.
        if words.contains(&34) || words.last() == Some(&92) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if !line.is_empty() {
            line.push(32);
        }
        line.push(34);
        line.extend(words);
        line.push(34);
    }
    line.push(0);
    if line.len() > 32767 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(line)
}

fn environment(command: &Command) -> io::Result<Vec<u16>> {
    let mut entries = Vec::new();
    for (name, value) in command.get_envs() {
        let Some(value) = value else { continue };
        let key = name
            .to_str()
            .ok_or(io::ErrorKind::InvalidInput)?
            .to_ascii_uppercase();
        if !matches!(
            key.as_str(),
            "TEMP"
                | "TMP"
                | "USERPROFILE"
                | "HOME"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "XDG_CACHE_HOME"
                | "XDG_CONFIG_HOME"
                | "SYSTEMROOT"
                | "WINDIR"
                | "PATH"
                | "LP_NUM_THREADS"
        ) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut kv = std::ffi::OsString::from(key);
        kv.push("=");
        kv.push(value);
        entries.push(wide(&kv)?);
    }
    entries.sort();
    let mut block: Vec<u16> = entries.into_iter().flatten().collect();
    if block.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    block.push(0);
    Ok(block)
}

pub struct Container(PSID);
impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: DeriveAppContainerSidFromAppContainerName и
        // CreateAppContainerProfile возвращают SID для освобождения FreeSid.
        unsafe {
            FreeSid(self.0);
        }
    }
}

impl Container {
    fn name(id: &str) -> io::Result<Vec<u16>> {
        if !(1..=29).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        wide(OsStr::new(&format!("Wumo.CadLab.{id}")))
    }

    /// Только выделенная ВМ. Существующий профиль не открываем и не удаляем.
    /// На аварийных ветках сам тест запускается отдельно от владельца профиля.
    pub fn in_disposable_vm(id: &str, action: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let name = Self::name(id)?;
        let mut sid = null_mut();
        // SAFETY: три строки с завершающим NUL живы до конца вызова.
        // Возможностей нет. Профиль принадлежит нам только при S_OK.
        let result = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        if result != 0 {
            return Err(io::Error::other(format!(
                "Создание тестового профиля {result:#x}"
            )));
        }
        let result = if sid.is_null() {
            Err(io::Error::other("Не выдан SID нового профиля"))
        } else {
            drop(Self(sid));
            action()
        };
        // SAFETY: удаляется только успешно созданный этим вызовом профиль.
        let cleanup = unsafe { DeleteAppContainerProfile(name.as_ptr()) };
        if cleanup != 0 {
            return Err(io::Error::other(format!(
                "Очистка профиля ВМ {cleanup:#x}, результат проверки {result:?}"
            )));
        }
        result
    }

    pub fn for_kit(id: &str) -> io::Result<Self> {
        let name = Self::name(id)?;
        let mut ptr = null_mut();
        // SAFETY: имя завершается NUL. Вычисляем только SID, не создаём
        // профиль, пользовательский каталог или запись регистрации.
        let result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut ptr) };
        if result < 0 || ptr.is_null() {
            return Err(io::Error::other(format!("Не получен SID {result:#x}")));
        }
        Ok(Self(ptr))
    }

    pub fn sid_string(&self) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: self удерживает корректный SID. Успешный вызов возвращает
        // выделенную строку с NUL, освобождаем её до возврата.
        unsafe {
            check(ConvertSidToStringSidW(self.0, &mut text))?;
            let mut n = 0;
            while *text.add(n) != 0 {
                n += 1;
            }
            let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
            LocalFree(text.cast());
            Ok(result)
        }
    }

    fn verify(&self, process: HANDLE) -> io::Result<()> {
        let mut raw = null_mut();
        // SAFETY: проверяем токен созданного приостановленного процесса.
        let token = unsafe {
            check(OpenProcessToken(process, TOKEN_QUERY, &mut raw))
                .map_err(|e| io::Error::other(format!("OpenProcessToken {e}")))?;
            OwnedHandle::from_raw_handle(raw)
        };
        let query = |kind| -> io::Result<Vec<usize>> {
            let mut fields = vec![0usize; 256];
            let mut used = 0;
            // SAFETY: выровненный буфер ограничен переданным размером в байтах.
            unsafe {
                check(GetTokenInformation(
                    token.as_raw_handle(),
                    kind,
                    fields.as_mut_ptr().cast(),
                    std::mem::size_of_val(fields.as_slice()) as u32,
                    &mut used,
                ))
                .map_err(|e| io::Error::other(format!("GetTokenInformation({kind}) {e}")))?;
            }
            if used < 4 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(fields)
        };
        // IsAppContainer и IsLessPrivilegedAppContainer возвращают DWORD,
        // первый DWORD TOKEN_GROUPS — число выданных возможностей.
        let is_box = query(TokenIsAppContainer)?[0] as u32;
        let lpac = query(TokenIsLessPrivilegedAppContainer)?[0] as u32;
        let caps = query(TokenCapabilities)?[0] as u32;
        let sid = query(TokenAppContainerSid)?;
        // SAFETY: TokenAppContainerSid содержит TOKEN_APPCONTAINER_INFORMATION,
        // указатель на SID действителен только при живом буфере sid.
        let same = unsafe {
            let actual = (*sid.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
            !actual.is_null() && EqualSid(actual, self.0) != 0
        };
        if (is_box, lpac, caps, same) != (1, 1, 0, true) {
            return Err(io::Error::other(format!(
                "Проверка токена app={is_box} lpac={lpac} caps={caps} sid={same}"
            )));
        }
        Ok(())
    }

    /// Ограниченный запуск для стенда. Если job не задан, вызывающий
    /// процесс уже должен находиться в задании импорта.
    pub fn spawn(&self, command: &Command, job: Option<&Job>) -> io::Result<Process> {
        let executable = std::path::Path::new(command.get_program());
        let cwd = command
            .get_current_dir()
            .ok_or(io::ErrorKind::InvalidInput)?;
        if !executable.is_absolute() || !cwd.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let program = wide(executable.as_os_str())?;
        let mut args = command_line(command)?;
        let dir = wide(cwd.as_os_str())?;
        let env = environment(command)?;
        let (output, stdout) = pipe(true)?;
        let (stdin_write, stdin) = pipe(false)?;
        drop(stdin_write);
        let stderr = File::options().write(true).open("NUL")?;
        let handles = [
            stdin.as_raw_handle(),
            stdout.as_raw_handle(),
            stderr.as_raw_handle(),
        ];
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: self.0,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let optout = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
        let restricted = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
        let job_handle = job.map_or(null_mut(), |j| j.0.as_raw_handle());
        let count = if job.is_some() { 5 } else { 4 };
        // SAFETY: значения атрибутов и их владельцы живут до удаления списка.
        // Наследуются только три явно перечисленных дескриптора. Код процесса
        // не начинает выполняться до проверки токена и членства в задании.
        unsafe {
            check(SetHandleInformation(
                handles[2],
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let ptr = storage.as_mut_ptr().cast();
            check(InitializeProcThreadAttributeList(ptr, count, 0, &mut size))?;
            let _list = Attributes(storage);
            let add = |key: u32, val: *const c_void, len| {
                check(UpdateProcThreadAttribute(
                    ptr,
                    0,
                    key as usize,
                    val,
                    len,
                    null_mut(),
                    null(),
                ))
                .map_err(|e| io::Error::other(format!("UpdateProcThreadAttribute({key}) {e}")))
            };
            add(
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_ptr().cast(),
                size_of_val(&handles),
            )?;
            add(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                (&raw const caps).cast(),
                size_of_val(&caps),
            )?;
            add(
                PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                (&raw const optout).cast(),
                size_of_val(&optout),
            )?;
            add(
                PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                (&raw const restricted).cast(),
                size_of_val(&restricted),
            )?;
            if job.is_some() {
                add(
                    PROC_THREAD_ATTRIBUTE_JOB_LIST,
                    (&raw const job_handle).cast(),
                    size_of_val(&job_handle),
                )?;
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
                program.as_ptr(),
                args.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                dir.as_ptr(),
                &si.StartupInfo,
                &mut info,
            ))
            .map_err(|e| io::Error::other(format!("CreateProcessW {e}")))?;
            let child = Process {
                output,
                process: OwnedHandle::from_raw_handle(info.hProcess),
            };
            let thread = OwnedHandle::from_raw_handle(info.hThread);
            self.verify(child.process.as_raw_handle())?;
            let mut member = 0;
            check(windows_sys::Win32::System::JobObjects::IsProcessInJob(
                child.process.as_raw_handle(),
                job_handle,
                &mut member,
            ))
            .map_err(|e| io::Error::other(format!("IsProcessInJob {e}")))?;
            if member == 0 {
                return Err(io::Error::other("Внешний процесс вне задания Windows"));
            }
            if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(child)
        }
    }
}

pub struct Process {
    output: File,
    process: OwnedHandle,
}
impl Process {
    /// Время чтения ограничивает наблюдатель задания в родительском процессе.
    pub fn read(mut self, max: usize) -> io::Result<(u32, Vec<u8>)> {
        let mut bytes = Vec::new();
        (&mut self.output)
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > max {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut code = 0;
        // SAFETY: self.process удерживает дескриптор до конца вызова.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), 2000) != WAIT_OBJECT_0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            check(GetExitCodeProcess(self.process.as_raw_handle(), &mut code))?;
        }
        Ok((code, bytes))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: владеем созданным процессом. Отказ до ResumeThread также
        // завершает его, не оставляя приостановленного дочернего процесса.
        unsafe {
            let handle = self.process.as_raw_handle();
            if WaitForSingleObject(handle, 0) != WAIT_OBJECT_0 {
                TerminateProcess(handle, 1);
                WaitForSingleObject(handle, 1500);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_identity_rejects_paths_and_ambiguous_names() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "a b",
            "a\0b",
            "A",
            &"a".repeat(30),
        ] {
            assert!(Container::for_kit(name).is_err());
        }
        let sid = |name| Container::for_kit(name).unwrap().sid_string().unwrap();
        assert_eq!(sid("kit-1"), sid("kit-1"));
        assert_ne!(sid("kit-1"), sid("kit-2"));
    }

    #[test]
    fn launch_block_ignores_parent_and_refuses_unexpected_keys() {
        let mut command = Command::new(r"C:\Пример стенда\canary.exe");
        command.arg("--canary").arg("8080");
        assert_eq!(
            String::from_utf16(&command_line(&command).unwrap()).unwrap(),
            "\"C:\\Пример стенда\\canary.exe\" \"--canary\" \"8080\"\0"
        );
        assert!(environment(&command).is_err());
        command.env("tmp", r"C:\test").env("home", r"C:\test");
        assert_eq!(
            String::from_utf16(&environment(&command).unwrap()).unwrap(),
            "HOME=C:\\test\0TMP=C:\\test\0\0"
        );
        command.env("EXTRA", "test");
        assert!(environment(&command).is_err());
        command.arg("unescaped\"argument");
        assert!(command_line(&command).is_err());
    }
}
