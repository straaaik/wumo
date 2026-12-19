//! Измерение синхронного запроса к процессу, без окна и очереди UI.
use super::*;
use wumo_core::ipc::{CONFIRM_TIMED, CONFIRMED_TIMED};

#[derive(Default)]
pub(super) struct Timing {
    pub(super) baseline: bool,
    pub(super) send: Duration,
    pub(super) receive: Duration,
    pub(super) confirm: Duration,
    pub(super) worker: [Duration; 3],
}
pub(super) fn baseline_copy(
    mut input: impl Read,
    out: &mut impl Write,
    bytes: u32,
) -> io::Result<bool> {
    let expected = u64::from(bytes);
    if io::copy(&mut input.by_ref().take(expected), out)? != expected {
        return Ok(false);
    }
    Ok(io::copy(&mut input.take(1), &mut io::sink())? == 0)
}

impl Timing {
    pub(super) fn confirm(
        &mut self,
        child: &mut Worker,
        id: u32,
        start: Instant,
        sent: Instant,
    ) -> io::Result<()> {
        let read = Instant::now();
        self.send = sent - start;
        self.receive = read - sent;
        child.input.write_all(&header(0, CONFIRM_TIMED, id))?;
        child.input.flush()?;
        let mut reply = [0; 12];
        child.output.read_exact(&mut reply)?;
        if reply != header(24, CONFIRMED_TIMED, id) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        for field in &mut self.worker {
            let mut bytes = [0; 8];
            child.output.read_exact(&mut bytes)?;
            *field = Duration::from_nanos(u64::from_le_bytes(bytes));
        }
        self.confirm = read.elapsed();
        Ok(())
    }
}

#[test]
#[ignore = "Используйте qa/Measure-Stages.ps1 после сравнения с эталоном"]
fn stages_for_ring() {
    let path = PathBuf::from(std::env::var_os("WUMO_QA_RING").unwrap());
    let worker = PathBuf::from(std::env::var_os("WUMO_QA_WORKER").unwrap());
    let csv = PathBuf::from(std::env::var_os("WUMO_QA_STAGES").unwrap());
    let mut file = File::create_new(csv).unwrap();
    writeln!(file,"run,action,result,total_ms,spawn_ms,send_ms,receive_ms,confirm_ms,read_worker_ms,parse_worker_ms,draw_worker_ms,peak_job_bytes").unwrap();
    let source = Source::Path(path);
    let mut failures = 0;
    for run in -3..=30 {
        let create = Instant::now();
        let mut session = match Job::new()
            .map_err(|_| "Job")
            .and_then(|job| Session::new(&worker, job))
        {
            Ok(session) => session,
            Err(_) => {
                failures += 1;
                writeln!(
                    file,
                    "{run},open,spawn_error,{:.5},,,,,,,,",
                    create.elapsed().as_secs_f64() * 1000.
                )
                .unwrap();
                continue;
            }
        };
        let spawn = create.elapsed();
        let mut initial = None;
        for (id, action, yaw) in [(1, "open", 0), (2, "turn", 10)] {
            let view = View {
                yaw,
                pitch: 90,
                light: 65,
                ..View::default()
            };
            session.timing = Some(Timing {
                baseline: std::env::var_os("WUMO_QA_BASELINE").is_some(),
                ..Timing::default()
            });
            let start = if id == 1 { create } else { Instant::now() };
            let result = session.render(&source, id, view);
            let total = start.elapsed();
            let timing = session.timing.take().unwrap();
            let [read, parse, draw] = timing.worker;
            let peak = session.job.peak_bytes().unwrap();
            let ok = result.as_ref().is_ok_and(|p| {
                p.len() == PIXELS as usize
                    && p[3] == 0
                    && p[4 * (256 * 512 + 256) + 3] == 0
                    && p[4 * (256 * 512 + 125) + 3] == 255
                    && draw > Duration::ZERO
                    && if let Some(first) = &initial {
                        p != first && read == Duration::ZERO && parse == Duration::ZERO
                    } else {
                        read > Duration::ZERO && parse > Duration::ZERO
                    }
            });
            let status = if ok { "ok" } else { "failed" };
            write!(file, "{run},{action},{status}").unwrap();
            for duration in [
                total,
                if id == 1 { spawn } else { Duration::ZERO },
                timing.send,
                timing.receive,
                timing.confirm,
                read,
                parse,
                draw,
            ] {
                write!(file, ",{:.5}", duration.as_secs_f64() * 1000.).unwrap();
            }
            writeln!(file, ",{peak}").unwrap();
            if !ok {
                failures += 1;
                break;
            }
            initial = result.ok();
        }
    }
    assert_eq!(failures, 0);
    println!("PASS ring-165904 light=65 open=34 turn=34");
}
