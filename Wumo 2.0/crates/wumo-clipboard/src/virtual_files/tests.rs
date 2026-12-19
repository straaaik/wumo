use super::*;
use crate::wsc1::{Entry, Kind};
use std::io::{self, Cursor};

fn group(n: usize, encoding: Encoding) -> Vec<u8> {
    let width = encoding.width();
    let mut bytes = vec![0; 4 + n * width];
    bytes[..4].copy_from_slice(&(n as u32).to_le_bytes());
    for (i, d) in bytes[4..].chunks_exact_mut(width).enumerate() {
        d[PREFIX] = b'A' + (i % 26) as u8;
    }
    bytes
}

#[test]
fn filters_missing_file_keeps_directory_and_renumbers_for_wsc1() {
    for encoding in [Encoding::Unicode, Encoding::Ansi] {
        let w = encoding.width();
        let mut data = group(4, encoding);
        data[4 + w] = FLAG_ATTRIBUTES as u8;
        data[4 + w + 36] = DIRECTORY as u8;
        let mut requests = Vec::new();
        let capture = Group::capture(&data, encoding, usize::MAX, |index, medium| {
            requests.push((index, medium));
            match (index, medium) {
                (0, Medium::Stream) => Some(Cursor::new(&b"Wumo"[..])),
                (3, Medium::Global) => Some(Cursor::new(&b"2"[..])),
                _ => None,
            }
        })
        .unwrap();
        assert_eq!(
            requests,
            [
                (0, Medium::Stream),
                (2, Medium::Stream),
                (2, Medium::Global),
                (3, Medium::Stream),
                (3, Medium::Global)
            ]
        );
        assert!(capture.incomplete());
        let entry = Entry {
            kind: Kind::Files,
            time_binary: 0x48de000000000123,
            copies: 1,
            key: "file",
            label: "файлы",
            preview: "",
            incomplete: capture.incomplete(),
            paths: vec![],
            image: None,
            parts: capture.parts().collect(),
        };
        let raw = entry.to_plain_bytes().unwrap();
        let restored = Entry::parse(&raw).unwrap();
        assert!(entry == restored);
        let parts = restored.parts;
        assert_eq!(parts.len(), 3);
        assert_eq!(word(parts[0].data), 3);
        assert_eq!(parts[0].data[4 + 2 * w + PREFIX], b'D');
        assert!(parts[1].index == 0 && parts[1].stream && parts[1].data == b"Wumo");
        assert!(parts[2].index == 2 && !parts[2].stream && parts[2].data == b"2");
    }
}

#[test]
fn rejects_bad_descriptors_before_contacting_the_provider() {
    let enc = Encoding::Unicode;
    let good = group(1, enc);
    let no_read = |_, _| -> Option<io::Empty> { panic!() };
    for n in 0..good.len() {
        assert!(matches!(
            Group::capture(&good[..n], enc, usize::MAX, no_read),
            Err(Error::Descriptor)
        ));
    }
    for n in [0, 1025] {
        assert!(matches!(
            Group::capture(&group(n, enc), enc, usize::MAX, no_read),
            Err(Error::Descriptor)
        ));
    }
    assert!(matches!(
        Group::capture(&good, enc, good.len() - 1, no_read),
        Err(Error::Limit)
    ));
    let mut large = good;
    large[4] = FLAG_SIZE as u8;
    large[4 + 64] = 1;
    assert!(matches!(
        Group::capture(&large, enc, usize::MAX, no_read),
        Err(Error::NoFiles)
    ));
    let mut count = 0;
    let files = Group::capture(&group(1024, enc), enc, usize::MAX, |_, _| {
        count += 1;
        Some(io::empty())
    })
    .unwrap();
    assert_eq!(count, 1024);
    assert_eq!(files.parts().count(), 1025);
}

#[test]
fn single_file_default_index_and_declared_lengths() {
    let enc = Encoding::Unicode;
    let mut data = group(1, enc);
    data[4] = FLAG_SIZE as u8;
    data[4 + 68] = 3;
    let mut attempts = Vec::new();
    let capture = Group::capture(&data, enc, data.len() + 3, |i, m| {
        attempts.push((i, m));
        match (i, m) {
            (0, Medium::Stream) => Some(&b"xy"[..]),
            (-1, Medium::Stream) => Some(&b"long"[..]),
            (-1, Medium::Global) => Some(&b"abc\0\0"[..]),
            _ => None,
        }
    })
    .unwrap();
    assert_eq!(
        attempts,
        [
            (0, Medium::Stream),
            (0, Medium::Global),
            (-1, Medium::Stream),
            (-1, Medium::Global)
        ]
    );
    let part = capture.parts().nth(1).unwrap();
    assert!(!part.stream && part.index == 0 && part.data == b"abc");
    assert!(!capture.incomplete());
}

struct Broken(bool);
impl Read for Broken {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if self.0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.0 = true;
        data[0] = 42;
        Ok(1)
    }
}

#[test]
fn failed_stream_does_not_publish_prefix_and_total_budget_is_bounded() {
    let enc = Encoding::Ansi;
    let data = group(2, enc);
    let failed = Group::capture(&data, enc, usize::MAX, |_, _| Some(Broken(false)));
    assert!(matches!(failed, Err(Error::NoFiles)));
    for (room, total) in [(3, 1), (4, 2), (5, 2)] {
        let group = Group::capture(&data, enc, data.len() + room, |_, _| Some(&b"12"[..])).unwrap();
        assert_eq!(group.parts().count(), 1 + total);
        assert_eq!(group.incomplete(), total == 1);
    }
    let mut endless = io::repeat(0);
    assert!(
        read_part(&mut endless, Medium::Stream, None, 65536)
            .unwrap()
            .is_none()
    );
}
