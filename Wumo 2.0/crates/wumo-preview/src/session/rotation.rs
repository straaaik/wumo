//! Один процесс на модель. Измеряем до подтверждённого RGBA, без UI и кэша картинок.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use wumo_win::metrics::Meter;

struct Input {
    count: usize,
    model: Source,
    expected: Vec<u8>,
}

struct Probe<'a> {
    input: &'a Input,
    run: i32,
    session: Session,
    meter: Meter,
    reads: Arc<AtomicUsize>,
    last: Option<Instant>,
    previous: Vec<u8>,
    cpu: u64,
    id: u32,
    log: &'a mut io::BufWriter<File>,
}

impl Probe<'_> {
    fn frame(&mut self, phase: &str, yaw: i32, created: Option<Instant>) -> Instant {
        self.id += 1;
        let view = View {
            yaw,
            pitch: 90,
            light: 0,
            ..View::default()
        };
        // После открытия подставляем другой источник со счётчиком. Повторная
        // передача даже части данных обнаруживается отдельно от сравнения RGBA.
        let sentinel = Source::Metered(self.reads.clone());
        let source = if created.is_some() {
            &self.input.model
        } else {
            &sentinel
        };
        self.session.timing = Some(stages::Timing::default());
        let start = Instant::now();
        let pixels = self.session.render(source, self.id, view);
        let done = Instant::now();
        let cpu = self.meter.cpu_us().unwrap();
        let (private, working) = self.meter.memory().unwrap();
        let peak = self.session.job.peak_bytes().unwrap();
        let timing = self.session.timing.take().unwrap();
        let [read, parse, draw] = timing.worker;
        let again = self.reads.load(Ordering::SeqCst);
        let status = match &pixels {
            Err("Время рендера истекло") => "timeout",
            Err(_) => "error",
            Ok(_) if again != 0 || (created.is_none() && !(read + parse).is_zero()) => "reopened",
            Ok(_) if draw.is_zero() => "missing_timing",
            Ok(p) if yaw == 0 && p != &self.input.expected => "reference",
            Ok(p)
                if p.len() != PIXELS as usize
                    || p[3] != 0
                    || p[4 * (256 * 512 + 256) + 3] != 0
                    || p[4 * (256 * 512 + 125) + 3] != 255 =>
            {
                "pixels"
            }
            Ok(p) if *p == self.previous && phase != "return" => "duplicate",
            Ok(_) => "ok",
        };
        let begin = created.unwrap_or(start);
        let interval = done - self.last.unwrap_or(begin);
        write!(
            self.log,
            "{},{},{},{phase},{yaw},{status}",
            self.input.count, self.run, self.id
        )
        .unwrap();
        for duration in [
            done - begin,
            interval,
            start - begin,
            timing.send,
            timing.receive,
            timing.confirm,
            read,
            parse,
            draw,
        ] {
            write!(self.log, ",{}", duration.as_micros()).unwrap();
        }
        writeln!(
            self.log,
            ",{},{cpu},{private},{working},{peak},{again}",
            cpu - self.cpu
        )
        .unwrap();
        if status != "ok" {
            self.log.flush().unwrap();
            panic!(
                "{} {} {phase} {yaw}: {status} {:?}",
                self.input.count,
                self.run,
                pixels.err()
            );
        }
        self.cpu = cpu;
        self.previous = pixels.unwrap();
        self.last = Some(done);
        done
    }
}

fn trial(input: &Input, run: i32, worker: &std::path::Path, log: &mut io::BufWriter<File>) {
    let created = Instant::now();
    let job = Job::new().unwrap();
    let session = Session::new(worker, job.clone()).unwrap();
    let mut probe = Probe {
        input,
        run,
        meter: session.child.meter().unwrap(),
        session,
        log,
        reads: Arc::default(),
        previous: Vec::new(),
        last: None,
        cpu: 0,
        id: 0,
    };
    probe.frame("open", 0, Some(created));
    if run == 31 {
        probe.frame("warm", 1, None);
        let start = probe.frame("warm", 2, None);
        let mut count = 0;
        loop {
            let at = probe.frame("motion", (count + 3) % 360, None);
            count += 1;
            if at - start >= Duration::from_secs(10) && count >= 30 {
                break;
            }
        }
        println!("PASS ring={} motion={count} reload=0", input.count);
    } else {
        probe.frame("turn", 10, None);
    }
    probe.frame("return", 0, None);
    drop(probe);
    let deadline = Instant::now() + Duration::from_secs(2);
    while job.active_count().unwrap() != 0 {
        assert!(Instant::now() < deadline, "Не завершился процесс рендера");
        thread::sleep(Duration::from_millis(5));
    }
    log.flush().unwrap();
}

#[test]
#[ignore = "Только через qa/Measure-ThumbnailJobs.ps1 -Rotation"]
fn rotation_resources() {
    let path = |key| PathBuf::from(std::env::var_os(key).unwrap());
    let worker = path("WUMO_QA_WORKER");
    let fixtures = path("WUMO_QA_MODELS");
    let frames = path("WUMO_QA_REFERENCE");
    let output = path("WUMO_QA_OUT").join("rotation.csv");
    let mut log = io::BufWriter::new(File::create_new(output).unwrap());
    writeln!(log,"model,run,id,phase,yaw,status,total_us,interval_us,setup_us,send_us,receive_us,confirm_us,read_us,parse_us,draw_us,cpu_us,cpu_total_us,private_bytes,working_bytes,peak_job_bytes,repeat_bytes").unwrap();
    let inputs = [(165904, "ring.stl"), (1394400, "cancel.stl")].map(|(count, file)| Input {
        count,
        model: Source::Path(fixtures.join(file)),
        expected: pressure::reference(&frames.join(format!("ring-{count}.png"))),
    });
    for run in -2i32..=31 {
        let first = run.rem_euclid(2) as usize;
        for i in [first, 1 - first] {
            trial(&inputs[i], run, &worker, &mut log);
        }
    }
    println!("PASS sessions=68 returns=68 active=0");
}
