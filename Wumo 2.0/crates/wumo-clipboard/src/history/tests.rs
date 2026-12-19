use super::journal::{Batch, Change, Failure, Save};
use super::*;
use crate::wsc1::Part;
use crate::wsc1::{protected_blocks, wrap_protected};

const UTC: i64 = 0x48de000000000000;
const ALLOW: Policy = Policy {
    enabled: true,
    keep: true,
    types: 15,
    exclusions: 0,
};

fn text(key: &str, time: i64) -> Entry<'_> {
    Entry {
        kind: Kind::Text,
        time_binary: UTC + time,
        copies: 1,
        key,
        label: "Я",
        preview: "",
        incomplete: false,
        paths: vec![],
        image: None,
        parts: vec![],
    }
}

// Подставляем синтетическую запись по идентификатору блока. Шифрования,
// чтения журнала и доступа к пользователю в этих тестах нет.
fn batch(ticket: LoadTicket, raw: &[u8]) -> Result<Batch, Failure<&'static str>> {
    Batch::decode(
        ticket,
        Some(raw),
        None,
        |bytes| match bytes {
            [1] => Ok(text("one", 1).to_plain_bytes().unwrap()),
            [2] => Ok(text("two", 2).to_plain_bytes().unwrap()),
            [3] => Ok(vec![0]),
            _ => Err("decrypt"),
        },
        |_| Ok((Category::Text, vec![])),
    )
}

fn save(s: &Store) -> Option<Save> {
    Save::prepare(s, |data| {
        assert!(Entry::parse(data).is_ok());
        Ok::<_, ()>(vec![42])
    })
    .unwrap()
}

#[test]
fn corrupt_second_record_prevents_merge_and_overwrite() {
    let mut store = Store::default();
    store.configure(ALLOW);
    let ticket = store.begin_load();
    let invalid = wrap_protected(&[&[1], &[3]]).unwrap();
    assert!(matches!(
        batch(ticket, &invalid),
        Err(Failure::Structure(Error::Truncated))
    ));
    let unreadable = wrap_protected(&[&[1], &[4]]).unwrap();
    assert!(matches!(
        batch(ticket, &unreadable),
        Err(Failure::Adapter("decrypt"))
    ));
    assert!(store.cards().is_empty());
    assert!(save(&store).is_none());
    let valid = wrap_protected(&[&[2], &[1]]).unwrap();
    let staged = batch(ticket, &valid).unwrap();
    capture(&mut store, text("two", 8), vec![]).unwrap();
    assert!(staged.publish(&mut store, Some(UTC + 1)).unwrap());
    assert_eq!(store.cards().len(), 1);
    assert_eq!(store.cards()[0].entry().unwrap().time_binary, UTC + 8);
    let write = save(&store).unwrap();
    assert!(
        write
            .commit(&mut store, |action| {
                let Change::Replace(data) = action else {
                    panic!()
                };
                assert_eq!(protected_blocks(data).unwrap(), vec![&[42][..]]);
                Ok::<_, ()>(())
            })
            .unwrap()
    );
}

#[test]
fn delayed_writes_and_failed_deletion_do_not_restore_private_data() {
    for action in 0..4 {
        let mut store = Store::default();
        store.configure(ALLOW);
        let raw = wrap_protected(&[&[2], &[1]]).unwrap();
        let pending = batch(store.begin_load(), &raw).unwrap();
        batch(store.begin_load(), &raw)
            .unwrap()
            .publish(&mut store, None)
            .unwrap();
        assert_eq!(store.cards().len(), 2);
        let write = save(&store).unwrap();
        match action {
            0 => store.clear(),
            1 => store.configure(Policy::default()),
            2 => store.configure(Policy {
                keep: false,
                ..ALLOW
            }),
            _ => store.expire(UTC + 2),
        }
        assert!(!write.commit::<()>(&mut store, |_| panic!()).unwrap());
        assert!(!pending.publish(&mut store, None).unwrap());
        let delete = save(&store).unwrap();
        assert_eq!(
            delete.commit(&mut store, |change| {
                assert!(matches!(change, Change::Delete));
                Err("access denied")
            }),
            Err("access denied")
        );
        store.configure(ALLOW);
        assert!(
            !batch(store.begin_load(), &raw)
                .unwrap()
                .publish(&mut store, None)
                .unwrap()
        );
        assert!(
            save(&store)
                .unwrap()
                .commit(&mut store, |change| {
                    assert!(matches!(change, Change::Delete));
                    Ok::<_, ()>(())
                })
                .unwrap()
        );
        assert!(!store.delete_pending);
    }
}

#[test]
fn no_partial_save_after_protection_failure_or_newer_copy() {
    let mut store = Store::default();
    store.configure(ALLOW);
    let raw = wrap_protected(&[&[2], &[1]]).unwrap();
    batch(store.begin_load(), &raw)
        .unwrap()
        .publish(&mut store, None)
        .unwrap();
    let result = Save::prepare(&store, |data| {
        if Entry::parse(data).unwrap().key == "one" {
            Err(1)
        } else {
            Ok(vec![2])
        }
    });
    assert!(matches!(result, Err(Failure::Adapter(1))));
    let write = save(&store).unwrap();
    capture(&mut store, text("third", 3), vec![]).unwrap();
    assert!(!write.commit::<()>(&mut store, |_| panic!()).unwrap());
    assert_eq!(store.cards().len(), 3);
}

fn capture(s: &mut Store, e: Entry<'_>, pixels: Vec<u8>) -> Result<bool, Error> {
    let capture = s
        .begin_capture(1, false, SourcePermission::Allowed)
        .unwrap();
    s.finish_capture(capture, 1, e, pixels, Some(Category::Text))
}

#[test]
fn evicts_oldest_reorders_duplicates_and_preserves_loaded_count() {
    let mut store = Store::default();
    store.configure(ALLOW);
    for n in 0..31 {
        assert!(capture(&mut store, text(&n.to_string(), n), vec![]).unwrap());
    }
    assert_eq!(store.cards().len(), 30);
    assert_eq!(store.cards()[29].entry().unwrap().key, "1");
    assert_eq!(store.bytes(), 60);
    assert!(capture(&mut store, text("1", 40), vec![]).unwrap());
    let first = store.cards()[0].entry().unwrap();
    assert_eq!(first.key, "1");
    assert_eq!(first.copies, 2);
    assert_eq!(store.bytes(), 60);
    let load = store.begin_load();
    assert!(
        !store
            .import(load, text("1", 1), vec![], Category::Text, None)
            .unwrap()
    );
    let saved = Entry {
        copies: i32::MAX,
        ..text("older", 32)
    };
    assert!(
        store
            .import(load, saved, vec![], Category::Text, None)
            .unwrap()
    );
    assert_eq!(store.cards()[1].entry().unwrap().copies, i32::MAX);
    assert!(capture(&mut store, text("older", 41), vec![]).unwrap());
    assert_eq!(store.cards()[0].entry().unwrap().copies, i32::MAX);
}

#[test]
fn budget_counts_utf16_paths_payloads_and_decoded_thumbnail() {
    let part = Part {
        format: Format::Standard(13),
        index: -1,
        stream: false,
        data: &[1, 2, 3],
    };
    let e = Entry {
        label: "Я🧩",
        preview: "да",
        paths: vec!["A", "Б"],
        parts: vec![part],
        ..text("k", 1)
    };
    assert_eq!(retained(&e, &[0; 8]), Ok(6 + 4 + 4 + 3 + 8));
    let mut store = Store::default();
    store.configure(ALLOW);
    let old = Entry {
        label: "ЯЯ",
        ..text("first", 1)
    };
    capture(&mut store, old, vec![]).unwrap();
    let last = Entry {
        label: "",
        ..text("second", 2)
    };
    // Один общий буфер пикселей моделирует границу. Полезная нагрузка
    // следующей записи превышает допустимую длину ровно на один байт.
    capture(&mut store, last, vec![0; ITEM_LIMIT - 4]).unwrap();
    assert_eq!(store.bytes(), ITEM_LIMIT);
    let block = [0; 65_536];
    let mut parts: Vec<_> = (0..1024)
        .map(|i| Part {
            format: Format::Named("FileContents"),
            index: i,
            stream: true,
            data: &block,
        })
        .collect();
    parts.push(Part {
        format: Format::Standard(13),
        index: -1,
        stream: false,
        data: &[1],
    });
    let huge = Entry {
        label: "",
        parts,
        ..text("second", 3)
    };
    assert_eq!(capture(&mut store, huge, vec![]), Err(Error::Limit));
    assert_eq!(store.cards().len(), 2);
    assert_eq!(store.bytes(), ITEM_LIMIT);
    capture(&mut store, text("third", 4), vec![]).unwrap();
    assert_eq!(store.bytes(), ITEM_LIMIT - 2);
    assert_eq!(store.cards()[1].entry().unwrap().key, "second");
    assert!(store.remove(1));
    assert_eq!(store.bytes(), 2);
}

#[test]
fn late_load_cannot_resurrect_expired_cleared_or_disabled_data() {
    let mut s = Store::default();
    s.configure(ALLOW);
    let ticket = s.begin_load();
    let add = |s: &mut Store, t, n| {
        s.import(t, text("item", n), vec![], Category::Text, Some(UTC + 5))
            .unwrap()
    };
    assert!(!add(&mut s, ticket, 5));
    assert!(add(&mut s, ticket, 6));
    s.expire(UTC + 6);
    assert!(!add(&mut s, ticket, 7));
    let ticket = s.begin_load();
    s.clear();
    assert!(!add(&mut s, ticket, 7));
    let ticket = s.begin_load();
    s.configure(Policy::default());
    s.configure(ALLOW);
    assert!(!add(&mut s, ticket, 8));
    assert!(s.cards().is_empty());
}

#[test]
fn privacy_sequence_and_source_flags_checked_on_both_sides_of_capture() {
    let mut s = Store::default();
    let yes = SourcePermission::Allowed;
    assert!(s.begin_capture(1, false, yes).is_none());
    s.configure(ALLOW);
    assert!(s.begin_capture(1, true, yes).is_none());
    for (excluded, flag) in [
        (true, None),
        (false, Some(&[0; 4][..])),
        (false, Some(&[1][..])),
    ] {
        assert!(
            s.begin_capture(1, false, SourcePermission::from_flags(excluded, flag))
                .is_none()
        );
    }
    let pending = s.begin_capture(1, false, yes).unwrap();
    s.configure(Policy {
        exclusions: 16,
        ..ALLOW
    });
    assert!(
        !s.finish_capture(pending, 1, text("a", 1), vec![], Some(Category::Text))
            .unwrap()
    );
    for (sequence, category, ok) in [
        (1, None, false),
        (2, Some(Category::Text), false),
        (1, Some(Category::Links), false),
        (1, Some(Category::Text), true),
    ] {
        let pending = s.begin_capture(1, false, yes).unwrap();
        assert_eq!(
            s.finish_capture(pending, sequence, text("a", 1), vec![], category),
            Ok(ok)
        );
    }
    assert_eq!(s.cards().len(), 1);
    s.configure(Policy::default());
    assert_eq!(s.bytes(), 0);
    for c in [
        Category::Text,
        Category::Links,
        Category::Images,
        Category::Files,
        Category::Other,
    ] {
        let policy = Policy {
            exclusions: c as u8,
            ..ALLOW
        };
        assert!(!policy.allows(Some(c), yes));
        assert!(ALLOW.allows(Some(c), yes));
    }
}

#[test]
fn full_text_search_past_preview_and_paths_respects_category_and_nul() {
    let mut s = Store::default();
    s.configure(ALLOW);
    let bytes: Vec<_> = format!("{}ПоИсК 🧩\0скрыто", "а".repeat(90_000))
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let e = Entry {
        paths: vec![r"C:\Папка\Файл"],
        preview: "кратко",
        parts: vec![Part {
            format: Format::Standard(13),
            index: -1,
            stream: false,
            data: &bytes,
        }],
        ..text("t", 1)
    };
    capture(&mut s, e, vec![]).unwrap();
    let c = &s.cards()[0];
    for query in ["", "папка", "ПОИСК 🧩", "КРАТКО", "ааапоиск"] {
        assert!(Search::new(None, query).matches(c).unwrap());
    }
    assert!(!Search::new(None, "скрыто").matches(c).unwrap());
    assert!(
        !Search::new(Some(Category::Files), "папка")
            .matches(c)
            .unwrap()
    );
    assert!(
        Search::new(Some(Category::Text), "поиск")
            .matches(c)
            .unwrap()
    );
}
