//! Hashes as people write them.

/// A hash as people and the files of the game write one.
#[derive(Debug, PartialEq)]
pub struct HashText {
    /// 4 or 8 bytes.
    pub size: usize,
    /// A number of 8 digits can be a hash in hex, but also a normal number.
    pub values: Vec<u64>,
}

impl HashText {
    /// 0x0EE2DFB2, 0ee2dfb2, 249749426 and -1718321218 are all hashes.
    pub fn read(text: &str) -> Option<HashText> {
        let t = text.trim();
        let bare = t.trim_start_matches('_');
        let (hex, has_mark) = bare.strip_prefix("0x").or(bare.strip_prefix("0X")).map_or((bare, false), |h| (h, true));
        let is_hex = hex.bytes().all(|b| b.is_ascii_hexdigit()) && (matches!(hex.len(), 8 | 16) || has_mark && (5..=16).contains(&hex.len()));
        let (mut size, mut values) = (4, Vec::new());
        if is_hex {
            size = if hex.len() > 8 { 8 } else { 4 };
            values.push(u64::from_str_radix(hex, 16).ok()?);
        }
        let digits = t.strip_prefix('-').unwrap_or(t);
        if (7..=20).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
            let n: i128 = t.parse().ok()?;
            if (-(1 << 63)..1 << 64).contains(&n) {
                if !is_hex {
                    size = if (-(1 << 31)..1 << 32).contains(&n) { 4 } else { 8 };
                }
                values.push(if size == 4 { n as u32 as u64 } else { n as u64 });
            }
        }
        (!values.is_empty()).then_some(HashText { size, values })
    }

    /// Both orders of bytes, because both are used in the files of the game.
    pub fn bytes(&self) -> Vec<u8> {
        let both = |v: &u64| {
            let b = &v.to_be_bytes()[8 - self.size..];
            b.iter().rev().chain(b).copied().collect::<Vec<_>>()
        };
        self.values.iter().flat_map(both).collect()
    }

    /// A pattern for every way to write it, never as a part of something longer. It needs a library that can look behind.
    pub fn pattern(&self) -> String {
        let (mut hex, mut numbers) = (Vec::new(), Vec::new());
        for v in &self.values {
            let full = format!("{v:0width$x}", width = self.size * 2);
            let back: String = (0..self.size).rev().map(|i| &full[i * 2..i * 2 + 2]).collect();
            hex.extend([format!("(?:0x)?{full}"), format!("0x0*{v:x}"), back]);
            numbers.extend([v.to_string(), if self.size == 4 { (*v as i32).to_string() } else { (*v as i64).to_string() }]);
        }
        format!("(?<![0-9a-f])(?:{})(?![0-9a-f])|(?<![0-9a-z_.-])(?:{})(?![0-9a-z_.])", hex.join("|"), numbers.join("|"))
    }

    /// The other common way to write it, to show what is searched for too.
    pub fn other(&self, text: &str) -> String {
        let (v, t) = (self.values[0], text.trim());
        let is_number = t.strip_prefix('-').unwrap_or(t).bytes().all(|b| b.is_ascii_digit());
        match (is_number && self.values.len() == 1, self.size) {
            (true, size) => format!("0x{v:0width$X}", width = size * 2),
            (false, 4) => (v as i32).to_string(),
            (false, _) => (v as i64).to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_read_in_every_way_to_write_it() {
        assert_eq!(HashText::read("0x0EE2DFB2"), Some(HashText { size: 4, values: vec![0x0EE2DFB2] }));
        assert_eq!(HashText::read("-1718321218"), Some(HashText { size: 4, values: vec![(-1718321218i32) as u32 as u64] }));
        assert_eq!(HashText::read("0123456789abcdef").unwrap().size, 8);
        assert!(HashText::read("hello").is_none() && HashText::read("12345").is_none());
        let hash = HashText::read("0x0EE2DFB2").unwrap();
        let pattern = fancy_regex::Regex::new(&format!("(?i){}", hash.pattern())).unwrap();
        assert_eq!((hash.other("0x0EE2DFB2"), hash.other("249749426")), ("249749426".into(), "0x0EE2DFB2".into()));
        for (text, fits) in [("a 249749426 b", true), ("0xEE2DFB2", true), ("1249749426", false), ("b2dfe20e", true), ("x0EE2DFB2F", false)] {
            assert_eq!(pattern.is_match(text).unwrap(), fits, "{text}");
        }
    }
}
