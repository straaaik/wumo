//! Измерение до буфера в памяти. Сценарий и контрольные пиксели из qa/Probe/Program.cs.
#![forbid(unsafe_code)]
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use wumo_preview::{Preview, Source, View};

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let worker = args.next().unwrap();
    let model = args.next().unwrap();
    let dir = args.next().unwrap();
    let light = match std::env::args_os()
        .nth(4)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        None | Some("0") => 0,
        Some("65") => 65,
        _ => panic!("Ожидается свет 0 или 65"),
    };
    let mut samples = File::create_new(dir.join("samples.csv")).unwrap();
    let mut motion = File::create_new(dir.join("motion.csv")).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut preview = Preview::new(worker, move |f| {
        let _ = tx.send(f);
    });
    let pixels = |id| loop {
        match rx.recv_timeout(Duration::from_secs(8)) {
            Ok(f) if f.id == id => break f.rgba,
            Ok(_) => continue,
            Err(_) => break Err("Нет кадра до контрольного срока"),
        }
    };
    let view = View {
        yaw: 0,
        pitch: 90,
        light,
        ..View::default()
    };
    let header = "build,test,fixture,backend,cache,run,result,total_ms";
    writeln!(samples, "{header}").unwrap();
    writeln!(motion, "{header}").unwrap();
    let mut failures = 0;
    for i in -3..=30 {
        let cache = match i {
            -3 => "initial",
            ..=0 => "warmup",
            _ => "warm-host",
        };
        let start = Instant::now();
        let first = pixels(preview.open(Source::Path(model.clone()), view));
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let valid = first.as_ref().is_ok_and(|p| {
            p.len() == 512 * 512 * 4
                && p[4 * (256 * 512 + 256) + 3] == 0
                && p[4 * (256 * 512 + 125) + 3] == 255
                && p[3] == 0
        });
        let status = if valid {
            "ok"
        } else {
            failures += 1;
            "NoFrame"
        };
        writeln!(
            samples,
            "rust,first-buffer,ring-165904,cpu,{cache},{i},{status},{elapsed:.4}"
        )
        .unwrap();
        let start = Instant::now();
        let turn = if valid {
            pixels(preview.redraw(View { yaw: 10, ..view }))
        } else {
            Err("Не открыт исходник")
        };
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let changed = turn
            .as_ref()
            .is_ok_and(|p| p[4 * (256 * 512 + 125) + 3] == 255)
            && turn != first;
        let status = if changed {
            "ok"
        } else {
            failures += 1;
            "NoNewFrame"
        };
        let cache = if i > 0 { "open-model" } else { cache };
        writeln!(
            samples,
            "rust,first-turn,ring-165904,cpu,{cache},{i},{status},{elapsed:.4}"
        )
        .unwrap();
    }
    let mut previous = pixels(preview.open(Source::Path(model), view));
    for yaw in 1..=2 {
        if previous.is_err() {
            break;
        }
        previous = pixels(preview.redraw(View { yaw, ..view }));
    }
    if previous.is_err() {
        writeln!(motion, "rust,motion,ring-165904,cpu,warmup,0,NoFrame,0").unwrap();
        panic!("Не получен кадр прогрева");
    }
    let mut intervals = Vec::new();
    let start = Instant::now();
    let mut last = start;
    let mut yaw = 3;
    while start.elapsed() < Duration::from_secs(10) {
        let current = pixels(preview.redraw(View { yaw, ..view }));
        let now = Instant::now();
        let status = if current.is_err() {
            "NoFrame"
        } else if current == previous {
            "Duplicate"
        } else {
            "ok"
        };
        intervals.push((now.duration_since(last).as_secs_f64() * 1000., status));
        if status != "ok" {
            failures += 1;
        }
        if current.is_err() {
            break;
        }
        previous = current;
        last = now;
        yaw = (yaw + 1) % 360;
    }
    for (i, (elapsed, status)) in intervals.iter().enumerate() {
        writeln!(
            motion,
            "rust,motion,ring-165904,cpu,open-model,{},{status},{elapsed:.4}",
            i + 1
        )
        .unwrap();
    }
    assert_eq!(failures, 0);
}
