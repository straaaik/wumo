//! Тот же размер, заголовок и исходный кадр, что в пробе Slint.
#![forbid(unsafe_code)]
#[path = "../../edge.rs"]
mod edge;
#[path = "../../passive.rs"]
mod passive;
use gpui::{
    App, Bounds, Context, IntoElement, Render, RenderImage, TitlebarOptions, Window, WindowBounds,
    WindowKind, WindowOptions, div, img, prelude::*, px, rgb, size,
};
use std::sync::Arc;
use wumo_preview::SIDE;

struct Peek {
    frame: Arc<RenderImage>,
    drawn: bool,
    shelf: Option<(bool, bool)>,
}
impl Render for Peek {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some((vertical, open)) = self.shelf {
            let mut panel = div()
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .bg(rgb(0x101010))
                .text_color(rgb(0xd2ccbb))
                .text_size(px(12.))
                .font_family("JetBrains Mono");
            if vertical {
                panel = panel.flex_col();
            }
            if open {
                for label in ["Корпус.stl", "Слой 0,2 мм", "Вид сверху.png"] {
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(186.))
                            .h(px(66.))
                            .border_1()
                            .border_color(rgb(0x383633))
                            .child(label),
                    );
                }
            } else {
                panel = panel.child(
                    div()
                        .bg(rgb(0x22d3ee))
                        .w(px(if vertical { 2. } else { 64. }))
                        .h(px(if vertical { 64. } else { 2. })),
                );
            }
            return panel;
        }
        if !self.drawn {
            self.drawn = true;
            window.on_next_frame(|_, _| println!("DRAW GPUI"));
        }
        div()
            .size_full()
            .relative()
            .bg(rgb(0x0a0a0a))
            .border_1()
            .border_color(rgb(0x272624))
            .child(img(self.frame.clone()).size_full())
            .child(
                div()
                    .absolute()
                    .left(px(16.))
                    .top(px(16.))
                    .text_size(px(11.))
                    .font_family("JetBrains Mono")
                    .text_color(rgb(0xd2ccbb))
                    .child("WUMO   //   Деталь с вырезом.STL"),
            )
    }
}
fn main() -> Result<(), String> {
    let mut pixels = passive::fixture()?;
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let buf = image::RgbaImage::from_raw(SIDE, SIDE, pixels).ok_or("Ошибка изображения")?;
    let frame = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    gpui_platform::application().run(move |app: &mut App| {
        let font = include_bytes!("../../../../design/3d-labs/fonts/JetBrainsMono-Variable.ttf");
        if app
            .text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(font)])
            .is_err()
        {
            println!("FAIL font");
            app.quit();
            return;
        }
        let bounds = Bounds::centered(None, size(px(512.), px(512.)), app);
        let opening = app.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(passive::title().into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |_, app| {
                app.new(|_| Peek {
                    frame,
                    drawn: false,
                    shelf: edge::enabled().then_some((true, false)),
                })
            },
        );
        app.spawn(async move |cx| {
            match opening.await {
                Ok(window) => {
                    if edge::enabled() {
                        let mut cycle = edge::Cycle::default();
                        loop {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(80))
                                .await;
                            match cycle.tick(
                                |vertical, open| {
                                    let _ = window.update(cx, |this, _, cx| {
                                        this.shelf = Some((vertical, open));
                                        cx.notify();
                                    });
                                },
                                |_| Ok(()),
                            ) {
                                Ok(false) => continue,
                                Ok(true) => println!("DRAW GPUI"),
                                Err(e) => println!("FAIL {e}"),
                            }
                            break;
                        }
                    } else {
                        cx.background_executor().timer(passive::DISPLAY).await;
                    }
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                Err(e) => println!("FAIL open {e}"),
            }
            cx.update(|app| app.quit());
        })
        .detach();
    });
    Ok(())
}
