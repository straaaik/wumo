//! Приёмник для изолированного теста MIG-03. Никогда не открывает окно,
//! не запускает резидент, не читает профиль и не перенаправляет на другой EXE.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), windows_subsystem = "windows")]
use std::{env, ffi::OsString, fs::File, process::ExitCode};

fn action(args: &[OsString]) -> Option<&'static str> {
    match args {
        [] => Some("OpenSettings"),
        [value] if value == "--startup" => Some("Background"),
        [value] if value == "--restart" => Some("Restart"),
        _ => None,
    }
}

fn main() -> ExitCode {
    let Some(name) = action(&env::args_os().skip(1).collect::<Vec<_>>()) else {
        return ExitCode::FAILURE;
    };
    let Ok(nonce) = env::var("WUMO_M1_PROBE") else {
        return ExitCode::FAILURE;
    };
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return ExitCode::FAILURE;
    }
    let Ok(exe) = env::current_exe() else {
        return ExitCode::FAILURE;
    };
    // Только новый пустой маркер в папке пробной сборки.
    let path = exe.with_file_name(format!("probe-{nonce}-{name}.ok"));
    if File::create_new(path).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[test]
fn legacy_arguments_are_exact() {
    assert_eq!(action(&[]), Some("OpenSettings"));
    assert_eq!(action(&["--startup".into()]), Some("Background"));
    assert_eq!(action(&["--restart".into()]), Some("Restart"));
    assert_eq!(action(&["--restart".into(), "extra".into()]), None);
    assert_eq!(action(&["--unknown".into()]), None);
}
