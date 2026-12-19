//! Сценарий только по --qa. Снимки берутся из собственного окна, без захвата рабочего стола.
use super::*;
#[cfg(test)]
mod headless;
use slint::{LogicalSize, Model, Timer, TimerMode};
use std::time::{Duration, Instant};

// События проходят через поиск элемента под указателем в самом окне.
// Не вызываем команды кнопок, не меняем системную позицию мыши.
fn click(ui: &impl ComponentHandle, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent::*};
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        PointerMoved { position },
        PointerPressed { position, button },
        PointerReleased { position, button },
        PointerExited,
    ] {
        ui.window().dispatch_event(event);
    }
}

fn snapshot(ui: &impl ComponentHandle, dir: &std::path::Path, tag: &str) -> Result<(), String> {
    let image = ui.window().take_snapshot().map_err(|e| e.to_string())?;
    wumo_preview::save(
        &dir.join(format!("{tag}.png")),
        image.width(),
        image.height(),
        image.as_bytes(),
    )
}

// Тест Wumo.exe с отдельным окном. Физическую мышь не двигаем.
pub(super) fn edge(ui: &Lab, host: Rc<shelf::Host>, out: PathBuf) -> std::io::Result<Timer> {
    std::fs::create_dir(&out)?;
    let weak = ui.as_weak();
    let timer = Timer::default();
    let mut step = 0;
    timer.start(TimerMode::Repeated, Duration::from_millis(440), move || {
        let ui = weak.unwrap();
        let check = |ok| {
            if ok {
                Ok(())
            } else {
                Err(format!(
                    "Ошибка панели на шаге {step}, {}",
                    ui.get_message()
                ))
            }
        };
        let run = || -> Result<bool, String> {
            let panel = || {
                host.panel
                    .borrow()
                    .as_ref()
                    .map(ComponentHandle::clone_strong)
                    .ok_or("Нет панели")
            };
            let rect = || {
                host.dock
                    .borrow()
                    .as_ref()
                    .ok_or("Нет окна".to_owned())?
                    .check()
                    .map_err(|e| e.to_string())
            };
            match step {
                0 => click(&ui, 84., 176.),
                1 => {
                    check(ui.get_page() == 3)?;
                    snapshot(&ui, &out, "settings")?;
                    click(&ui, 1124., 190.);
                    check(ui.get_shelf_visible())?;
                }
                2 => {
                    let p = panel()?;
                    rect()?;
                    snapshot(&p, &out, "open")?;
                    snapshot(&ui, &out, "showing")?;
                    click(&p, 224., 26.);
                    check(p.get_pinned())?;
                }
                3..=6 => check(panel()?.get_expanded() && panel()?.get_pinned())?,
                7 => {
                    let p = panel()?;
                    check(p.get_expanded())?;
                    snapshot(&p, &out, "pinned")?;
                    click(&p, 224., 26.);
                    check(!p.get_pinned())?;
                }
                8 => {
                    let p = panel()?;
                    check(!p.get_expanded())?;
                    rect()?;
                    snapshot(&p, &out, "strip")?;
                    click(&p, 13., 58.);
                    check(p.get_expanded())?;
                    ui.set_still(true);
                    ui.set_contrast(true);
                    click(&ui, 451., 228.);
                    check(ui.get_shelf_edge() == 2)?;
                }
                9 => {
                    let p = panel()?;
                    check(!p.get_vertical() && p.get_contrast() && p.get_still())?;
                    rect()?;
                    snapshot(&p, &out, "top-contrast")?;
                    click(&ui, 1124., 190.);
                    check(!ui.get_shelf_visible() && host.panel.borrow().is_none())?;
                    check(!ui.get_history() && !ui.get_dirty())?;
                    return Ok(true);
                }
                _ => return Err("Неверный шаг".into()),
            }
            Ok(false)
        };
        match run() {
            Ok(false) => {
                step += 1;
                return;
            }
            Ok(true) => {
                let _ = std::fs::write(out.join("result.txt"), "PASS");
            }
            Err(e) => {
                let _ = std::fs::write(out.join("result.txt"), e);
            }
        }
        ui.invoke_wm(-1);
    });
    Ok(timer)
}

// В основном окне сначала проходим два виджета. Затем проверяем старые
// варианты сравнения на том же кадре. Между шагами ждём ответ рендера.
// Проверяем прозрачность и одинаковый стиль в памяти, без выгрузки миниатюры.
fn check_thumbnail(ui: &Lab, reference: &RefCell<Vec<u8>>) -> Result<(), String> {
    let image = ui.get_frame().to_rgba8().ok_or("Нет образца миниатюры")?;
    let pixels = image.as_bytes();
    if image.width() != SIDE
        || image.height() != SIDE
        || !pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0)
        || !pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255)
    {
        return Err("Неверная миниатюра".into());
    }
    let mut expected = reference.borrow_mut();
    if expected.is_empty() {
        expected.extend_from_slice(pixels);
    } else if expected.as_slice() != pixels {
        return Err("Стиль образца различается между макетами".into());
    }
    Ok(())
}

fn fail_thumbnail(ui: &Lab) {
    // Ошибка обрабатывается тем же путём, что и отказ процесса рендера.
    receive(
        ui.clone_strong(),
        Frame {
            id: ui.get_latest_id() as u32,
            bytes: 0,
            embedded: false,
            rgba: Err("Не удалось подготовить образец"),
        },
    );
}

fn widgets(
    ui: &Lab,
    state: &State,
    out: &std::path::Path,
    step: i32,
    reference: &RefCell<Vec<u8>>,
) -> Result<(), String> {
    let check = |ok: bool| {
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Ошибка виджетов на шаге {step}, страница {}",
                ui.get_page()
            ))
        }
    };
    let shot = |name: &str| snapshot(ui, out, &format!("widgets-{name}"));
    let scroll_settings = |delta_y| {
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                position: slint::LogicalPosition::new(168., 110.),
                delta_x: 0.,
                delta_y,
            });
    };
    match step {
        0 => {
            check(ui.get_page() == 0 && !ui.get_dirty() && ui.invoke_can_drag(952., 24.))?;
            shot("start")?;
            click(ui, 302., 172.);
            check(ui.get_paint() == 2 && ui.get_model_dirty())?;
            ui.invoke_camera(77, 35, 110);
        }
        1 => {
            shot("style")?;
            click(ui, 362., 605.);
            check(ui.get_page() == 0 && ui.get_formats_expanded())?;
        }
        2 => {
            shot("formats")?;
            check(ui.get_editor_offset() < -100.)?;
            ui.invoke_select_format(-1);
            for i in [0, 1, 2] {
                ui.invoke_select_format(i);
            }
            ui.set_query("st".into());
        }
        3 => {
            check(ui.get_selected() == 3 && ui.get_formats().row_count() == 4)?;
            shot("search")?;
            click(ui, 84., 176.);
            check(ui.get_page() == 3 && !ui.get_dirty() && ui.invoke_can_drag(952., 24.))?;
        }
        4 => {
            shot("clipboard")?;
            click(ui, 1170., 139.);
            check(ui.get_history() && ui.get_history_dirty() && ui.get_model_dirty())?;
        }
        5 => {
            shot("empty")?;
            let frame_id = ui.get_latest_id();
            click(ui, 1146., 674.);
            check(!ui.get_dirty() && state.saved.get().history && ui.get_model_dirty())?;
            click(ui, 85., 118.);
            check(
                ui.get_page() == 0
                    && ui.get_formats_expanded()
                    && ui.get_query() == "st"
                    && ui.get_selected() == 3
                    && ui.get_latest_id() == frame_id
                    && ui.get_dirty()
                    && ui.get_paint() == 2,
            )?;
            shot("return")?;
            check(ui.get_editor_offset() < -100.)?;
            click(ui, 362., 605. + ui.get_editor_offset());
            check(!ui.get_formats_expanded() && !ui.get_quick())?;
            ui.set_query("".into());
        }
        6 => {
            shot("off")?;
            check(ui.get_editor_offset().abs() < 1.)?;
            click(ui, 516., 489.);
            check(ui.get_quick())?;
            click(ui, 516., 489.);
            check(!ui.get_quick())?;
            click(ui, 376., 526.);
            check(ui.get_hotkey() == 1 && ui.get_quick())?;
        }
        7 => {
            shot("key")?;
            click(ui, 84., 176.);
            ui.invoke_toggle(2);
            let id = ui.get_latest_id();
            ui.invoke_undo();
            check(ui.get_history() && !ui.get_history_dirty() && ui.get_latest_id() == id)?;
            click(ui, 85., 118.);
            check(ui.get_quick() && ui.get_selected() == 3)?;
            check(
                ui.get_page() == 0
                    && (ui.get_yaw(), ui.get_pitch(), ui.get_zoom()) == (77, 35, 110),
            )?;
            check_thumbnail(ui, reference)?;
        }
        8 => {
            click(ui, 82., 665.);
            check(ui.get_page() == 4 && !ui.get_dirty())?;
            shot("general")?;
            ui.window().set_size(LogicalSize::new(606., 416.));
        }
        9 => {
            click(ui, 38., 84.);
            check(ui.get_page() == 0 && ui.get_dirty())?;
            shot("narrow")?;
            scroll_settings(-1200.);
        }
        10 => {
            shot("narrow-controls")?;
            click(ui, 174., 344.);
            check(ui.get_page() == 0 && ui.get_formats_expanded())?;
        }
        11 => {
            shot("narrow-formats")?;
            check(ui.get_editor_offset() < -400.)?;
            click(ui, 38., 144.);
            check(ui.get_page() == 3)?;
        }
        12 => {
            shot("narrow-clipboard")?;
            ui.invoke_toggle(2);
            click(ui, 38., 86.);
            check(ui.get_page() == 0 && ui.get_history_dirty() && ui.get_formats_expanded())?;
            click(ui, 181., 83.);
            check(!ui.get_formats_expanded())?;
            ui.invoke_undo();
            check(
                !ui.get_dirty()
                    && ui.get_history_dirty()
                    && !ui.get_history()
                    && ui.get_selected() == 17
                    && !ui.get_quick()
                    && ui.get_paint() == 0,
            )?;
        }
        13 => {
            click(ui, 38., 144.);
            ui.invoke_apply();
            check(!ui.get_history_dirty() && !state.saved.get().history)?;
            click(ui, 38., 84.);
            check(ui.get_page() == 0)?;
            ui.set_contrast(true);
            ui.set_still(true);
            ui.window().set_size(LogicalSize::new(1224., 702.));
        }
        14 => {
            shot("contrast")?;
            ui.set_contrast(wumo_preview::high_contrast());
            ui.set_still(wumo_preview::reduced_motion());
            fail_thumbnail(ui);
        }
        15 => {
            check(!ui.get_error().is_empty())?;
            shot("error")?;
            ui.invoke_retry();
            ui.set_widgets(false);
            ui.window().set_size(LogicalSize::new(1040., 702.));
        }
        _ => return Err("Неизвестный шаг виджетов".into()),
    }
    Ok(())
}

pub(super) fn start(ui: &Lab, state: Rc<State>, out: PathBuf) -> std::io::Result<Timer> {
    std::fs::create_dir(&out)?;
    let reference = RefCell::new(Vec::new());
    let timer = Timer::default();
    let weak = ui.as_weak();
    let start = Instant::now();
    let widget_step = Cell::new(0);
    let counter = Cell::new(-4i32);
    let sample = RefCell::new(Vec::new());
    timer.start(TimerMode::Repeated, Duration::from_millis(380), move || {
        let Some(ui) = weak.upgrade() else { return };
        let n = counter.get();
        let mode = (n / 13).clamp(0, 2);
        let step = n - mode * 13;
        let name = ["A", "B", "C"][mode as usize];
        let b = mode == 1;
        let shot = |id: &str| snapshot(&ui, &out, &format!("{name}-{id}"));
        let check = |ok: bool| {
            if ok {
                Ok(())
            } else {
                Err(format!("Ошибка на шаге {name}/{step}"))
            }
        };
        let run = || -> Result<bool, String> {
            check(start.elapsed() < Duration::from_secs(85))?;
            if ui.get_busy() {
                return Ok(false);
            }
            check(hwnd(&ui).is_some())?;
            if ui.get_widgets() {
                let current = widget_step.get();
                widgets(&ui, &state, &out, current, &reference)?;
                widget_step.set(current + 1);
                return Ok(false);
            }
            if step != 10 {
                check(ui.get_error().is_empty())?;
            }
            let pixels = || {
                ui.get_frame()
                    .to_rgba8()
                    .map(|f| f.as_bytes().to_vec())
                    .unwrap_or_default()
            };
            match step {
                -4 => {
                    // Свободная часть заголовка после кружков.
                    for x in [441., 779., 937.] {
                        check(ui.invoke_can_drag(x, 24.))?;
                    }
                    for (x, y) in [
                        (27., 27.),
                        (63., 27.),
                        (1039., 27.),
                        (441., 2.),
                        (973., 78.),
                        (864., 78.),
                    ] {
                        check(!ui.invoke_can_drag(x, y))?;
                    }
                    click(&ui, 856., 78.);
                }
                -3 => {
                    snapshot(&ui, &out, "click-B")?;
                    if ui.get_mode() != 1 || ui.get_page() != 5 {
                        return Err("Щелчок по B не открыл обзор".into());
                    }
                    for (i, y) in [122., 189., 255.].into_iter().enumerate() {
                        let flags = || [ui.get_thumbnails(), ui.get_quick(), ui.get_history()];
                        let initial = flags();
                        let mut toggled = initial;
                        toggled[i] = !initial[i];
                        click(&ui, 705., y);
                        check(flags() == toggled && ui.get_dirty())?;
                        click(&ui, 705., y);
                        check(flags() == initial && !ui.get_dirty())?;
                    }
                    click(&ui, 682., 66.);
                }
                -2 => {
                    if ui.get_mode() != 2 || ui.get_page() != 0 {
                        return Err("Щелчок по C не открыл разделы".into());
                    }
                    click(&ui, 76., 287.);
                }
                -1 => {
                    if ui.get_page() != 3 {
                        return Err("Щелчок по вкладке истории не принят".into());
                    }
                    click(&ui, 745., 78.);
                }
                0 => {
                    check(ui.get_mode() == mode && ui.get_page() == if b { 5 } else { 0 })?;
                    let bytes = pixels();
                    check(bytes.len() == SIDE as usize * SIDE as usize * 4)?;
                    if mode != 0 {
                        check(*sample.borrow() == bytes)?;
                    } else {
                        sample.replace(bytes);
                    }
                    shot("start")?;
                    match mode {
                        0 => click(&ui, 188., 610.),
                        1 => click(&ui, 465., 121.),
                        _ => click(&ui, 86., 174.),
                    }
                    check(ui.get_page() == 1)?;
                    ui.invoke_select_format(-1);
                    for i in [0, 1, 2] {
                        ui.invoke_select_format(i);
                    }
                    ui.set_query("st".into());
                }
                1 => {
                    shot("search")?;
                    if ui.get_selected() != 3 || ui.get_formats().row_count() != 4 {
                        return Err(format!(
                            "Выбрано {}, фильтр {}, строк {}",
                            ui.get_selected(),
                            ui.get_query(),
                            ui.get_formats().row_count()
                        ));
                    }
                    ui.set_query("".into());
                    ui.invoke_navigate(0);
                    ui.invoke_repaint(2);
                }
                2 => {
                    check(*sample.borrow() != pixels() && ui.get_dirty())?;
                    shot("style")?;
                    match mode {
                        0 => click(&ui, 176., 78.),
                        1 => ui.invoke_navigate(2),
                        _ => click(&ui, 76., 230.),
                    }
                    check(ui.get_page() == 2)?;
                }
                3 => {
                    shot("off")?;
                    ui.invoke_assign(1);
                }
                4 => {
                    check(ui.get_quick() && ui.get_hotkey() == 1)?;
                    shot("key")?;
                    ui.invoke_navigate(3);
                    ui.invoke_toggle(2);
                }
                5 => {
                    check(ui.get_history())?;
                    shot("empty")?;
                    ui.invoke_navigate(if b { 5 } else { 0 });
                    ui.window().set_size(LogicalSize::new(606., 416.));
                }
                6 => {
                    check(ui.invoke_can_drag(155., 24.))?;
                    check(ui.invoke_can_drag(349., 24.))?;
                    if mode == 0 {
                        click(&ui, 525., 66.);
                        check(ui.get_mode() == 1 && ui.get_page() == 5)?;
                        click(&ui, 571., 66.);
                        check(ui.get_mode() == 2 && ui.get_page() == 0)?;
                        click(&ui, 479., 66.);
                    }
                    check(
                        ui.get_mode() == mode
                            && ui.get_paint() == 2
                            && ui.get_history()
                            && ui.get_selected() == 3,
                    )?;
                    shot("narrow")?;
                    if b {
                        ui.invoke_navigate(0);
                    }
                    // Дать разметке пересчитать область модели после смены режима.
                    let _ = ui.window().take_snapshot().map_err(|e| e.to_string())?;
                    use slint::{
                        LogicalPosition,
                        platform::{Key, PointerEventButton, WindowEvent::*},
                    };
                    let button = PointerEventButton::Left;
                    let origin = LogicalPosition::new(if b { 100. } else { 360. }, 167.);
                    let position = LogicalPosition::new(origin.x + 74., origin.y + 20.);
                    for event in [
                        PointerMoved { position: origin },
                        PointerPressed {
                            position: origin,
                            button,
                        },
                        PointerMoved { position },
                        PointerReleased { position, button },
                        PointerScrolled {
                            position,
                            delta_x: 0.,
                            delta_y: 60.,
                        },
                        KeyPressed {
                            text: Key::RightArrow.into(),
                        },
                        KeyReleased {
                            text: Key::RightArrow.into(),
                        },
                        PointerExited,
                    ] {
                        ui.window().dispatch_event(event);
                    }
                }
                7 => {
                    if (ui.get_yaw(), ui.get_pitch(), ui.get_zoom()) != (77, 35, 110) {
                        return Err(format!(
                            "Вращение и масштаб {name}: {} {} {}",
                            ui.get_yaw(),
                            ui.get_pitch(),
                            ui.get_zoom()
                        ));
                    }
                    shot("orbit")?;
                    if mode == 0 {
                        let frame = pixels();
                        let id = ui.get_latest_id();
                        for (x, next) in [(525., 1), (571., 2), (479., 0)] {
                            click(&ui, x, 66.);
                            check(
                                ui.get_mode() == next
                                    && ui.get_latest_id() == id
                                    && (ui.get_yaw(), ui.get_pitch(), ui.get_zoom())
                                        == (77, 35, 110)
                                    && ui.get_paint() == 2
                                    && ui.get_dirty()
                                    && pixels() == frame,
                            )?;
                        }
                    }
                    check_thumbnail(&ui, &reference)?;
                }
                8 => {
                    ui.invoke_undo();
                    ui.window().set_size(if b {
                        LogicalSize::new(752., 492.)
                    } else {
                        LogicalSize::new(1040., 702.)
                    });
                }
                9 => {
                    check(
                        *sample.borrow() == pixels() && !ui.get_dirty() && ui.get_selected() == 17,
                    )?;
                    fail_thumbnail(&ui);
                }
                10 => {
                    check(!ui.get_error().is_empty() && ui.get_frame().size().width == 0)?;
                    shot("error")?;
                    ui.invoke_retry();
                    ui.set_contrast(true);
                    ui.set_still(true);
                }
                11 => {
                    check(*sample.borrow() == pixels())?;
                    shot("contrast")?;
                    ui.set_contrast(wumo_preview::high_contrast());
                    ui.set_still(wumo_preview::reduced_motion());
                    ui.invoke_navigate(4);
                }
                12 => {
                    shot("general")?;
                    match mode {
                        0 => click(&ui, 856., 78.),
                        1 => click(&ui, 682., 66.),
                        _ => click(&ui, 74., 119.),
                    }
                    check(ui.get_mode() == (mode + 1).min(2))?;
                }
                13 => {
                    ui.invoke_toggle(2);
                    ui.invoke_apply();
                    check(!ui.get_dirty() && state.saved.get().history)?;
                    check(*sample.borrow() == pixels())?;
                    ui.invoke_switch_mode(0);
                    ui.window().set_size(LogicalSize::new(1342., 802.));
                }
                14 => {
                    check(*sample.borrow() == pixels())?;
                    ui.invoke_retry();
                }
                15 => {
                    check(*sample.borrow() == pixels())?;
                    snapshot(&ui, &out, "A-wide")?;
                    return Ok(true);
                }
                _ => return Err("Неизвестный шаг проверки".into()),
            }
            counter.set(n + 1);
            Ok(false)
        };
        let result = run();
        if result != Ok(false) {
            let status = match result {
                Ok(_) => "PASS".to_owned(),
                Err(msg) => msg,
            };
            let _ = std::fs::write(out.join("result.txt"), status);
            ui.invoke_wm(-1);
        }
    });
    Ok(timer)
}
