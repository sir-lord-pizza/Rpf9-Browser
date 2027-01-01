#[path = "../src/find.rs"]
mod find;

use find::{hash, text};

#[test]
fn a_text_is_found_in_any_case_and_at_the_edges() {
    let d = b"\0\0Kamacho_Base\xFF model";
    assert!(text(d, b"kamacho_base", true) && !text(d, b"kamacho_base", false) && text(d, b"Kamacho_Base", false));
    assert!(text(d, b"MODEL", true) && text(b"model", b"Model", true));
    assert!(!text(d, b"models", true) && !text(d, b"", true) && !text(b"ab", b"abc", true));
    // the rare byte is there, but too close to the start for the rest
    assert!(!text(b"_base", b"kamacho_base", true));
    assert!(text(b"kkkamacho", b"KAMACHO", true) && text(b"x0EE2x", b"0ee2", true) && text(b"12 34", b"2 3", true));
}

#[test]
fn any_of_the_hashes_is_found() {
    let d = [1, 2, 0xB2, 0xDF, 0xE2, 0x0E, 3];
    assert_eq!(hash(&d, &[0x0E, 0xE2, 0xDF, 0xB2, 0xB2, 0xDF, 0xE2, 0x0E], 4), Some(2));
    assert_eq!((hash(&d, &[9, 9, 9, 9], 4), hash(&d, &[], 4), hash(&d, &[], 0)), (None, None, None));
}
