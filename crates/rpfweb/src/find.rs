//! Looks for a text or for hashes in the bytes of a file, without making a text of the whole file.

use memchr::{memchr2_iter, memchr_iter, memmem};

/// How often a byte is seen, as a rough guess: the search jumps from one to the next, so a rare one is faster.
fn common(b: u8) -> u8 {
    match b {
        0 | 0xFF => 9,
        b' ' | b'e' | b't' | b'a' | b'o' | b'i' | b'n' | b's' | b'r' => 8,
        b'0' | b'1' | b'l' | b'd' | b'c' | b'u' | b'm' | b'p' | b'_' | b'\n' | b'.' | b'"' | b'<' | b'>' => 6,
        b'a'..=b'z' | b'0'..=b'9' => 4,
        1..=16 => 5,
        _ => 2,
    }
}

/// `any_case` is for ASCII letters only.
pub fn text(data: &[u8], want: &[u8], any_case: bool) -> bool {
    if want.is_empty() || want.len() > data.len() {
        return false;
    }
    if !any_case || !want.iter().any(u8::is_ascii_alphabetic) {
        return memmem::find(data, want).is_some();
    }
    let at = (0..want.len()).min_by_key(|&i| common(want[i].to_ascii_lowercase()) + 3 * want[i].is_ascii_alphabetic() as u8).unwrap_or(0);
    let fits = |found: usize| found.checked_sub(at).and_then(|s| data.get(s..s + want.len())).is_some_and(|d| d.eq_ignore_ascii_case(want));
    let (low, up) = (want[at].to_ascii_lowercase(), want[at].to_ascii_uppercase());
    if low == up { memchr_iter(low, data).any(fits) } else { memchr2_iter(low, up, data).any(fits) }
}

/// Where the first of `hashes` is: each has `size` bytes, one after the other.
pub fn hash(data: &[u8], hashes: &[u8], size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    hashes.chunks_exact(size).filter_map(|h| memmem::find(data, h)).min()
}
