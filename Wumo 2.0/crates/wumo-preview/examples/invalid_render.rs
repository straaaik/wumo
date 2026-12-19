//! Изолированный негативный тест протокола. Работает только с контрольным STL.
//! Тест выбирает вид ошибки через поле цвета, аргументы процесса не нужны.
#![forbid(unsafe_code)]
use std::io::{self, Read, Write};
use wumo_core::ipc::{CONFIRM, CONFIRMED, OPEN, header};
use wumo_preview::{DEMO, SIDE};

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut request = [0; 52];
    input.read_exact(&mut request)?;
    let id = u32::from_le_bytes(request[8..12].try_into().unwrap());
    assert_eq!(request[..12], header(40 + DEMO.len() as u32, OPEN, id));
    let case = u32::from_le_bytes(request[44..48].try_into().unwrap());
    let mut model = vec![0; DEMO.len()];
    input.read_exact(&mut model)?;
    assert_eq!(model, DEMO);
    const BYTES: u32 = SIDE * SIDE * 4;
    let mut fields = [
        24 + BYTES,
        0x80000001,
        id,
        0,
        SIDE,
        SIDE,
        SIDE * 4,
        1,
        BYTES,
    ];
    match case {
        1 => fields[1] = 0x80000002,
        2 => fields[2] = id.wrapping_add(1),
        3 => fields[0] += 1,
        4 => fields[6] = u32::MAX,
        5..=10 => (),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    for value in fields {
        output.write_all(&value.to_le_bytes())?;
    }
    output.flush()?;
    if case <= 4 {
        return Ok(());
    }
    let mut pixels = vec![255; BYTES as usize];
    if case == 10 {
        pixels[3] = 128;
        output.write_all(&pixels)?;
        return output.flush();
    }
    if case == 5 {
        output.write_all(&pixels[..pixels.len() - 1])?;
        return output.flush();
    }
    output.write_all(&pixels)?;
    output.flush()?;
    let mut request = [0; 12];
    input.read_exact(&mut request)?;
    assert_eq!(request, header(0, CONFIRM, id));
    let mut answer = header(0, CONFIRMED, id);
    match case {
        6 => output.write_all(&[0x5a])?,
        7 => answer[8] ^= 0x40,
        8 => return output.write_all(&answer[..11]),
        9 => {
            std::thread::sleep(std::time::Duration::from_millis(30));
            output.write_all(&[0; 12])?;
        }
        _ => unreachable!(),
    }
    output.write_all(&answer)?;
    output.flush()
}
