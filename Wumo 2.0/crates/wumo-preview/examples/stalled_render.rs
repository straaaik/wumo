//! Только для qa/Check.ps1. Имитирует зависание обработчика с одним потомком.
#![forbid(unsafe_code)]
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::Duration;

fn main() -> io::Result<()> {
    if std::env::args_os().nth(1).is_some() {
        std::thread::sleep(Duration::from_secs(15));
        return Ok(());
    }
    // Порождаем второй процесс только после полного запроса с контрольной моделью.
    let mut input = io::stdin().lock();
    let mut header = [0; 52];
    input.read_exact(&mut header)?;
    let mut model = vec![0; wumo_preview::DEMO.len()];
    input.read_exact(&mut model)?;
    assert_eq!(model, wumo_preview::DEMO);
    Command::new(std::env::current_exe()?)
        .arg("--descendant")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?
        .wait()?;
    Ok(())
}
