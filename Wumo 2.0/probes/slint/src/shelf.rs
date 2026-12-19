use crate::{Lab, shelf_ui::EdgeShelf};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{
    ComponentHandle, Timer, TimerMode,
    winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{event::WindowEvent, platform::windows::WindowAttributesExtWindows},
    },
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use wumo_preview::shelf::{Dock, EDGES, pointer};

// У обычного редактора остаётся штатная активация winit.
pub fn backend() -> Result<Rc<Cell<bool>>, slint::PlatformError> {
    let flag = Rc::new(Cell::new(false));
    let passive = flag.clone();
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(move |attrs| {
            if passive.get() {
                attrs
                    .with_active(false)
                    .with_skip_taskbar(true)
                    .with_resizable(false)
            } else {
                attrs
            }
        })
        .select()?;
    Ok(flag)
}

pub struct Host {
    owner: slint::Weak<Lab>,
    flag: Rc<Cell<bool>>,
    pub(super) panel: RefCell<Option<EdgeShelf>>,
    pub(super) dock: RefCell<Option<Dock>>,
    grace: Cell<Option<Instant>>,
    testing: bool,
    timer: Timer,
}

impl Host {
    fn hide(&self) {
        self.flag.set(false);
        self.timer.stop();
        self.dock.borrow_mut().take();
        if let Some(panel) = self.panel.take() {
            let _ = panel.hide();
        }
        if let Some(app) = self.owner.upgrade() {
            app.set_shelf_visible(false);
        }
    }

    fn show(self: &Rc<Self>, ui: &Lab) -> Result<(), Box<dyn std::error::Error>> {
        let edge = EDGES[ui.get_shelf_edge() as usize];
        if self.panel.borrow().is_none() {
            self.flag.set(true);
            self.panel.replace(Some(self.create_panel()?));
            // Winit создаёт HWND второго окна на следующем проходе цикла событий.
            // Не ждём на UI-потоке. Таймер завершается также при скрытии панели.
            ui.set_shelf_visible(true);
            let weak = Rc::downgrade(self);
            let start = Instant::now();
            self.timer
                .start(TimerMode::Repeated, Duration::from_millis(16), move || {
                    if let Some(host) = weak.upgrade()
                        && let Some(app) = host.owner.upgrade()
                    {
                        let ready =
                            host.panel.borrow().as_ref().is_some_and(|p| {
                                p.window().window_handle().window_handle().is_ok()
                            });
                        if !ready && start.elapsed() < Duration::from_secs(2) {
                            return;
                        }
                        host.timer.stop();
                        host.flag.set(false);
                        if let Err(e) = host.show(&app) {
                            host.fail(&app, e);
                        }
                    }
                });
            return Ok(());
        }
        let panel = self.panel.borrow();
        let panel = panel.as_ref().unwrap();
        panel.set_vertical(edge.vertical());
        panel.set_still(ui.get_still());
        panel.set_contrast(ui.get_contrast());
        let RawWindowHandle::Win32(handle) =
            panel.window().window_handle().window_handle()?.as_raw()
        else {
            return Err("Нет HWND".into());
        };
        let mut dock = Dock::new(
            handle.hwnd.get(),
            crate::hwnd(ui).ok_or("Нет редактора")?,
            edge,
        )?;
        dock.use_scale(ui.window().scale_factor());
        dock.hover.expand();
        dock.hover.hold(panel.get_pinned());
        panel.set_expanded(true);
        dock.place()?;
        self.dock.replace(Some(dock));
        // Даём дойти от кнопки в редакторе. Первый вход сразу снимает отсрочку.
        self.grace
            .set(Some(Instant::now() + Duration::from_secs(2)));
        ui.set_shelf_visible(true);
        self.watch();
        Ok(())
    }

    fn fail(&self, app: &Lab, error: Box<dyn std::error::Error>) {
        self.hide();
        if self.testing {
            eprintln!("Не удалось показать панель: {error}");
        }
        app.set_message("Не удалось показать панель".into());
    }

    fn create_panel(self: &Rc<Self>) -> Result<EdgeShelf, slint::PlatformError> {
        let panel = EdgeShelf::new()?;
        panel.set_caption(format!("Wumo · Панель · {}", std::process::id()).into());
        let weak = Rc::downgrade(self);
        panel.on_expand(move || {
            if let Some(host) = weak.upgrade() {
                host.advance(true);
                host.watch();
            }
        });
        let weak = Rc::downgrade(self);
        panel.on_pin(move || {
            if let Some(host) = weak.upgrade()
                && let Some(panel) = host.panel.borrow().as_ref()
                && let Some(dock) = host.dock.borrow_mut().as_mut()
            {
                panel.set_pinned(!panel.get_pinned());
                dock.hover.hold(panel.get_pinned());
            }
        });
        let weak = Rc::downgrade(self);
        panel.window().on_winit_window_event(move |_, event| {
            if matches!(
                event,
                WindowEvent::CursorEntered { .. } | WindowEvent::CursorMoved { .. }
            ) && let Some(host) = weak.upgrade()
                && !host.timer.running()
            {
                host.watch();
            }
            EventResult::Propagate
        });
        panel.show()?;
        Ok(panel)
    }
    fn watch(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, Duration::from_millis(20), move || {
                if let Some(host) = weak.upgrade() {
                    host.advance(false);
                }
            });
    }
    fn advance(&self, click: bool) {
        let Some(app) = self.owner.upgrade() else {
            self.hide();
            return;
        };
        let mut dock = self.dock.borrow_mut();
        let Some(dock) = dock.as_mut() else {
            self.timer.stop();
            return;
        };
        let previous = dock.hover.open();
        if click {
            dock.hover.expand();
        } else {
            let now = Instant::now();
            let pos = if self.testing { None } else { pointer().ok() };
            if self.grace.get().is_some_and(|until| now < until)
                && !pos.is_some_and(|p| dock.bounds().contains(p))
            {
                return;
            }
            self.grace.set(None);
            dock.observe(now, pos);
        }
        let open = dock.hover.open();
        if let Some(panel) = self.panel.borrow().as_ref() {
            panel.set_still(app.get_still());
            panel.set_contrast(app.get_contrast());
            if open != previous {
                panel.set_expanded(open);
                if dock.place().is_err() {
                    app.set_message("Не удалось переместить панель".into());
                }
            }
        }
        if !open && !dock.hover.pending() {
            self.timer.stop();
        }
    }
}

pub fn connect(ui: &Lab, flag: Rc<Cell<bool>>, testing: bool) -> Rc<Host> {
    let host = Rc::new(Host {
        owner: ui.as_weak(),
        flag,
        grace: Cell::new(None),
        testing,
        panel: RefCell::default(),
        dock: RefCell::default(),
        timer: Timer::default(),
    });
    let weak = Rc::downgrade(&host);
    ui.on_show_shelf(move |show| {
        if let Some(host) = weak.upgrade()
            && let Some(app) = host.owner.upgrade()
        {
            if !show {
                host.hide();
            } else if let Err(e) = host.show(&app) {
                host.fail(&app, e);
            }
        }
    });
    let weak = Rc::downgrade(&host);
    ui.window().on_close_requested(move || {
        if let Some(host) = weak.upgrade() {
            host.hide();
        }
        slint::CloseRequestResponse::HideWindow
    });
    host
}
impl Drop for Host {
    fn drop(&mut self) {
        self.hide();
    }
}
