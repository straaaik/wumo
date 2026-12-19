use super::*;
use std::{sync::mpsc, thread, time::Instant};
const TAB: Context = Context::Explorer { window: 7, tab: 9 };
const OTHER: Context = Context::Explorer { window: 7, tab: 10 };
fn enabled() -> Settings {
    Settings {
        quick: true,
        ..Settings::default()
    }
}
fn idle() -> QuickPreview {
    QuickPreview::new(PathBuf::new(), enabled(), || {})
}
fn down(q: &mut QuickPreview) -> Ticket {
    q.press(Trigger::Space, TAB, (1, 1)).unwrap()
}

fn key(number: u64) -> Key {
    let version = Version {
        bytes: 512,
        written: number,
        created: 8,
        changed: Some(3),
        identity: Some((42, [1; 16])),
    };
    Key {
        model: LocalModel {
            path: PathBuf::from(format!("fixture-{number}.stl")),
            format: MeshFormat::Stl,
            version,
            change: local::DirectoryChange::for_file(
                &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/quick/tests.rs"),
            )
            .map(Arc::new),
        },
        view: View::default(),
        size: Size::Normal,
    }
}

#[test]
fn ignores_repeats_wrong_input_unknown_files_and_multiple_selection() {
    let mut q = idle();
    assert!(q.press(Trigger::Key(115), TAB, (0, 0)).is_none());
    for context in [Context::Editing, Context::Other] {
        assert!(q.press(Trigger::Space, context, (0, 0)).is_none());
    }
    let ticket = down(&mut q);
    assert_eq!(ticket.aim, Aim::Selected);
    assert!(q.press(Trigger::Space, TAB, (0, 0)).is_none());
    assert!(!q.release(Trigger::Mouse(1)));
    let redir = PathBuf::from(r"C:\unavailable.stl");
    for paths in [
        vec![],
        vec![redir.clone(), redir.clone()],
        vec![PathBuf::from(r"C:\text.txt")],
        vec!["relative.glb".into()],
    ] {
        assert!(matches!(
            ticket.target(TAB, Aim::Selected, &paths, true),
            Target::None
        ));
    }
    assert!(matches!(
        ticket.target(OTHER, Aim::Selected, &[redir], true),
        Target::None
    ));
    assert!(q.release(Trigger::Space));
    assert!(!q.release(Trigger::Space));
}

#[test]
fn selection_and_hover_cannot_replace_one_another() {
    let mut q = idle();
    for trigger in [Trigger::Key(115), Trigger::Mouse(4), Trigger::Mouse(5)] {
        q.configure(Settings {
            binding: trigger,
            ..enabled()
        });
        let t = q.press(trigger, Context::Desktop, (-3, 6)).unwrap();
        let other = Aim::UnderPointer { x: 2, y: 6 };
        assert_eq!(t.aim, Aim::UnderPointer { x: -3, y: 6 });
        for aim in [other, Aim::Selected] {
            assert!(matches!(
                t.target(Context::Desktop, aim, &[r"C:\a.obj".into()], true),
                Target::None
            ));
        }
        let resolution = Resolution {
            ticket: t,
            target: Target::Model(key(0).model),
        };
        q.cache.put(key(0), Arc::from([0u8; 4]), false);
        assert!(matches!(
            q.resolved(resolution, Context::Desktop, View::default()),
            Some(Update::Image { cached: true, .. })
        ));
        assert!(!q.camera(0, 0, 100));
        assert!(q.release(trigger));
    }
}

#[test]
fn stale_resolution_and_late_frame_do_not_reopen_or_close_another_hold() {
    let mut q = idle();
    let first = down(&mut q);
    q.release(Trigger::Space);
    let next = down(&mut q);
    let stale = first.resolve(TAB, Aim::Selected, &[], true);
    assert!(q.resolved(stale, TAB, View::default()).is_none());
    assert_eq!(q.held.as_ref().unwrap().ticket, next);
    *q.ready.lock().unwrap() = Some(Frame {
        id: 1,
        bytes: 4,
        embedded: false,
        rgba: Err("ошибка прошлого просмотра"),
    });
    assert!(q.poll(TAB).is_none());
    assert!(q.context_changed(OTHER));
    assert!(!q.context_changed(TAB));
    assert!(
        q.resolved(
            next.resolve(TAB, Aim::Selected, &[], true),
            TAB,
            View::default()
        )
        .is_none()
    );
    assert!(q.preview.active_job().is_none());
}

#[test]
fn eviction_access_order_key_changes_and_disable() {
    let mut q = idle();
    assert_eq!(q.settings.size, Size::Normal);
    let len = (SIDE * SIDE * 4) as usize;
    for i in 0..16 {
        q.cache.put(key(i), vec![i as u8; len].into(), false);
    }
    assert_eq!(q.cache_bytes(), MAX_CACHE);
    assert!(q.cache.get(&key(0)).is_some());
    q.cache.put(key(16), vec![16; len].into(), false);
    assert_eq!(q.cache_bytes(), MAX_CACHE);
    assert!(q.cache.get(&key(1)).is_none());
    let first = key(0);
    for size in [
        Size::Small,
        Size::Medium,
        Size::Normal,
        Size::Large,
        Size::ExtraLarge,
    ] {
        let changed = Key {
            size,
            ..first.clone()
        };
        assert_eq!(q.cache.get(&changed).is_some(), size == Size::Normal);
    }
    let mut newer = first.clone();
    newer.view.light = 40;
    assert!(q.cache.get(&newer).is_none());
    newer = first.clone();
    newer.model.version.identity = Some((42, [2; 16]));
    assert!(q.cache.get(&newer).is_none());
    q.cache.put(newer, vec![2; len].into(), false);
    assert!(q.cache.get(&first).is_none());
    assert_eq!(q.cache_bytes(), MAX_CACHE);
    let mut weak = key(30);
    weak.model.version.identity = None;
    q.cache.put(weak.clone(), vec![1; len].into(), false);
    assert!(q.cache.get(&weak).is_none());
    let _ = down(&mut q);
    q.configure(Settings {
        thumbnails: false,
        ..enabled()
    });
    assert_eq!(q.cache_bytes(), 0);
    assert!(q.held.is_none());
    assert!(q.press(Trigger::Space, TAB, (0, 0)).is_none());
}

#[test]
#[ignore = "Требуется stalled_render.exe из qa/Check.ps1"]
fn release_during_hold_upload() {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()
        .unwrap();
    let worker = target.join("release/examples/stalled_render.exe");
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = target.join(format!("tmp/hold-stall-{nonce}.STL"));
    std::fs::write(&path, crate::DEMO).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut q = QuickPreview::new(worker, enabled(), move || {
        let _ = tx.send(());
    });
    let ticket = down(&mut q);
    let resolution = ticket.resolve(TAB, Aim::Selected, std::slice::from_ref(&path), true);
    assert!(matches!(
        q.resolved(resolution, TAB, View::default()),
        Some(Update::Waiting)
    ));
    let deadline = Instant::now() + Duration::from_secs(3);
    let job = loop {
        if let Some(job) = q.preview.active_job()
            && job
                .test_images()
                .unwrap()
                .iter()
                .filter(|s| *s == "stalled_render.exe")
                .count()
                == 2
        {
            break job;
        }
        assert!(Instant::now() < deadline, "Два процесса не запущены");
        thread::sleep(Duration::from_millis(10));
    };
    let start = Instant::now();
    assert!(q.release(Trigger::Space));
    while job.active_count().unwrap() > 0 {
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(10));
    }
    let elapsed = start.elapsed().as_millis();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    assert!(q.poll(TAB).is_none());
    assert_eq!(q.cache_bytes(), 0);
    drop(q);
    std::fs::remove_file(path).unwrap();
    println!("PASS hold release workers=2->0 elapsed_ms={elapsed} published=false cache_bytes=0");
}

#[test]
#[ignore = "Требуется Release wumo-render.exe из qa/Check.ps1"]
fn hold_worker_lifecycle() {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()
        .unwrap();
    let worker = target.join("release/wumo-render.exe");
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = target.join(format!("tmp/hold-{nonce}"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Образец.ObJ");
    let model = b"v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 1\nf 1 2 3\nf 1 2 4\nf 2 3 4\nf 1 3 4\n";
    let other = b"v 0 0 0\nv 2 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\nf 1 2 4\nf 2 3 4\nf 1 3 4\n";
    let (tx, rx) = mpsc::channel();
    let mut q = QuickPreview::new(worker, enabled(), move || {
        let _ = tx.send(());
    });
    let resolve = |t: Ticket| t.resolve(TAB, Aim::Selected, std::slice::from_ref(&file), true);
    let request = |q: &mut QuickPreview| {
        let t = down(q);
        q.resolved(resolve(t), TAB, View::default()).unwrap()
    };
    let wait = |q: &mut QuickPreview| {
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
            if let Some(update) = q.poll(TAB) {
                break update;
            }
        }
    };
    let image = |q: &mut QuickPreview| {
        let update = wait(q);
        let Update::Image {
            rgba,
            cached: false,
            ..
        } = update
        else {
            if let Update::Info(info) = update {
                panic!("Ошибка рендера — {}", info.reason)
            }
            panic!("Нет нового кадра")
        };
        rgba
    };
    let stopped = |job: &Job| {
        let end = Instant::now() + Duration::from_secs(4);
        while job.active_count().unwrap() > 0 {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(20));
        }
    };
    // Проверяем все пять типов до обычного запроса OBJ в том же контроллере.
    for ext in ["step", "stp", "iges", "igs", "fbx"] {
        for spelling in [ext.to_owned(), ext.to_ascii_uppercase()] {
            let path = dir.join(format!("Пример.{spelling}"));
            std::fs::write(&path, b"fixture").unwrap();
            let t = down(&mut q);
            let request = t.resolve(TAB, Aim::Selected, std::slice::from_ref(&path), true);
            let Some(Update::Info(info)) = q.resolved(request, TAB, View::default()) else {
                panic!("Нет сообщения о недоступном модуле F3D");
            };
            assert_eq!(
                info.reason,
                wumo_core::ipc::RenderError::F3dUnavailable.message()
            );
            assert_eq!(info.bytes, Some(7));
            assert_eq!(info.path, path);
            assert!(q.preview.active_job().is_none());
            assert_eq!(q.cache_bytes(), 0);
            q.release(Trigger::Space);
            std::fs::remove_file(path).unwrap();
        }
    }
    println!("PASS hold f3d_unavailable=10 active=0 cached_bytes=0");
    let t = down(&mut q);
    assert!(matches!(
        t.target(TAB, Aim::Selected, std::slice::from_ref(&dir), true),
        Target::None
    ));
    std::fs::write(&file, b"").unwrap();
    assert!(matches!(
        resolve(t).target,
        Target::Info(Details { bytes: Some(0), .. })
    ));
    std::fs::write(&file, model).unwrap();
    assert!(matches!(
        t.target(TAB, Aim::Selected, std::slice::from_ref(&file), false),
        Target::Info(_)
    ));
    let earlier = resolve(t);
    std::fs::write(&file, b"changed before the first read").unwrap();
    assert!(matches!(
        q.resolved(earlier, TAB, View::default()),
        Some(Update::Waiting)
    ));
    assert!(matches!(wait(&mut q), Update::Info(_)));
    assert_eq!(q.cache_bytes(), 0);
    q.release(Trigger::Space);
    std::fs::write(&file, model).unwrap();
    assert!(matches!(request(&mut q), Update::Waiting));
    let first = image(&mut q);
    let job = q.preview.active_job().unwrap();
    assert_eq!(
        job.test_images()
            .unwrap()
            .iter()
            .filter(|s| *s == "wumo-render.exe")
            .count(),
        1
    );
    assert!(q.camera(65, 105, 999));
    let changed = image(&mut q);
    assert!(first != changed);
    let view = q.held.as_ref().unwrap().view;
    assert_eq!((view.pitch, view.zoom), (90, 400));
    assert!(q.camera(35, 25, 100));
    assert!(image(&mut q) == first);
    assert_eq!(
        job.test_images()
            .unwrap()
            .iter()
            .filter(|s| *s == "wumo-render.exe")
            .count(),
        1
    );
    let idle_start = Instant::now();
    stopped(&job);
    assert!(idle_start.elapsed() >= Duration::from_millis(1700));
    let idle_ms = idle_start.elapsed().as_millis();
    assert!(q.camera(-5, 15, 0));
    assert_eq!(q.held.as_ref().unwrap().view.zoom, 35);
    assert!(image(&mut q) != first);
    let resumed = q.preview.active_job().unwrap();
    assert!(q.release(Trigger::Space));
    stopped(&resumed);
    let Update::Image {
        rgba, cached: true, ..
    } = request(&mut q)
    else {
        panic!("Нет попадания в кэш")
    };
    // Возврат к исходному ракурсу записывает новый, равный попиксельно кадр.
    assert!(rgba == first);
    assert!(q.preview.active_job().is_none());
    assert!(q.camera(40, 40, 90));
    assert!(image(&mut q) != first);
    let restarted = q.preview.active_job().unwrap();
    assert!(q.context_changed(OTHER));
    stopped(&restarted);
    // Быстрая перезапись того же объекта. Проверяем даже с прежним ключом,
    // независимо от точности часов конкретной файловой системы.
    let prior = q.cache.recent.front().unwrap().0.clone();
    std::fs::write(&file, other).unwrap();
    assert!(q.cache.get(&prior).is_none());
    assert!(matches!(request(&mut q), Update::Waiting));
    assert!(image(&mut q) != first);
    q.release(Trigger::Space);
    std::fs::rename(&file, dir.join("old.obj")).unwrap();
    std::fs::write(&file, model).unwrap();
    assert_eq!(model.len(), other.len());
    assert!(matches!(request(&mut q), Update::Waiting));
    assert!(image(&mut q) == first);
    assert_eq!(q.cache_bytes(), (SIDE * SIDE * 4) as usize);
    q.release(Trigger::Space);
    std::fs::write(&file, b"corrupt").unwrap();
    assert!(matches!(request(&mut q), Update::Waiting));
    assert!(matches!(wait(&mut q), Update::Info(_)));
    q.configure(Settings::default());
    assert_eq!(q.cache_bytes(), 0);
    drop(q);
    for path in [file, dir.join("old.obj")] {
        std::fs::remove_file(path).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
    println!(
        "PASS hold idle_ms={idle_ms} first_turn=same_job resumed=true cached=no_job switch=closed replacement=detected invalid=info"
    );
}
