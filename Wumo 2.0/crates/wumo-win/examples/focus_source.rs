//! Изолированный источник для M1.2. Не подключается к Проводнику или глобальному вводу.
//! Измеряем на собственном окне и только читаем состояние окна дочерней пробы.
#![windows_subsystem = "windows"]
#![deny(unsafe_op_in_unsafe_fn)]
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::CREATE_NO_WINDOW},
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};
use windows_sys::core::w;

static LOST_FOCUS: AtomicU32 = AtomicU32::new(0);
static INACTIVE: AtomicU32 = AtomicU32::new(0);

// SAFETY: зарегистрирована только для собственного класса. Сообщения передаёт
// оконный поток Win32. Счётчики живут до завершения процесса, указатели не читаем.
unsafe extern "system" fn source_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_ACTIVATE && w as u16 == WA_INACTIVE as u16 {
        INACTIVE.fetch_add(1, Relaxed);
    }
    if msg == WM_COMMAND && (w >> 16) as u16 == EN_KILLFOCUS as u16 {
        LOST_FOCUS.fetch_add(1, Relaxed);
    }
    // SAFETY: все аргументы получены от диспетчера Win32 и не изменены.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

struct Source {
    window: HWND,
    field: HWND,
}
impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: владеем родителем на создавшем его потоке. Вместе с ним
        // Windows удаляет дочернее поле. Пользователь мог уже закрыть окно.
        unsafe {
            if IsWindow(self.window) != 0 {
                DestroyWindow(self.window);
            }
        }
    }
}

fn pump() {
    // SAFETY: извлекаем сообщения только своей очереди, MSG инициализируется
    // PeekMessageW до передачи в DispatchMessageW.
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Source {
    fn new() -> io::Result<Self> {
        // SAFETY: имена классов и надписи UTF-16 статические, hInstance
        // текущего EXE заимствован до выхода, класс локален процессу.
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(io::Error::last_os_error());
            }
            let wc = WNDCLASSW {
                lpfnWndProc: Some(source_proc),
                hInstance: instance,
                lpszClassName: w!("Wumo.M1.FocusSource"),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(io::Error::last_os_error());
            }
            let hwnd = CreateWindowExW(
                0,
                wc.lpszClassName,
                w!("Wumo M1 · Проверка фокуса"),
                WS_CAPTION | WS_SYSMENU,
                32,
                48,
                390,
                100,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut source = Self {
                window: hwnd,
                field: null_mut(),
            };
            // Поле только для чтения. Текст и нажатия не собираем.
            source.field = CreateWindowExW(
                0,
                w!("EDIT"),
                w!("Деталь с вырезом.STL"),
                WS_CHILD | WS_VISIBLE | ES_READONLY as u32,
                0,
                0,
                390,
                100,
                hwnd,
                null_mut(),
                instance,
                null(),
            );
            if source.field.is_null() {
                return Err(io::Error::last_os_error());
            }
            // Первый показ может унаследовать SW_HIDE от стартового процесса.
            ShowWindow(hwnd, SW_SHOW);
            if IsWindowVisible(hwnd) == 0 {
                ShowWindow(hwnd, SW_SHOW);
            }
            Ok(source)
        }
    }

    fn sample(&self) -> io::Result<(bool, bool, bool)> {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: передаём полностью выделенную структуру с размером.
        // HWND чужих приложений не сохраняем и не выводим.
        unsafe {
            if GetGUIThreadInfo(0, &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok((
                GetForegroundWindow() == self.window,
                info.hwndActive == self.window,
                info.hwndFocus == self.field,
            ))
        }
    }

    fn arm(&self) -> io::Result<()> {
        let start = Instant::now();
        loop {
            pump();
            // SAFETY: работаем только с созданными выше окнами своего потока.
            if unsafe { GetForegroundWindow() == self.window } {
                break;
            }
            // SAFETY: проверяем жизнь собственного окна на его потоке.
            if unsafe { IsWindow(self.window) } == 0 || start.elapsed() > Duration::from_secs(45) {
                return Err(io::Error::other(
                    "BLOCKED тестовый источник не получил передний план",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // Дождаться окончания щелчка, которым оператор вывел источник вперёд.
        // Во время самой пробы фокус никогда не восстанавливаем.
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_millis(650) {
            pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: перевод фокуса только между родителем и его собственным
        // EDIT. Проверяем, что счётчик видит даже краткую потерю фокуса.
        unsafe {
            SetFocus(self.field);
            LOST_FOCUS.store(0, Relaxed);
            SetFocus(self.window);
            SetFocus(self.field);
        }
        pump();
        if LOST_FOCUS.swap(0, Relaxed) == 0 || self.sample()? != (true, true, true) {
            return Err(io::Error::other("FAIL контрольный перевод фокуса"));
        }
        INACTIVE.store(0, Relaxed);
        println!("CONTROL loss_detected=true");
        Ok(())
    }
}

fn visible(pid: u32, title: &[u16]) -> bool {
    // SAFETY: title создан с замыкающим нулём. Дескриптор не сохраняем,
    // PID сверяем с живым дочерним процессом. Чтение без изменения окна.
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        let mut owner = 0;
        let mut rect = RECT::default();
        !hwnd.is_null()
            && GetWindowThreadProcessId(hwnd, &mut owner) != 0
            && owner == pid
            && IsWindowVisible(hwnd) != 0
            && IsIconic(hwnd) == 0
            && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST as isize != 0
            && GetWindowRect(hwnd, &mut rect) != 0
            && rect.right > rect.left
            && rect.bottom > rect.top
    }
}

fn run(source: &Source, name: &str) -> io::Result<()> {
    let path = match name {
        "Slint" => "target/slint-release/release/examples/passive_slint.exe",
        "GPUI" => "target/gpui/debug/examples/passive_gpui.exe",
        _ => return Err(io::Error::other("Укажите Slint или GPUI")),
    };
    let before = source.sample()?;
    println!("BEFORE {name} foreground/active/edit={before:?}");
    let mut child = Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let title: Vec<_> = format!("Wumo M1 · STL · {}\0", child.id())
        .encode_utf16()
        .collect();
    let start = Instant::now();
    let mut samples = 0;
    let mut shown = 0;
    let mut failures = 0;
    let mut popup_foreground = 0;
    let mut first = None;
    let mut span = Duration::ZERO;
    loop {
        pump();
        let state = source.sample().unwrap_or_default();
        samples += 1;
        if state != (true, true, true) {
            failures += 1;
            // SAFETY: читаем только факт совпадения с PID текущей пробы.
            // Идентификаторы и названия посторонних окон в журнал не попадают.
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
            }
            if pid == child.id() {
                popup_foreground += 1;
            }
        }
        if visible(child.id(), &title) {
            if shown == 0 {
                println!("DURING {name} foreground/active/edit={state:?} visible_topmost=true");
            }
            shown += 1;
            span = first.get_or_insert_with(Instant::now).elapsed();
        }
        if child.try_wait()?.is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "Тайм-аут окна"));
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let pid = child.id();
    let output = child.wait_with_output()?;
    let log = String::from_utf8_lossy(&output.stdout);
    pump();
    let after = source.sample()?;
    let lost = LOST_FOCUS.load(Relaxed);
    let inactive = INACTIVE.load(Relaxed);
    println!("popup_foreground={popup_foreground}");
    println!("AFTER {name} foreground/active/edit={after:?}");
    println!(
        "samples={samples} visible={shown} span_ms={} mismatches={failures} lost_edit={lost} deactivated={inactive} exit={}",
        span.as_millis(),
        output.status
    );
    let edge_test = std::env::var_os("WUMO_EDGE_PROBE").is_some();
    for line in log.lines().filter(|l| {
        ["FRAME ", "DRAW ", "EDGE ", "FOLD ", "FAIL "]
            .iter()
            .any(|prefix| l.starts_with(prefix))
    }) {
        println!("{line}");
    }
    if !output.status.success()
        || (!edge_test && !log.lines().any(|l| l.starts_with("FRAME 512x512 ")))
        || (edge_test
            && ["Right", "Left", "Top", "Bottom"].iter().any(|edge| {
                ["EDGE", "FOLD"].iter().any(|kind| {
                    !log.lines()
                        .any(|l| l.starts_with(&format!("{kind} {edge} ")))
                })
            }))
        || !log.lines().any(|l| l == format!("DRAW {name}"))
        || log.contains("FAIL")
        || span < Duration::from_millis(300)
        || shown < 3
        || visible(pid, &title)
        || before != (true, true, true)
        || after != before
        || failures != 0
        || lost != 0
        || inactive != 0
    {
        return Err(io::Error::other(
            "FAIL проверка источника и пассивного окна",
        ));
    }
    println!("PASS {name}");
    Ok(())
}

fn main() -> io::Result<()> {
    let repeat = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1".into())
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10).contains(n))
        .ok_or_else(|| io::Error::other("Укажите число повторов от 1 до 10"))?;
    let source = Source::new()?;
    source.arm()?;
    for i in 1..=repeat {
        for name in ["Slint", "GPUI"] {
            println!("RUN {i} {name}");
            run(&source, name)?;
        }
    }
    Ok(())
}
