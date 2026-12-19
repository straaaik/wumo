//! Вторая техническая проба M1. Окно не регистрирует системные обработчики.
#![deny(unsafe_code)]
use gpui::{
    App, Bounds, Context, FocusHandle, IntoElement, KeyDownEvent, Render, RenderImage,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, img, prelude::*, px, rgb, size,
};
use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;
use wumo_preview::{Preview, SIDE, Source, View};

struct Sample {
    focus: FocusHandle,
    preview: Preview,
    view: View,
    pending: Option<u32>,
    image: Option<Arc<RenderImage>>,
    formats: [bool; 3],
    quick: bool,
    history: bool,
    error: Option<&'static str>,
}

impl Sample {
    fn new(window: &mut Window, cx: &mut Context<Self>, testing: bool) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (send, recv) = async_channel::unbounded();
        let path = std::env::current_exe()
            .expect("Не найден путь программы")
            .with_file_name("wumo-render.exe");
        let mut preview = Preview::new(path, move |f| {
            let _ = send.try_send(f);
        });
        let view = View::default();
        let id = preview.open(Source::Sample, view);
        cx.spawn(async move |this, cx| {
            let mut first = None;
            while let Ok(f) = recv.recv().await {
                if testing {
                    cx.background_executor()
                        .timer(Duration::from_millis(350))
                        .await;
                }
                let update = this.update(cx, |this, cx| {
                    {
                        if Some(f.id) != this.pending {
                            return;
                        }
                        this.pending = None;
                        match f.rgba {
                            Ok(mut rgba) => {
                                for pixel in rgba.as_chunks_mut::<4>().0 {
                                    pixel.swap(0, 2);
                                }
                                if let Some(buf) = image::RgbaImage::from_raw(SIDE, SIDE, rgba) {
                                    let frame = image::Frame::new(buf);
                                    let next = Arc::new(RenderImage::new(vec![frame]));
                                    if let Some(old) = this.image.replace(next) {
                                        cx.drop_image(old, None);
                                    }
                                }
                            }
                            Err(msg) => this.error = Some(msg),
                        }
                        cx.notify();
                    }
                    if !testing {
                        return;
                    }
                    if this.error.is_some() {
                        println!("FAIL {:?}", this.error);
                        cx.quit();
                        return;
                    }
                    if this.pending.is_some() {
                        return;
                    }
                    if let Some(ref image) = this.image {
                        let bytes = image.as_bytes(0).expect("Кадр отсутствует");
                        if let Some(ref start) = first {
                            if bytes != start
                                && this.formats == [true; 3]
                                && this.quick
                                && this.history
                            {
                                println!("PASS sample, 3 formats, color, shortcut, history");
                            } else {
                                println!("FAIL state");
                            }
                            cx.quit();
                        } else {
                            first = Some(bytes.to_vec());
                            for i in [0, 1, 2, 3, 4, 5] {
                                this.action(i, cx);
                            }
                        }
                    }
                });
                if update.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            focus,
            preview,
            view,
            pending: Some(id),
            image: None,
            formats: [false; 3],
            quick: false,
            history: false,
            error: None,
        }
    }

    fn action(&mut self, i: usize, cx: &mut Context<Self>) {
        match i {
            0..=2 => self.formats[i] = !self.formats[i],
            3 => {
                self.view.color = if self.view.color == 0x75f2bf {
                    0xf4a879
                } else {
                    0x75f2bf
                }
            }
            4 => self.quick = !self.quick,
            5 => self.history = !self.history,
            6 => self.view.yaw = (self.view.yaw + 525) % 360 - 180,
            7 => self.view.yaw = (self.view.yaw + 555) % 360 - 180,
            _ => return,
        }
        if matches!(i, 3 | 6 | 7) {
            self.pending = Some(self.preview.redraw(self.view));
        }
        cx.notify();
    }
}

impl Render for Sample {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let side = (f32::from(window.viewport_size().width) - 312.)
            .min(f32::from(window.viewport_size().height) - 70.)
            .clamp(120., 512.);
        let flags = [
            self.formats[0],
            self.formats[1],
            self.formats[2],
            self.view.color == 0xf4a879,
            self.quick,
            self.history,
            false,
            false,
        ];
        let labels = [
            "STL",
            "3MF",
            "OBJ",
            "Цвет · глина",
            "Просмотр · Пробел",
            "История",
            "Повернуть влево",
            "Повернуть вправо",
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0a0a0a))
            .text_color(rgb(0xd2ccbb))
            .font_family("Inter")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "left" => this.action(6, cx),
                    "right" => this.action(7, cx),
                    s => {
                        if let Ok(n @ 1..=6) = s.parse::<usize>() {
                            this.action(n - 1, cx);
                        }
                    }
                }
            }))
            .child(
                div()
                    .bg(rgb(0x121212))
                    .p_3()
                    .text_size(px(13.))
                    .font_family("JetBrains Mono")
                    .child("WUMO   //   ПРОБА GPUI     ·     Только этот сеанс"),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .p_3()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(250.))
                            .gap_1()
                            .text_size(px(12.))
                            .children(labels.into_iter().enumerate().map(|(i, title)| {
                                let key = if i < 6 {
                                    (i + 1).to_string()
                                } else if i == 6 {
                                    "←".into()
                                } else {
                                    "→".into()
                                };
                                let mark = if flags[i] { "✓" } else { " " };
                                div()
                                    .id(i)
                                    .bg(rgb(0x171717))
                                    .border_1()
                                    .border_color(rgb(0x272624))
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .px_3()
                                    .py_2()
                                    .text_color(rgb(if flags[i] { 0x00d3f2 } else { 0xd2ccbb }))
                                    .hover(|h| h.bg(rgb(0x262626)))
                                    .on_click(cx.listener(move |this, _, _, cx| this.action(i, cx)))
                                    .child(format!("{key}     [ {title} ]  {mark}"))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .child(self.error.unwrap_or("Пример миниатюры"))
                            .when_some(self.image.clone(), |d, image| {
                                d.child(img(image).size(px(side)))
                            }),
                    ),
            )
    }
}

fn main() {
    let testing = std::env::args_os().nth(1).is_some_and(|s| s == "--qa");
    gpui_platform::application().run(move |app: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = vec![
            Cow::Borrowed(include_bytes!(
                "../../../../design/3d-labs/fonts/Inter-Variable.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../design/3d-labs/fonts/JetBrainsMono-Variable.ttf"
            )),
        ];
        if app.text_system().add_fonts(fonts).is_err() {
            println!("Ошибка загрузки шрифтов");
        }
        app.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(820.), px(544.)), app);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Wumo · GPUI".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(606.), px(416.))),
            focus: !testing,
            ..Default::default()
        };
        let opening = app.open_window(options, move |window, app| {
            app.new(|cx| Sample::new(window, cx, testing))
        });
        app.spawn(async move |cx| {
            if let Err(e) = opening.await {
                println!("FAIL {e}");
                cx.update(|app| app.quit());
            }
        })
        .detach();
        if testing {
            app.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(22))
                    .await;
                println!("FAIL timeout");
                cx.update(|app| app.quit());
            })
            .detach();
        } else {
            app.activate(true);
        }
    });
}
