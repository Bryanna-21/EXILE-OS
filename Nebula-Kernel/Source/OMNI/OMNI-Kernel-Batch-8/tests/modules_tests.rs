//! Multiboot module discovery tests.

// Keep the Batch 8 MSRV at Rust 1.88.
#![allow(clippy::manual_is_multiple_of)]

use omni8::modules::{self, Module};
use omni8::multiboot::INFO_BYTES;

fn info(count: u32, table: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; INFO_BYTES];
    bytes[0..4].copy_from_slice(&(1u32 << 3).to_le_bytes());
    bytes[20..24].copy_from_slice(&count.to_le_bytes());
    bytes[24..28].copy_from_slice(&table.to_le_bytes());
    bytes
}

fn read_word(address: u64, count: u32) -> Option<u32> {
    let table = 0x1000u64;
    if address < table || address >= table + 16 * count as u64 || address % 4 != 0 {
        return None;
    }
    let index = ((address - table) / 4) as usize;
    let words = [
        0x2000u32, 0x3000, 0x4000, 0, // init module
        0x5000, 0x6000, 0x4100, 0, // second module
    ];
    words.get(index).copied()
}

fn read_name(address: u64) -> Option<u8> {
    match address {
        0x4000..=0x4003 => Some(*b"init".get((address - 0x4000) as usize)?),
        0x4004 => Some(0),
        0x4100..=0x4106 => Some(*b"service".get((address - 0x4100) as usize)?),
        0x4107 => Some(0),
        _ => None,
    }
}

#[test]
fn module_01_finds_exact_named_init_payload() {
    let bytes = info(1, 0x1000);
    let found =
        modules::find_named(&bytes, 0x8000, b"init", |a| read_word(a, 1), read_name).unwrap();
    assert_eq!(
        found,
        Module {
            start: 0x2000,
            end: 0x3000,
            name_addr: 0x4000
        }
    );
    assert_eq!(found.len(), 0x1000);
    assert!(!found.is_empty());
}

#[test]
fn module_02_rejects_missing_duplicate_and_unterminated_names() {
    let one = info(1, 0x1000);
    assert!(modules::find_named(&one, 0x8000, b"init", |_| None, read_name).is_err());
    assert!(modules::find_named(&one, 0x8000, b"INIT", |a| read_word(a, 1), read_name).is_err());

    let two = info(2, 0x1000);
    let duplicate_words = |address: u64| {
        if address < 0x1010 {
            read_word(address, 1)
        } else {
            match address {
                0x1010 => Some(0x5000),
                0x1014 => Some(0x6000),
                0x1018 => Some(0x4000),
                0x101c => Some(0),
                _ => None,
            }
        }
    };
    assert!(modules::find_named(&two, 0x8000, b"init", duplicate_words, read_name).is_err());

    assert!(
        modules::find_named(&one, 0x8000, b"init", |a| read_word(a, 1), |_| Some(b'x')).is_err()
    );

    assert!(
        modules::find_named(
            &one,
            0x8000,
            b"init",
            |a| {
                if a == 0x1008 {
                    Some(0x8000)
                } else {
                    read_word(a, 1)
                }
            },
            read_name
        )
        .is_err()
    );
    assert!(
        modules::find_named(
            &one,
            0x8000,
            b"init",
            |a| read_word(a, 1),
            |a| if a == 0x7fff { Some(b'i') } else { None }
        )
        .is_err()
    );
}

#[test]
fn module_03_rejects_invalid_descriptor_table_and_overlapping_payloads() {
    let missing_flag = {
        let mut b = info(1, 0x1000);
        b[0..4].copy_from_slice(&0u32.to_le_bytes());
        b
    };
    assert!(
        modules::find_named(
            &missing_flag,
            0x8000,
            b"init",
            |a| read_word(a, 1),
            read_name
        )
        .is_err()
    );
    assert!(
        modules::find_named(
            &info(0, 0x1000),
            0x8000,
            b"init",
            |a| read_word(a, 1),
            read_name
        )
        .is_err()
    );
    assert!(
        modules::find_named(&info(1, 0x7ff8), 0x8000, b"init", |_| Some(0), read_name).is_err()
    );

    let two = info(2, 0x1000);
    let overlap = |address: u64| match address {
        0x1000 => Some(0x2000),
        0x1004 => Some(0x3000),
        0x1008 => Some(0x4000),
        0x100c => Some(0),
        0x1010 => Some(0x2800),
        0x1014 => Some(0x3800),
        0x1018 => Some(0x4100),
        0x101c => Some(0),
        _ => None,
    };
    assert!(modules::find_named(&two, 0x8000, b"init", overlap, read_name).is_err());
}
