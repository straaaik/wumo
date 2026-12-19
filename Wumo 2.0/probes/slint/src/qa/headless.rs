//! Рендер компонента Lab в памяти через программный адаптер без HWND и системного ввода.
use super::*;
use slint::platform::{
    self, EventLoopProxy, Platform, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::sync::mpsc;

type Task = Box<dyn FnOnce() + Send>;
#[derive(Clone)]
struct MemoryPlatform(mpsc::Sender<Task>);

impl Platform for MemoryPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(self.clone()))
    }
}

impl EventLoopProxy for MemoryPlatform {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, task: Task) -> Result<(), slint::EventLoopError> {
        self.0
            .send(task)
            .map_err(|_| slint::EventLoopError::EventLoopTerminated)
    }
}

#[test]
#[ignore = "Пути задаёт qa/Test-Miniature.ps1"]
fn thumbnail_settings_in_memory() {
    let dir = PathBuf::from(std::env::var_os("WUMO_QA_DIR").unwrap());
    let worker = PathBuf::from(std::env::var_os("WUMO_QA_WORKER").unwrap());
    let (tx, rx) = mpsc::channel();
    platform::set_platform(Box::new(MemoryPlatform(tx))).unwrap();
    let ui = Lab::new().unwrap();
    let state = setup(&ui, worker);
    ui.set_still(true);
    ui.set_contrast(false);
    let resize = |width, height| ui.window().set_size(LogicalSize::new(width, height));
    resize(1224., 702.);
    // show() здесь обращается только к MinimalSoftwareWindow.
    ui.show().unwrap();
    let wait = || {
        let end = Instant::now() + Duration::from_secs(8);
        while ui.get_busy() {
            let task = rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
            task();
        }
        assert!(ui.get_error().is_empty(), "{}", ui.get_error());
        let image = ui.get_frame().to_rgba8().unwrap();
        assert_eq!((image.width(), image.height()), (SIDE, SIDE));
        image.as_bytes().to_vec()
    };
    state.render_sample(&ui);
    let initial = wait();
    check_thumbnail(&ui, &RefCell::default()).unwrap();
    assert!(ui.get_widgets() && ui.get_model_visible() && !ui.get_dirty());
    for (i, factor) in [1., 1.25, 1.5, 1.75, 2.].into_iter().enumerate() {
        ui.window().dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: factor,
        });
        resize(1224., 702.);
        snapshot(&ui, &dir, &format!("settings-{}", 100 + 25 * i)).unwrap();
        for x in [920., 1110.] {
            assert!(ui.invoke_can_drag(x, 24.));
        }
        assert!(!ui.invoke_can_drag(25., 24.));
        resize(606., 416.);
        snapshot(&ui, &dir, &format!("narrow-{}", 100 + 25 * i)).unwrap();
        assert!(ui.invoke_can_drag(553., 24.));
    }
    ui.window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1. });
    resize(1224., 702.);
    ui.invoke_repaint(2);
    let paint = wait();
    assert!(paint != initial && ui.get_dirty());
    ui.invoke_camera(77, 35, 110);
    let changed = wait();
    assert!(changed != paint);
    ui.set_light(24);
    ui.invoke_update_view();
    let lit = wait();
    assert!(lit != changed);
    snapshot(&ui, &dir, "style").unwrap();
    ui.invoke_navigate(3);
    assert!(!ui.get_model_visible());
    ui.invoke_navigate(0);
    assert!(ui.get_model_visible() && wait() == lit);
    ui.invoke_undo();
    assert!(wait() == initial && !ui.get_dirty());
    fail_thumbnail(&ui);
    assert!(!ui.get_error().is_empty());
    ui.invoke_retry();
    assert!(wait() == initial);
    ui.set_contrast(true);
    snapshot(&ui, &dir, "contrast").unwrap();
    ui.hide().unwrap();
    println!("PASS settings sample only, 5 scales, 2 sizes, style, light, navigation, undo, retry");
}
