use std::{path::PathBuf, sync::mpsc, time::Duration};
use wumo_preview::{Preview, SIDE, Source, View, save};

fn compare_views(previous: PathBuf, current: PathBuf, models: impl IntoIterator<Item = PathBuf>) {
    let make = |worker| {
        let (tx, rx) = mpsc::channel();
        (
            Preview::new(worker, move |f| {
                let _ = tx.send(f);
            }),
            rx,
        )
    };
    let mut clients = [make(previous), make(current)];
    for path in models {
        for i in 0..24 {
            let view = View {
                yaw: -173 + i * 15,
                pitch: 8 + (i * 29) % 82,
                zoom: [35, 100, 175, 400][i as usize % 4],
                light: [0, 65, 100][i as usize % 3],
                original: i % 2 == 0,
                color: 0xf0af32,
                ..View::default()
            };
            let [old, new] = clients.each_mut().map(|(client, rx)| {
                let id = if i == 0 {
                    client.open(Source::Path(path.clone()), view)
                } else {
                    client.redraw(view)
                };
                let frame = rx.recv_timeout(Duration::from_secs(18)).unwrap();
                assert_eq!(frame.id, id);
                frame.rgba
            });
            assert!(old == new, "Расхождение на шаге {i}, {view:?}");
            assert!(
                old.is_ok(),
                "Обе версии вернули ошибку на шаге {i}, {view:?}"
            );
        }
        println!("PASS {:?} equal_frames=24", path.file_name().unwrap());
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("Нет каталога примеров"));
    let out = PathBuf::from(std::env::args_os().nth(2).expect("Нет пути PNG"));
    let exe = std::env::current_exe().unwrap();
    let (tx, rx) = mpsc::channel();
    let worker = std::env::args_os()
        .nth(3)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            exe.parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("wumo-render.exe")
        });
    let mut preview = Preview::new(worker.clone(), move |f| {
        let _ = tx.send(f);
    });
    let wait = |id| loop {
        let f = rx
            .recv_timeout(Duration::from_secs(18))
            .expect("Нет ответа");
        if f.id == id {
            break f.rgba;
        }
    };
    let view = View::default();
    let mut first = preview.open(Source::Sample, view);
    let sample = wait(first).unwrap();
    assert!(sample.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    println!("PASS sample");
    let changed = View {
        yaw: 52,
        light: 35,
        color: 0xffbb00,
        zoom: 113,
        ..view
    };
    for next in [
        View { yaw: 52, ..view },
        View { pitch: -40, ..view },
        View {
            color: 0xffbb00,
            ..view
        },
        View { light: 35, ..view },
        View { zoom: 113, ..view },
        View { margin: 20, ..view },
        View {
            original: true,
            ..view
        },
    ] {
        assert!(wait(preview.redraw(next)).unwrap() != sample, "{next:?}");
    }
    println!("PASS rotation, tilt, color, light, zoom, margin, file colors");
    first = preview.open(Source::Path(dir.join("Деталь с вырезом.STL")), view);
    assert!(wait(first).unwrap() == sample);
    assert!(wait(preview.open(Source::Path(dir.join("triangle.stl")), view)).is_ok());
    println!("PASS binary and ASCII");
    for name in ["empty.stl", "truncated.stl", "over.stl"] {
        assert!(wait(preview.open(Source::Path(dir.join(name)), view)).is_err());
    }
    println!("PASS empty, truncated, limit");
    let mut reference = None;
    let scenes = out.with_file_name("assembly.glb").is_file();
    let formats = if scenes {
        &["obj", "ply", "glb", "gltf"][..]
    } else {
        &["obj", "ply"][..]
    };
    for extension in formats {
        let path = |name| Source::Path(dir.join(format!("{name}.{extension}")));
        assert!(wait(preview.open(path("invalid"), view)).is_err());
        let original = wait(preview.open(path("triangle"), view)).unwrap();
        assert!(original.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        let rotated = wait(preview.redraw(changed)).unwrap();
        assert!(rotated != original);
        assert!(wait(preview.redraw(view)).unwrap() == original);
        save(
            &out.with_extension(format!("{extension}.png")),
            SIDE,
            SIDE,
            &original,
        )
        .unwrap();
        let pair = (original, rotated);
        if let Some(first) = &reference {
            assert!(first == &pair);
        }
        reference = Some(pair);
        println!("PASS {extension} invalid, recover, change, restore, PNG");
    }
    println!("PASS {formats:?} identical in both views");
    if scenes {
        let mut reference = None;
        for extension in ["GLB", "GLTF"] {
            let source = Source::Path(out.with_file_name(format!("assembly.{extension}")));
            let front = View {
                yaw: 0,
                pitch: 0,
                light: 0,
                original: true,
                ..view
            };
            let flat = wait(preview.open(source, front)).unwrap();
            let sample = |x: usize, y: usize| &flat[4 * (512 * y + x)..4 * (512 * y + x + 1)];
            assert_eq!(sample(256, 165), [0, 0, 0, 0]);
            assert_eq!(sample(100, 165), [255, 156, 82, 255]);
            assert_eq!(sample(412, 165), [255, 156, 82, 255]);
            let iso = wait(preview.redraw(View {
                original: true,
                ..view
            }))
            .unwrap();
            assert!(iso != flat);
            assert!(wait(preview.redraw(view)).unwrap() != iso);
            assert!(wait(preview.redraw(front)).unwrap() == flat);
            let prefix = format!("assembly.{}", extension.to_ascii_lowercase());
            save(
                &out.with_file_name(format!("{prefix}.png")),
                SIDE,
                SIDE,
                &flat,
            )
            .unwrap();
            save(
                &out.with_file_name(format!("{prefix}.iso.png")),
                SIDE,
                SIDE,
                &iso,
            )
            .unwrap();
            let pair = (flat, iso);
            if let Some(first) = &reference {
                assert!(first == &pair);
            }
            reference = Some(pair);
            println!(
                "PASS {extension} instances, material and vertex colors, two views, color override, restore"
            );
        }
    }
    if let Some(models) = std::env::args_os().nth(4).map(PathBuf::from) {
        let mut reference = None;
        for extension in ["OBJ", "PLY"] {
            let source = Source::Path(models.join(format!("bracket.{extension}")));
            let front = View {
                yaw: 0,
                pitch: 0,
                light: 0,
                original: true,
                ..view
            };
            let flat = wait(preview.open(source, front)).unwrap();
            let pixel = |x: usize, y: usize| &flat[4 * (y * 512 + x)..4 * (y * 512 + x + 1)];
            assert_eq!(pixel(256, 165), [0, 0, 0, 0]);
            for x in [125, 387] {
                assert_eq!(pixel(x, 165), [240, 154, 70, 255]);
            }
            assert_eq!(pixel(256, 370), [240, 154, 70, 255]);
            let iso = wait(preview.redraw(View {
                original: true,
                ..view
            }))
            .unwrap();
            assert!(iso != flat);
            assert!(wait(preview.redraw(view)).unwrap() != iso);
            let prefix = format!("bracket.{}", extension.to_ascii_lowercase());
            save(
                &out.with_file_name(format!("{prefix}.png")),
                SIDE,
                SIDE,
                &flat,
            )
            .unwrap();
            save(
                &out.with_file_name(format!("{prefix}.iso.png")),
                SIDE,
                SIDE,
                &iso,
            )
            .unwrap();
            let pair = (flat, iso);
            if let Some(first) = &reference {
                assert!(first == &pair);
            }
            reference = Some(pair);
            println!("PASS {extension} bracket cutout, RGB, two views, color override");
        }
    }
    let ring = wait(preview.open(Source::Path(dir.join("ring.stl")), view)).unwrap();
    assert!(ring.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    for yaw in -150..150 {
        preview.redraw(View { yaw, ..view });
    }
    assert!(wait(preview.redraw(changed)).unwrap() != ring);
    assert!(wait(preview.redraw(view)).unwrap() == ring);
    println!("PASS ring, 300 camera changes, restore");
    preview.open(Source::Path(dir.join("cancel.stl")), view);
    std::thread::sleep(Duration::from_millis(45));
    preview.open(Source::Sample, changed);
    let pixels = wait(preview.redraw(view)).unwrap();
    assert!(pixels == sample);
    println!("PASS cancel, reopen and latest frame");
    save(&out, SIDE, SIDE, &pixels).unwrap();
    assert!(save(&out, SIDE, SIDE, &pixels).is_err());
    println!("PASS PNG and refusal to overwrite");
    if let Some(previous) = std::env::args_os().nth(5) {
        drop(preview);
        let models = PathBuf::from(std::env::args_os().nth(4).unwrap());
        compare_views(
            previous.into(),
            worker,
            [
                dir.join("Деталь с вырезом.STL"),
                dir.join("ring.stl"),
                dir.join("cancel.stl"),
                models.join("bracket.ply"),
            ],
        );
    }
}
