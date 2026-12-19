use super::*;

fn entry() -> Entry<'static> {
    Entry {
        kind: Kind::Files,
        time_binary: -8583947612854775808,
        copies: 4,
        key: "key",
        label: "Иван ⚙",
        preview: "https://example.test/",
        incomplete: true,
        paths: vec![r"C:\пример\путь.stl"],
        image: Some(0),
        parts: vec![
            Part {
                format: Format::Standard(17),
                index: -1,
                stream: false,
                data: &[1, 2, 3],
            },
            Part {
                format: Format::Named("FileContents"),
                index: 23,
                stream: true,
                data: &[0, 255, 1, 3],
            },
        ],
    }
}

#[test]
fn round_trip_and_all_truncated_prefixes() {
    for kind in [Kind::Text, Kind::Image, Kind::Files, Kind::Other] {
        let source = Entry { kind, ..entry() };
        let mut raw = source.to_plain_bytes().unwrap();
        assert!(Entry::parse(&raw).unwrap() == source);
        for at in 0..raw.len() {
            assert!(Entry::parse(&raw[..at]).is_err());
        }
        raw.push(0);
        assert!(matches!(Entry::parse(&raw), Err(Error::Trailing)));
    }
}

#[test]
fn binary_writer_counts_utf8_bytes_and_rejects_bad_lengths() {
    for n in [0, 1, 127, 128, 16383, 16384, 2_097_152] {
        let s = "a".repeat(n);
        let mut out = Output(Vec::new());
        out.string(&s).unwrap();
        let mut input = Input::new(&out.0).unwrap();
        assert_eq!(input.string().unwrap(), s);
        input.finish().unwrap();
    }
    let mut out = Output(Vec::new());
    out.string(&"Ж".repeat(64)).unwrap();
    assert_eq!(&out.0[..2], &[0x80, 1]);
    for data in [
        &[0xff, 255, 255, 255, 8][..],
        &[0x80, 0],
        &[2, 0],
        &[1, 0xff],
        &[0x80],
    ] {
        assert!(Input::new(data).unwrap().string().is_err());
    }
}

#[test]
fn validates_fields_and_numbers_before_copying() {
    let source = Entry {
        paths: vec![],
        image: None,
        key: "",
        label: "",
        preview: "",
        ..entry()
    };
    let original = source.to_plain_bytes().unwrap();
    for (offset, number) in [
        (0, 3i32),
        (20, -1),
        (20, i32::MAX),
        (20, 5000),
        (24, 1201),
        (28, 2),
        (28, -2),
        (33, 0),
        (33, 0xc000),
        (42, ITEM_LIMIT as i32 + 1),
    ] {
        let mut bytes = original.clone();
        bytes[offset..offset + 4].copy_from_slice(&number.to_le_bytes());
        assert!(Entry::parse(&bytes).is_err(), "offset={offset}");
    }
    let mut bytes = original;
    bytes[12..16].fill(0);
    assert_eq!(Entry::parse(&bytes).unwrap().copies, 1);
    bytes[19] = 2;
    assert!(matches!(Entry::parse(&bytes), Err(Error::Invalid)));
    let mut invalid = entry();
    invalid.parts[0].format = Format::Named("abc\0def");
    assert!(invalid.to_plain_bytes().is_err());
}

#[test]
fn protected_envelope_rejects_oversize_truncated_and_trailing() {
    let blocks = [&[1, 2, 3][..]; 30];
    let mut data = wrap_protected(&blocks).unwrap();
    assert_eq!(protected_blocks(&data).unwrap(), blocks);
    for at in 0..data.len() {
        assert!(protected_blocks(&data[..at]).is_err());
    }
    data.push(0);
    assert_eq!(protected_blocks(&data), Err(Error::Trailing));
    data.pop();
    data[8..12].copy_from_slice(&(FILE_LIMIT as i32 + 1).to_le_bytes());
    assert_eq!(protected_blocks(&data), Err(Error::Limit));
    data[4..8].copy_from_slice(&31i32.to_le_bytes());
    assert_eq!(protected_blocks(&data), Err(Error::Limit));
    data[0] = 0;
    assert_eq!(protected_blocks(&data), Err(Error::Invalid));
    assert_eq!(wrap_protected(&[&[]]), Err(Error::Invalid));
    assert_eq!(wrap_protected(&[&[1][..]; 31]), Err(Error::Limit));
}
