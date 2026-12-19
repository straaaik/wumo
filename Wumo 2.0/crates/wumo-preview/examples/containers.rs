//! Изолированный клиент рендера. Файлы и снимки только из qa/Test-Containers.ps1.
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use wumo_preview::quick::{Context, QuickPreview, Settings, Trigger, Update};
use wumo_preview::{MeshFormat, Preview, SIDE, Source, View, render_mesh_stream_from, save};

fn quick(worker: PathBuf, dir: &std::path::Path, mesh: &[u8], picture: &[u8]) {
    let (wake, ready) = mpsc::channel();
    let mut quick = QuickPreview::new(
        worker,
        Settings {
            quick: true,
            ..Settings::default()
        },
        move || {
            let _ = wake.send(());
        },
    );
    let current = Context::Explorer { window: 10, tab: 2 };
    let wait = |q: &mut QuickPreview| {
        ready.recv_timeout(Duration::from_secs(8)).unwrap();
        let Some(Update::Image {
            rgba,
            cached: false,
            ..
        }) = q.poll(current)
        else {
            panic!("Не получен кадр просмотра")
        };
        rgba
    };
    for (name, expected, can_turn) in [
        ("assembly.3MF", mesh, true),
        ("broken-mesh.3mf", picture, false),
        ("tail.GCODE", picture, false),
    ] {
        for cached in [false, true] {
            let ticket = quick.press(Trigger::Space, current, (0, 0)).unwrap();
            let target = ticket.resolve(current, ticket.aim, &[dir.join(name)], true);
            let style = View {
                original: true,
                ..View::default()
            };
            let frame = match quick.resolved(target, current, style) {
                Some(Update::Waiting) if !cached => wait(&mut quick),
                Some(Update::Image {
                    rgba, cached: true, ..
                }) if cached => rgba,
                Some(Update::Info(info)) => panic!("Не удалось получить {name} — {}", info.reason),
                _ => panic!("Неожиданный ответ для {name}, кэш {cached}"),
            };
            assert!(&*frame == expected, "Неверный источник {name}");
            assert_eq!(quick.camera(80, 45, 95), can_turn);
            if can_turn {
                assert!(wait(&mut quick) != frame);
            }
            assert!(quick.release(Trigger::Space));
        }
    }
    quick.configure(Settings::default());
    assert_eq!(quick.cache_bytes(), 0);
    println!(
        "PASS hold 3mf=geometry_first fallback=picture gcode=picture camera=mesh_only cache=verified"
    );
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let worker = args.next().unwrap();
    let fixtures = args.next().unwrap();
    let out = args.next().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut client = Preview::new(worker.clone(), move |frame| {
        let _ = tx.send(frame);
    });
    let wait = |id| {
        let frame = rx.recv_timeout(Duration::from_secs(18)).unwrap();
        assert_eq!(frame.id, id);
        frame
    };
    let view = View::default();
    let path = |name: &str| Source::Path(out.join(name));
    for ext in [
        "stl", "obj", "ply", "glb", "gltf", "3mf", "fcstd", "f3d", "f3z", "gcode", "sldprt",
        "sldasm",
    ] {
        let stems = match ext {
            "stl" => ["triangle", "truncated"],
            "obj" | "ply" | "glb" | "gltf" => ["triangle", "invalid"],
            _ => ["preview", "invalid"],
        };
        for stem in stems {
            let input = fixtures.join(format!("{stem}.{ext}"));
            let upper = out.join(format!("{stem}.{}", ext.to_ascii_uppercase()));
            let bytes = std::fs::read(&input).unwrap();
            std::io::Write::write_all(&mut std::fs::File::create_new(&upper).unwrap(), &bytes)
                .unwrap();
            let lower = wait(client.open(Source::Path(input), view));
            let upper = wait(client.open(Source::Path(upper), view));
            assert_eq!(lower.rgba.is_ok(), stem == stems[0], "{stem}.{ext}");
            assert!(
                lower.rgba == upper.rgba && lower.embedded == upper.embedded,
                "Регистр {stem}.{ext}"
            );
        }
    }
    println!("PASS 12 extensions valid=identical invalid=identical lowercase=uppercase");
    let mut first = None;
    for ext in ["3mf", "fcstd", "f3d", "f3z", "gcode", "sldprt", "sldasm"] {
        let file = |stem: &str| Source::Path(fixtures.join(format!("{stem}.{ext}")));
        let bad = wait(client.open(file("invalid"), view));
        assert!(
            matches!(
                bad.rgba,
                Err("Файл повреждён или не содержит видимых граней"
                    | "В файле нет доступной миниатюры")
            ),
            "{ext} {:?}",
            bad.rgba.err()
        );
        let pic = wait(client.open(file("preview"), view))
            .rgba
            .unwrap_or_else(|e| panic!("{ext} {e}"));
        assert_eq!(pic.len(), (SIDE * SIDE * 4) as usize);
        assert!(pic[3] == 0 && pic.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        assert!(
            first.get_or_insert_with(|| pic.clone()) == &pic,
            "Разные миниатюры {ext}"
        );
        let style = View {
            yaw: 130,
            pitch: 56,
            light: 10,
            color: 0xbb0000,
            original: true,
            ..view
        };
        assert!(wait(client.redraw(style)).rgba.unwrap() == pic);
        for next in [
            View {
                margin: 27,
                ..style
            },
            View { zoom: 54, ..style },
        ] {
            assert!(wait(client.redraw(next)).rgba.unwrap() != pic);
        }
        assert!(wait(client.redraw(view)).rgba.unwrap() == pic);
        println!(
            "PASS {ext} invalid_recovery picture=identical style=independent zoom margin restore"
        );
    }
    let picture = first.unwrap();
    save(&out.join("picture.png"), SIDE, SIDE, &picture).unwrap();
    let geo = View {
        prefer_embedded: false,
        original: true,
        ..view
    };
    let cover = wait(client.open(path("assembly.3MF"), view));
    assert!(cover.embedded && cover.rgba.unwrap() == picture);
    let assembly = wait(client.open(path("assembly.3MF"), geo));
    assert!(!assembly.embedded);
    let mesh = assembly.rgba.unwrap();
    assert!(mesh != picture);
    save(&out.join("assembly.3mf.iso.png"), SIDE, SIDE, &mesh).unwrap();
    let flat = wait(client.redraw(View {
        yaw: 0,
        pitch: 0,
        light: 0,
        ..geo
    }))
    .rgba
    .unwrap();
    assert!(flat != mesh);
    save(&out.join("assembly.3mf.png"), SIDE, SIDE, &flat).unwrap();
    for variant in ["broken-cover.3mf", "missing-cover.3mf"] {
        assert!(
            wait(client.open(
                path(variant),
                View {
                    original: true,
                    ..view
                }
            ))
            .rgba
            .unwrap()
                == mesh
        );
    }
    assert!(
        wait(client.open(path("broken-mesh.3mf"), geo))
            .rgba
            .unwrap()
            == picture
    );
    assert!(
        wait(client.open(path("missing-mesh.3mf"), geo))
            .rgba
            .unwrap()
            == picture
    );
    assert!(matches!(
        wait(client.open(path("empty.fcstd"), view)).rgba,
        Err("В файле нет доступной миниатюры")
    ));
    println!("PASS 3mf preferred=both fallback=both invalid_or_missing no_preview=controlled");
    let tail = wait(client.open(path("tail.GCODE"), view));
    assert_eq!(tail.bytes, 2 * wumo_core::GCODE_SCAN as u64 + 1);
    assert!(tail.rgba.unwrap() == picture);
    let file = std::fs::File::open(out.join("tail.GCODE")).unwrap();
    let n = file.metadata().unwrap().len();
    let pipe =
        render_mesh_stream_from(&worker, file, n, MeshFormat::GCode, view, Instant::now()).unwrap();
    assert!(pipe == picture);
    println!("PASS gcode bytes={n} sent={} path=stream", tail.bytes);
    let jpg = wait(client.open(path("jpeg.gcode"), view)).rgba.unwrap();
    let pos = ((SIDE + 1) * SIDE * 2) as usize;
    let [red, green, blue, alpha] = jpg.as_chunks::<4>().0[pos / 4];
    assert!(red >= 248 && green < 8 && blue < 8 && alpha == 255 && jpg[3] == 0);
    let semitransparent = wait(client.open(path("alpha.fcstd"), view)).rgba.unwrap();
    let mid = semitransparent.as_chunks::<4>().0[pos / 4];
    assert_eq!(mid[3], 128);
    for (sample, expected) in mid.iter().zip([128, 40, 80]) {
        assert!(sample.abs_diff(expected) <= 1);
    }
    println!("PASS jpeg red alpha128 straight_rgba={mid:?}");
    drop(client);
    quick(worker, &out, &mesh, &picture);
}
