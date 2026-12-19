//! Синтетическая запись из qa/Test-Wsc1Layout.ps1 или qa/Test-LegacyJournal.ps1.
//! Вариант с DPAPI запускается отдельно и только на стенде.
use std::io::{self, Read, Write};
use wumo_clipboard::wsc1::{Entry, Format, Kind, protected_blocks, wrap_protected};
use wumo_win::dpapi;

fn main() -> io::Result<()> {
    let protected = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--isolated-dpapi") => true,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let mut buffer = Vec::new();
    io::stdin().lock().take(16385).read_to_end(&mut buffer)?;
    assert!(buffer.len() <= 16384);
    if protected {
        let blocks = protected_blocks(&buffer).expect("Оболочка WSC1");
        assert_eq!(blocks.len(), 1);
        buffer = dpapi::unprotect(blocks[0])?;
    }
    let mut record = Entry::parse(&buffer).expect("Структура BinaryWriter");
    assert!(record.kind == Kind::Files);
    assert!(record.time_binary == 0x48de000000000123 && record.copies == 7);
    assert!(record.key == "key" && record.label == "Ж".repeat(64));
    assert!(record.preview == "Пример 🧩" && record.incomplete);
    assert!(record.paths == [r"C:\Макет\деталь.stl", r"C:\Макет\сборка.stl"]);
    assert!(record.parts.len() == 2 && record.image == Some(0));
    let image = &record.parts[0];
    assert!(image.format == Format::Standard(17) && image.index == -1 && !image.stream);
    assert!(image.data == [0, 1, 2, 255]);
    let stream = &record.parts[1];
    assert!(stream.format == Format::Named("FileContents") && stream.index == 2 && stream.stream);
    assert!(stream.data == [255, 0, 254]);
    assert!(record.to_plain_bytes().unwrap() == buffer);
    // В обратную сторону меняем поля разной длины, чтобы исключить простое эхо.
    record.copies += 1;
    record.preview = "Копия 🧩";
    record.paths.reverse();
    record.parts[1].index = 3;
    let mut output = record.to_plain_bytes().unwrap();
    if protected {
        let cipher = dpapi::protect(&output)?;
        io::stdout()
            .lock()
            .write_all(&wrap_protected(&[&cipher]).unwrap())?;
    } else {
        io::stdout().lock().write_all(&output)?;
    }
    output.fill(0);
    buffer.fill(0);
    Ok(())
}
