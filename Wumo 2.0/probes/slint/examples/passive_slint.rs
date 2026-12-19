//! Пассивный просмотр STL. Это отдельная техническая проба, без регистрации клавиш.
#![deny(unsafe_code)]
#[path = "../../edge.rs"]
mod edge;
#[path = "../../passive.rs"]
mod passive;
#[path = "../src/shelf_ui.rs"]
mod shelf_ui;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use wumo_preview::SIDE;

slint::slint! {
    #[edition = "1.19"]
    import { Theme, Data } from "../src/controls.slint";
    export component Peek inherits Window {
        in property <image> frame;
        in property <string> caption;
        title: caption;
        no-frame: true;
        always-on-top: true;
        width: 512px; height: 512px;
        background: Theme.base;
        Rectangle {
            border-color: Theme.edge; border-width: 1px;
            Image { source: root.frame; width: 100%; height: 100%; image-fit: contain; }
            Data { x: 16px; y: 12px; height: 24px; color: Theme.text; text: "WUMO   //   Деталь с вырезом.STL"; }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attrs| attrs.with_active(false).with_skip_taskbar(true))
        .select()?;
    if edge::enabled() {
        return run_edge();
    }
    let pixels = passive::fixture()?;
    let ui = Peek::new()?;
    ui.set_caption(passive::title().into());
    ui.set_frame(Image::from_rgba8(
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, SIDE, SIDE),
    ));
    ui.show()?;
    let weak = ui.as_weak();
    slint::Timer::single_shot(passive::DISPLAY, move || {
        if let Some(ui) = weak.upgrade() {
            if let Ok(frame) = ui.window().take_snapshot()
                && frame
                    .as_bytes()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[1] > 170 && p[1] > p[0])
            {
                println!("DRAW Slint");
            }
            let _ = ui.hide();
        }
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop()?;
    Ok(())
}

fn run_edge() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::var_os("WUMO_EDGE_PROBE").unwrap());
    let panel = shelf_ui::EdgeShelf::new()?;
    panel.set_caption(passive::title().into());
    panel.set_contrast(wumo_preview::high_contrast());
    panel.set_still(wumo_preview::reduced_motion());
    panel.show()?;
    let weak = panel.as_weak();
    let mut cycle = edge::Cycle::default();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(80),
        move || {
            let panel = weak.unwrap();
            let result = cycle.tick(
                |vertical, open| {
                    panel.set_vertical(vertical);
                    panel.set_expanded(open);
                },
                |name| {
                    let pixels = panel
                        .window()
                        .take_snapshot()
                        .map_err(|e| std::io::Error::other(e.to_string()))?;
                    let path = dir.join(format!("{}-{name}.png", std::process::id()));
                    wumo_preview::save(&path, pixels.width(), pixels.height(), pixels.as_bytes())
                        .map_err(std::io::Error::other)
                },
            );
            match result {
                Ok(false) => return,
                Ok(true) => println!("DRAW Slint"),
                Err(error) => println!("FAIL {error}"),
            }
            let _ = panel.hide();
            let _ = slint::quit_event_loop();
        },
    );
    slint::run_event_loop()?;
    Ok(())
}
