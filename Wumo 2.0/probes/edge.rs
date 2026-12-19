//! Одинаковая последовательность для обоих кандидатов. Указатель синтетический.
//! Физические границы окна и фокус проверяются в Windows.
use std::{io, time::Instant};
use wumo_preview::shelf::{Dock, EDGES, HOVER, LEAVE, by_title};

pub fn enabled() -> bool {
    std::env::var_os("WUMO_EDGE_PROBE").is_some()
}

#[derive(Default)]
enum Stage {
    #[default]
    Start,
    Strip,
    Hover(Instant),
    Open(Instant),
    Away(Instant),
    Closed,
}

#[derive(Default)]
pub struct Cycle {
    dock: Option<Dock>,
    index: usize,
    stage: Stage,
}

impl Cycle {
    pub fn tick(
        &mut self,
        mut draw: impl FnMut(bool, bool),
        mut snapshot: impl FnMut(String) -> io::Result<()>,
    ) -> io::Result<bool> {
        let edge = EDGES[self.index];
        let now = Instant::now();
        if matches!(self.stage, Stage::Start) {
            let hwnd = by_title(&crate::passive::title())?;
            let dock = Dock::new(hwnd, hwnd, edge)?;
            draw(edge.vertical(), false);
            dock.place()?;
            self.dock = Some(dock);
            self.stage = Stage::Strip;
            return Ok(false);
        }
        let dock = self.dock.as_mut().unwrap();
        let bounds = dock.check()?;
        match self.stage {
            Stage::Start => unreachable!(),
            Stage::Strip => {
                snapshot(format!("{edge:?}-strip"))?;
                dock.observe(now, Some(bounds.center()));
                self.stage = Stage::Hover(now);
            }
            Stage::Hover(start) => {
                dock.observe(now, Some(bounds.center()));
                if dock.hover.open() {
                    if now.duration_since(start) < HOVER {
                        return Err(io::Error::other("Раннее раскрытие"));
                    }
                    draw(edge.vertical(), true);
                    dock.place()?;
                    self.stage = Stage::Open(now);
                }
            }
            Stage::Open(start) => {
                if now.duration_since(start).as_millis() >= 250 {
                    snapshot(format!("{edge:?}-panel"))?;
                    println!("EDGE {edge:?} open={}x{}", bounds.w, bounds.h);
                    dock.observe(now, None);
                    self.stage = Stage::Away(now);
                }
            }
            Stage::Away(start) => {
                dock.observe(now, None);
                if !dock.hover.open() {
                    if now.duration_since(start) < LEAVE {
                        return Err(io::Error::other("Раннее сворачивание"));
                    }
                    draw(edge.vertical(), false);
                    dock.place()?;
                    self.stage = Stage::Closed;
                }
            }
            Stage::Closed => {
                println!("FOLD {edge:?} strip={}x{}", bounds.w, bounds.h);
                self.index += 1;
                self.stage = Stage::Start;
                return Ok(self.index == EDGES.len());
            }
        }
        Ok(false)
    }
}
