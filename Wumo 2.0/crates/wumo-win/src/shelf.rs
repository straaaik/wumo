//! Пассивное окно панели. Системный буфер обмена и ввод здесь не меняются.
use std::io;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, POINT, RECT, SetLastError},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

pub const HOVER: Duration = Duration::from_millis(400);
pub const LEAVE: Duration = Duration::from_millis(250);
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Edge {
    Right,
    Left,
    Top,
    Bottom,
}
pub const EDGES: [Edge; 4] = [Edge::Right, Edge::Left, Edge::Top, Edge::Bottom];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Bounds {
    pub fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}
impl From<RECT> for Bounds {
    fn from(r: RECT) -> Self {
        Self {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
    pub fn bounds(self, area: Bounds, dpi: u32, open: bool) -> Bounds {
        let (w, h) = match (self.vertical(), open) {
            (true, true) => (292, 338),
            (true, false) => (26, 116),
            (false, true) => (662, 168),
            (false, false) => (116, 26),
        };
        let px = |v: i32| (v * dpi as i32 + 48) / 96;
        let (w, h) = (px(w).min(area.w), px(h).min(area.h));
        let x = area.x
            + match self {
                Self::Left => 0,
                Self::Right => area.w - w,
                _ => (area.w - w) / 2,
            };
        let y = area.y
            + match self {
                Self::Top => 0,
                Self::Bottom => area.h - h,
                _ => (area.h - h) / 2,
            };
        Bounds { x, y, w, h }
    }
}

#[derive(Default)]
pub struct Hover {
    anchor: Option<((i32, i32), Instant)>,
    left: Option<Instant>,
    open: bool,
    held: bool,
}
impl Hover {
    pub fn open(&self) -> bool {
        self.open
    }
    pub fn pending(&self) -> bool {
        self.anchor.is_some() || self.left.is_some()
    }
    pub fn expand(&mut self) {
        self.open = true;
        self.anchor = None;
        self.left = None;
    }
    pub fn hold(&mut self, value: bool) {
        self.held = value;
        self.left = None;
    }
    pub fn update(&mut self, now: Instant, point: Option<(i32, i32)>, dpi: u32) {
        if self.open {
            if point.is_some() || self.held {
                self.left = None;
            } else if now.saturating_duration_since(*self.left.get_or_insert(now)) >= LEAVE {
                *self = Self::default();
            }
        } else if let Some(p) = point {
            if let Some((a, start)) = self.anchor {
                let dist = f64::from(p.0 - a.0).hypot(f64::from(p.1 - a.1));
                if dist <= 4.0 * f64::from(dpi) / 96.0 {
                    if now.saturating_duration_since(start) >= HOVER {
                        self.expand();
                    }
                    return;
                }
            }
            self.anchor = Some((p, now));
        } else {
            self.anchor = None;
        }
    }
}

fn own(handle: isize) -> io::Result<HWND> {
    let hwnd = handle as HWND;
    // SAFETY: сверяем идентификаторы до изменений. HWND заимствован у окна этого потока.
    unsafe {
        let mut pid = 0;
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut pid) != GetCurrentThreadId()
            || pid != GetCurrentProcessId()
        {
            return Err(io::Error::other("Нет собственного окна панели"));
        }
    }
    Ok(hwnd)
}
pub fn by_title(title: &str) -> io::Result<isize> {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    // SAFETY: имя заканчивается нулём и живо до возврата функции.
    let handle = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) } as isize;
    own(handle)?;
    Ok(handle)
}
pub fn pointer() -> io::Result<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: выходной параметр указывает на локальный POINT.
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((p.x, p.y))
}

pub struct Dock {
    handle: isize,
    pub edge: Edge,
    area: Bounds,
    dpi: u32,
    pub hover: Hover,
}
impl Dock {
    /// Используем реальный масштаб логических координат редактора, в том числе
    /// когда он задан в тестовой среде независимо от DPI рабочего стола.
    pub fn use_scale(&mut self, scale: f32) {
        if (0.5..=8.0).contains(&scale) {
            self.dpi = (scale * 96.).round() as u32;
        }
    }

    pub fn new(handle: isize, monitor_window: isize, edge: Edge) -> io::Result<Self> {
        let hwnd = own(handle)?;
        let owner = own(monitor_window)?;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: оба окна живут в вызывающем потоке. Меняем только расширенный стиль
        // собственного окна. Дескриптор монитора заимствован, буфер задан целиком.
        let dpi = unsafe {
            let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            // У GPUI PopUp по умолчанию остаётся системный заголовок.
            // Он задаёт нижнюю границу высоты и отнимает часть полоски.
            let frame = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let popup = (frame & !(WS_CAPTION | WS_THICKFRAME)) | WS_POPUP;
            if frame != popup {
                SetLastError(0);
                if SetWindowLongPtrW(hwnd, GWL_STYLE, popup as isize) == 0 && GetLastError() != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetLastError(0);
            if SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                (style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize)
                    & !(WS_EX_APPWINDOW as isize),
            ) == 0
                && GetLastError() != 0
            {
                return Err(io::Error::last_os_error());
            }
            GetDpiForWindow(owner)
        };
        let area = Bounds::from(info.rcWork);
        if dpi == 0 || area.w <= 0 || area.h <= 0 {
            return Err(io::Error::other("Недоступна рабочая область"));
        }
        Ok(Self {
            handle,
            edge,
            area,
            dpi,
            hover: Hover::default(),
        })
    }
    pub fn bounds(&self) -> Bounds {
        self.edge.bounds(self.area, self.dpi, self.hover.open())
    }
    pub fn observe(&mut self, now: Instant, point: Option<(i32, i32)>) {
        self.hover
            .update(now, point.filter(|p| self.bounds().contains(*p)), self.dpi);
    }
    pub fn place(&self) -> io::Result<()> {
        let b = self.bounds();
        let hwnd = own(self.handle)?;
        // SAFETY: HWND проверен, передаём только значения координат в физических пикселях.
        if unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                b.x,
                b.y,
                b.w,
                b.h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub fn check(&self) -> io::Result<Bounds> {
        let hwnd = own(self.handle)?;
        let mut r = RECT::default();
        // SAFETY: окно своего потока, r целиком выделен на стеке.
        unsafe {
            if GetWindowRect(hwnd, &mut r) == 0 {
                return Err(io::Error::last_os_error());
            }
            let flags = WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            if IsWindowVisible(hwnd) == 0
                || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & flags != flags
            {
                return Err(io::Error::other("Панель не видна или допускает активацию"));
            }
        }
        let actual = Bounds::from(r);
        if actual != self.bounds() {
            return Err(io::Error::other(format!(
                "Ожидалось {:?}, получено {actual:?}",
                self.bounds()
            )));
        }
        Ok(actual)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn movement_uses_the_initial_anchor_and_euclidean_distance() {
        let t = Instant::now();
        let mut hover = Hover::default();
        for (ms, p) in [
            (0, (0, 0)),
            (100, (2, 0)),
            (250, (4, 0)),
            (350, (4, 1)),
            (400, (4, 1)),
            (749, (4, 1)),
        ] {
            hover.update(t + Duration::from_millis(ms), Some(p), 96);
            assert!(!hover.open());
        }
        hover.update(t + Duration::from_millis(750), Some((4, 1)), 96);
        assert!(hover.open());
    }

    #[test]
    fn strip_hit_area_and_return_before_auto_hide() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        for edge in EDGES {
            for scale in [1., 1.25, 1.5, 1.75, 2.] {
                // Только геометрия и время. Вызовов Win32 и реального указателя нет.
                let mut dock = Dock {
                    handle: 0,
                    edge,
                    area: Bounds {
                        x: -1920,
                        y: 48,
                        w: 1920,
                        h: 1032,
                    },
                    dpi: 96,
                    hover: Hover::default(),
                };
                dock.use_scale(scale);
                let strip = dock.bounds();
                let beyond = if edge.vertical() {
                    (strip.x, strip.y + strip.h)
                } else {
                    (strip.x + strip.w, strip.y)
                };
                dock.observe(t, Some(strip.center()));
                dock.observe(at(399), Some(beyond));
                dock.observe(at(900), Some(beyond));
                assert!(!dock.hover.pending() && !dock.hover.open());
                dock.observe(at(1000), Some(strip.center()));
                dock.observe(at(1400), Some(strip.center()));
                assert!(dock.hover.open() && dock.bounds().contains(beyond));
                dock.observe(at(1500), None);
                dock.observe(at(1749), Some(beyond));
                assert!(dock.hover.open() && !dock.hover.pending());
                dock.observe(at(2000), None);
                dock.observe(at(2249), None);
                assert!(dock.hover.open());
                dock.observe(at(2250), None);
                assert_eq!(dock.bounds(), strip);
                assert!(!dock.hover.open() && !dock.hover.pending());
                dock.hover.expand();
                assert!(dock.hover.open());
            }
        }
    }

    #[test]
    fn edges_stay_in_work_area() {
        for area in [
            Bounds {
                x: -1920,
                y: -200,
                w: 1920,
                h: 1040,
            },
            Bounds {
                x: 48,
                y: 0,
                w: 777,
                h: 452,
            },
        ] {
            for dpi in [96, 120, 144, 168, 192] {
                for edge in EDGES {
                    let tab = edge.bounds(area, dpi, false);
                    let panel = edge.bounds(area, dpi, true);
                    for b in [tab, panel] {
                        assert!(
                            area.contains((b.x, b.y))
                                && area.contains((b.x + b.w - 1, b.y + b.h - 1))
                        );
                        assert!(panel.contains(b.center()));
                        match edge {
                            Edge::Left => assert_eq!(b.x, area.x),
                            Edge::Right => assert_eq!(b.x + b.w, area.x + area.w),
                            Edge::Top => assert_eq!(b.y, area.y),
                            Edge::Bottom => assert_eq!(b.y + b.h, area.y + area.h),
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn hover_resets_and_leave_respects_hold() {
        let t = Instant::now();
        for dpi in [96, 144, 192] {
            let mut s = Hover::default();
            let at = |ms| t + Duration::from_millis(ms);
            s.update(t, Some((0, 0)), dpi);
            s.update(at(399), Some((0, 0)), dpi);
            assert!(!s.open());
            s.update(at(399), None, dpi);
            assert!(!s.pending());
            s.update(at(400), Some((0, 0)), dpi);
            s.update(at(700), Some((12, 0)), dpi);
            s.update(at(1099), Some((12, 0)), dpi);
            assert!(!s.open());
            s.update(at(1100), Some((12 + (dpi / 24) as i32, 0)), dpi);
            assert!(s.open());
            s.hold(true);
            s.update(at(1500), None, dpi);
            s.update(at(2000), None, dpi);
            assert!(s.open());
            s.hold(false);
            s.update(at(2100), None, dpi);
            s.update(at(2349), None, dpi);
            assert!(s.open());
            s.update(at(2350), None, dpi);
            assert!(!s.open());
        }
    }
}
