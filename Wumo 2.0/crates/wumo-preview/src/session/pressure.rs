//! Измеряем только новые процессы рендера на проверенной синтетике M0.
use super::*;
use std::{path::Path, sync::Barrier};
use wumo_win::metrics::Meter;

struct Input<'a> {
    worker: &'a Path,
    source: PathBuf,
    expected: Vec<u8>,
}

#[derive(Default)]
struct Row {
    status: &'static str,
    total: Duration,
    spawn: Duration,
    cpu_us: u64,
    peak: usize,
    stages: [Duration; 3],
}

#[derive(Default)]
struct Group {
    private: usize,
    working: usize,
    active: usize,
    samples: usize,
    errors: usize,
}

impl Input<'_> {
    fn render(&self, slot: &Mutex<Option<Meter>>, row: &mut Row) -> Result<(), &'static str> {
        let start = Instant::now();
        let mut session =
            Session::new(self.worker, Job::new().map_err(|_| "job")?).map_err(|_| "spawn")?;
        row.spawn = start.elapsed();
        *slot.lock().unwrap() = Some(session.child.meter().map_err(|_| "meter")?);
        session.timing = Some(stages::Timing::default());
        let view = View {
            yaw: 0,
            pitch: 90,
            light: 0,
            ..View::default()
        };
        let result = session.render(&Source::Path(self.source.clone()), 1, view);
        row.total = start.elapsed();
        let meter = slot.lock().unwrap().take().unwrap();
        row.cpu_us = meter.cpu_us().map_err(|_| "cpu")?;
        row.peak = session.job.peak_bytes().map_err(|_| "peak")?;
        row.stages = session.timing.take().unwrap().worker;
        let pixels = result.map_err(|reason| {
            if reason == "Время рендера истекло" {
                "timeout"
            } else {
                "render"
            }
        })?;
        if pixels != self.expected {
            return Err("pixels");
        }
        Ok(())
    }

    fn group(&self, width: usize) -> (Vec<Row>, Group) {
        // Каждая запись защищена отдельно. Выборка не задерживает передачу модели.
        let slots: Vec<Mutex<Option<Meter>>> = (0..width).map(|_| Mutex::new(None)).collect();
        let start = Barrier::new(width);
        let mut group = Group::default();
        let rows = thread::scope(|scope| {
            let jobs: Vec<_> = slots
                .iter()
                .map(|slot| {
                    scope.spawn(|| {
                        start.wait();
                        let mut row = Row::default();
                        row.status = self.render(slot, &mut row).err().unwrap_or("ok");
                        row
                    })
                })
                .collect();
            while jobs.iter().any(|j| !j.is_finished()) {
                let (mut private, mut working, mut active) = (0, 0, 0);
                for slot in &slots {
                    if let Some(meter) = slot.lock().unwrap().as_ref() {
                        match meter.memory() {
                            Ok((p, w)) => {
                                active += 1;
                                private += p;
                                working += w;
                            }
                            Err(_) => group.errors += 1,
                        }
                    }
                }
                if active != 0 {
                    group.samples += 1;
                    group.private = group.private.max(private);
                    group.working = group.working.max(working);
                    group.active = group.active.max(active);
                }
                thread::sleep(Duration::from_millis(2));
            }
            jobs.into_iter().map(|job| job.join().unwrap()).collect()
        });
        (rows, group)
    }
}

pub(super) fn reference(path: &Path) -> Vec<u8> {
    let decoder = png::Decoder::new(io::BufReader::new(File::open(path).unwrap()));
    let mut image = decoder.read_info().unwrap();
    let mut data = vec![0; PIXELS as usize];
    let frame = image.next_frame(&mut data).unwrap();
    image.finish().unwrap();
    assert_eq!(
        (frame.width, frame.height, frame.color_type),
        (SIDE, SIDE, png::ColorType::Rgba)
    );
    let alpha = |x: usize, y: usize| data[(512 * y + x) * 4 + 3];
    assert_eq!(
        [
            alpha(0, 0),
            alpha(125, 256),
            alpha(256, 256),
            alpha(380, 256)
        ],
        [0, 255, 0, 255]
    );
    data
}

#[test]
#[ignore = "Только через qa/Measure-ThumbnailJobs.ps1 с проверенным рендером"]
fn independent_thumbnail_jobs() {
    let path = |key| PathBuf::from(std::env::var_os(key).unwrap());
    let worker = path("WUMO_QA_WORKER");
    let fixtures = path("WUMO_QA_MODELS");
    let frames = path("WUMO_QA_REFERENCE");
    let root = path("WUMO_QA_OUT");
    let mut csv = File::create_new(root.join("workers.csv")).unwrap();
    let mut groups = File::create_new(root.join("groups.csv")).unwrap();
    writeln!(csv,"model,width,run,job,status,total_us,spawn_us,read_us,parse_us,draw_us,cpu_us,peak_job_bytes").unwrap();
    writeln!(groups,"model,width,run,failed,slowest_us,cpu_us,private_bytes,working_bytes,peak_sum_bytes,active,samples,sample_errors").unwrap();
    let mut failures = 0;
    for (model, name) in [(165904, "ring.stl"), (1394400, "cancel.stl")] {
        let input = Input {
            worker: &worker,
            source: fixtures.join(name),
            expected: reference(&frames.join(format!("ring-{model}.png"))),
        };
        // Инвертируем порядок нагрузки и меняем начальную ширину по кругу.
        for run in -2i32..=30 {
            let mut widths = [1, 2, 4];
            widths.rotate_left(run.rem_euclid(3) as usize);
            if run % 2 == 0 {
                widths.reverse();
            }
            for width in widths {
                let (rows, g) = input.group(width);
                let mut slowest = 0;
                let mut cpu = 0;
                let mut peak = 0;
                let mut failed = 0;
                for (i, row) in rows.iter().enumerate() {
                    let [read, parse, draw] = row.stages.map(|t| t.as_micros());
                    let total = row.total.as_micros();
                    slowest = slowest.max(total);
                    cpu += row.cpu_us;
                    peak += row.peak;
                    failed += usize::from(row.status != "ok");
                    writeln!(
                        csv,
                        "{model},{width},{run},{i},{},{total},{},{read},{parse},{draw},{},{}",
                        row.status,
                        row.spawn.as_micros(),
                        row.cpu_us,
                        row.peak
                    )
                    .unwrap();
                }
                writeln!(
                    groups,
                    "{model},{width},{run},{failed},{slowest},{cpu},{},{},{peak},{},{},{}",
                    g.private, g.working, g.active, g.samples, g.errors
                )
                .unwrap();
                failures += failed + g.errors + usize::from(g.samples == 0);
                assert!(
                    run > 0 || failures == 0,
                    "Проверить разогрев и эталонный кадр"
                );
            }
        }
        println!("PASS sample={model} widths=1,2,4 warmup=3 runs=30 failures={failures}");
    }
    assert_eq!(failures, 0);
}
