#![windows_subsystem = "windows"]
#![deny(unsafe_code)]

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{Color, ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wumo_preview::{FORMATS, Frame, Preview, SIDE, Source, View};

mod qa;
mod shelf;
mod shelf_ui;
slint::slint! {
    #[edition = "1.19"]
    export { Lab, FormatItem, Paint } from "ui.slint";
}

const PALETTE: [(u32, &str); 9] = [
    (0x75F2BF, "Стандартный"),
    (0xB0F9C1, "Мята"),
    (0xF4A879, "Глина"),
    (0xEBE8E0, "Фарфор"),
    (0x86D6F4, "Лёд"),
    (0xC8A8F6, "Лаванда"),
    (0xF6C963, "Янтарь"),
    (0x464E5B, "Графит"),
    (0xF4877F, "Коралл"),
];

#[derive(PartialEq, Clone, Copy)]
struct Settings {
    view: View,
    formats: [bool; FORMATS.len()],
    thumbnails: bool,
    quick: bool,
    history: bool,
    hotkey: i32,
}
impl Settings {
    fn read(ui: &Lab, formats: [bool; FORMATS.len()]) -> Self {
        Self {
            view: View {
                yaw: ui.get_yaw(),
                pitch: ui.get_pitch(),
                light: ui.get_light(),
                margin: ui.get_margin(),
                zoom: ui.get_zoom(),
                color: PALETTE[ui.get_paint() as usize].0,
                original: ui.get_original(),
                prefer_embedded: true,
            },
            formats,
            thumbnails: ui.get_thumbnails(),
            quick: ui.get_quick(),
            history: ui.get_history(),
            hotkey: ui.get_hotkey(),
        }
    }
    // У виджетов отдельные черновики. В режиме сравнения применяем весь набор.
    fn with_active(self, draft: Self, ui: &Lab) -> Self {
        if !ui.get_widgets() {
            return draft;
        }
        match ui.get_page() {
            0..=2 => Self {
                history: self.history,
                ..draft
            },
            3 => Self {
                history: draft.history,
                ..self
            },
            _ => self,
        }
    }
    fn restore(self, ui: &Lab) {
        let v = self.view;
        ui.set_yaw(v.yaw);
        ui.set_pitch(v.pitch);
        ui.set_light(v.light);
        ui.set_margin(v.margin);
        ui.set_zoom(v.zoom);
        ui.set_paint(
            PALETTE
                .iter()
                .position(|p| p.0 == v.color)
                .unwrap_or_default() as i32,
        );
        ui.set_original(v.original);
        ui.set_thumbnails(self.thumbnails);
        ui.set_quick(self.quick);
        ui.set_history(self.history);
        ui.set_hotkey(self.hotkey);
        ui.invoke_filter();
        ui.invoke_update_view();
    }
}

#[derive(Clone, Copy, Default)]
struct Activity {
    unfocused: bool,
    minimized: bool,
    occluded: bool,
    other_page: bool,
}

impl Activity {
    fn paused(self) -> bool {
        self.unfocused || self.minimized || self.occluded || self.other_page
    }
}

struct State {
    activity: Cell<Activity>,
    preview: RefCell<Preview>,
    formats: Cell<[bool; FORMATS.len()]>,
    saved: Cell<Settings>,
}

impl State {
    fn activity(&self, ui: &Lab, update: impl FnOnce(&mut Activity)) {
        let mut next = self.activity.get();
        update(&mut next);
        next.other_page = !ui.get_model_visible();
        if self.activity.replace(next).paused() == next.paused() {
            return;
        }
        let mut preview = self.preview.borrow_mut();
        if next.paused() {
            preview.pause();
            if ui.get_busy() {
                // Старый ответ мог уже попасть в очередь UI. Новый id исключает
                // его показ. До resume запрос остаётся только в памяти.
                ui.set_latest_id(preview.redraw(self.settings(ui).view) as i32);
            }
        } else {
            preview.resume();
        }
    }
    fn settings(&self, ui: &Lab) -> Settings {
        Settings::read(ui, self.formats.get())
    }
    fn filter(&self, ui: &Lab) {
        let query = ui.get_query();
        let formats = self.formats.get();
        let rows: Vec<_> = FORMATS
            .iter()
            .enumerate()
            .filter(|(_, f)| f.matches(query.as_str()))
            .map(|(i, f)| FormatItem {
                index: i as i32,
                name: f.label.into(),
                ext: f.extension.into(),
                checked: formats[i],
            })
            .collect();
        ui.set_selected(formats.iter().filter(|v| **v).count() as i32);
        ui.set_formats(ModelRc::from(rows.as_slice()));
    }
    fn render_sample(&self, ui: &Lab) {
        ui.set_message("".into());
        ui.set_error("".into());
        ui.set_frame(Image::default());
        ui.set_busy(true);
        let id = self
            .preview
            .borrow_mut()
            .open(Source::Sample, self.settings(ui).view);
        ui.set_latest_id(id as i32);
    }
}

fn receive(ui: Lab, frame: Frame) {
    // Не заменяем новый стиль поздним ответом для предыдущего ракурса.
    if frame.id != ui.get_latest_id() as u32 {
        return;
    }
    ui.set_busy(false);
    match frame.rgba {
        Ok(rgba) => {
            ui.set_error("".into());
            let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, SIDE, SIDE);
            ui.set_frame(Image::from_rgba8(buf));
        }
        Err(msg) => {
            ui.set_frame(Image::default());
            ui.set_error(msg.into());
        }
    }
}

fn hwnd(ui: &Lab) -> Option<isize> {
    let handle = ui.window().window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

fn install_window_events(ui: &Lab, state: Rc<State>) {
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::event::{ElementState, MouseButton, WindowEvent},
    };
    let weak = ui.as_weak();
    let mut cursor = None;
    ui.window().on_winit_window_event(move |window, event| {
        if matches!(
            event,
            WindowEvent::Focused(_) | WindowEvent::Resized(_) | WindowEvent::Occluded(_)
        ) && let Some(ui) = weak.upgrade()
        {
            let minimized = window
                .with_winit_window(|native| native.is_minimized())
                .flatten();
            state.activity(&ui, |a| {
                if let Some(value) = minimized {
                    a.minimized = value;
                }
                match event {
                    WindowEvent::Focused(value) => a.unfocused = !value,
                    WindowEvent::Occluded(value) => a.occluded = *value,
                    _ => {}
                }
            });
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => cursor = Some(*position),
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => cursor = None,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                if let (Some(point), Some(ui)) = (cursor, weak.upgrade()) {
                    let pos = point.to_logical::<f32>(f64::from(window.scale_factor()));
                    // При системном переносе Windows забирает отпускание кнопки.
                    // Не отдаём начальное нажатие элементам Slint, иначе останется захват мыши.
                    if ui.invoke_can_drag(pos.x, pos.y)
                        && window.with_winit_window(|native| native.drag_window().is_ok())
                            == Some(true)
                    {
                        cursor = None;
                        return EventResult::PreventDefault;
                    }
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn setup(ui: &Lab, worker: PathBuf) -> Rc<State> {
    ui.set_contrast(wumo_preview::high_contrast());
    ui.set_still(wumo_preview::reduced_motion());
    let paints: Vec<_> = PALETTE
        .iter()
        .map(|&(rgb, name)| Paint {
            tint: Color::from_argb_encoded(rgb | 0xff000000),
            hex: format!("#{rgb:06X}").into(),
            name: name.into(),
        })
        .collect();
    ui.set_paints(ModelRc::from(paints.as_slice()));
    // У панели свой компактный размер. Редактор и разделы помнят размер
    // рабочего окна. Маленькое окно не увеличиваем, развёрнутое не меняем.
    let weak = ui.as_weak();
    let previous = Cell::new(None);
    ui.on_compact_window(move |compact| {
        let Some(ui) = weak.upgrade() else { return };
        let window = ui.window();
        if window.is_maximized() || window.is_fullscreen() {
            previous.set(None);
            return;
        }
        let size = window.size().to_logical(window.scale_factor());
        if compact {
            previous.set(Some(size));
            window.set_size(slint::LogicalSize::new(
                size.width.min(752.),
                size.height.min(492.),
            ));
        } else if let Some(size) = previous.take() {
            window.set_size(size);
        }
    });
    let weak = ui.as_weak();
    let formats = [true; FORMATS.len()];
    let state = Rc::new(State {
        activity: Cell::default(),
        preview: RefCell::new(Preview::new(worker, move |frame| {
            let _ = weak.upgrade_in_event_loop(move |ui| receive(ui, frame));
        })),
        formats: Cell::new(formats),
        saved: Cell::new(Settings::read(ui, formats)),
    });
    state.filter(ui);
    // В обратных вызовах окно заимствовано слабо. Закрытие освобождает Preview и Job.
    macro_rules! bind {
        ($name:ident, |$app:ident,$st:ident $(,$arg:ident)*| $body:block) => {{
            let weak = ui.as_weak();
            let $st = Rc::clone(&state);
            ui.$name(move |$($arg),*| {
                if let Some(ref $app) = weak.upgrade() $body
            });
        }};
    }
    bind!(on_filter, |app, s| {
        s.filter(app);
    });
    bind!(on_sync, |app, s| {
        app.set_message("".into());
        let draft = s.settings(app);
        let saved = s.saved.get();
        app.set_model_dirty(
            Settings {
                history: saved.history,
                ..draft
            } != saved,
        );
        app.set_history_dirty(draft.history != saved.history);
    });
    bind!(on_select_format, |app, s, i| {
        let mut flags = s.formats.get();
        if i == -1 {
            let all = !flags.contains(&true);
            flags.fill(all);
        } else if let Some(flag) = flags.get_mut(i as usize) {
            *flag = !*flag;
        }
        s.formats.set(flags);
        s.filter(app);
        app.invoke_sync();
    });
    bind!(on_apply, |app, s| {
        s.saved.set(s.saved.get().with_active(s.settings(app), app));
        app.invoke_sync();
        app.set_message("Применено в этом окне до закрытия".into());
    });
    bind!(on_undo, |app, s| {
        let saved = s.settings(app).with_active(s.saved.get(), app);
        if app.get_widgets() && app.get_page() >= 3 {
            app.set_history(saved.history);
            app.invoke_sync();
            return;
        }
        s.formats.set(saved.formats);
        saved.restore(app);
    });
    bind!(on_visibility_changed, |app, s| {
        s.activity(app, |_| {});
    });
    bind!(on_update_view, |app, s| {
        app.invoke_sync();
        if app.get_error().is_empty() {
            // Очередь Preview хранит только последний ракурс, в том числе на паузе.
            app.set_busy(true);
            app.set_latest_id(s.preview.borrow_mut().redraw(s.settings(app).view) as i32);
        }
    });
    bind!(on_retry, |app, s| {
        s.render_sample(app);
    });
    let weak = ui.as_weak();
    ui.on_wm(move |action| {
        if let Some(ui) = weak.upgrade() {
            match action {
                -1 => {
                    let _ = slint::quit_event_loop();
                }
                -2 => ui.window().set_minimized(true),
                -3 => ui.window().set_maximized(!ui.window().is_maximized()),
                _ => {}
            }
        }
    });
    state
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let passive = shelf::backend()?;
    let ui = Lab::new()?;
    let mut args = std::env::args_os().skip(1);
    let mut first = args.next();
    if first.as_deref() == Some(std::ffi::OsStr::new("--compare")) {
        ui.set_widgets(false);
        first = args.next();
    }
    let worker = std::env::current_exe()?.with_file_name("wumo-render.exe");
    let state = setup(&ui, worker);
    let testing = first.as_deref() == Some(std::ffi::OsStr::new("--qa"));
    let shelf_test = first.as_deref() == Some(std::ffi::OsStr::new("--qa-edge"));
    // Wumo.exe с любыми файловыми аргументами открывает обычные настройки.
    state.render_sample(&ui);
    ui.show()?;
    let shelf = shelf::connect(&ui, passive, shelf_test);
    install_window_events(&ui, state.clone());
    let _timer = if shelf_test {
        let out = PathBuf::from(args.next().ok_or("Укажите пустой каталог снимков")?);
        Some(qa::edge(&ui, shelf.clone(), out)?)
    } else if testing {
        let out = PathBuf::from(args.next().ok_or("Укажите пустой каталог снимков")?);
        Some(qa::start(&ui, state, out)?)
    } else {
        None
    };
    slint::run_event_loop()?;
    Ok(())
}

#[test]
fn rendering_requires_all_reasons_to_pause_to_clear() {
    for flags in 0..16 {
        let activity = Activity {
            unfocused: flags & 1 != 0,
            minimized: flags & 2 != 0,
            occluded: flags & 4 != 0,
            other_page: flags & 8 != 0,
        };
        assert_eq!(activity.paused(), flags != 0);
    }
}
