//! The numbers in the code of a script program that can be the hash of a name, and whether a name fits one.

use crate::script::Program;
use anyhow::Result;
use std::collections::BTreeSet;
use vicerpf_core::hash::joaat;

/// Numbers that can be a hash.
#[derive(Debug, Default, PartialEq)]
pub struct Constants {
    pub short: BTreeSet<u32>,
    pub long: BTreeSet<u64>,
}

/// The numbers in the code of a program that can be a hash, of 32 bits and of 64.
pub fn constants_of(d: &[u8]) -> Result<Constants> {
    let p = Program::new(d)?;
    let mut out = Constants::default();
    let mut at = 0;
    while at < p.size {
        let Ok((op, len, o)) = p.decode(at) else {
            at += 2;
            continue;
        };
        let short = |k: usize| u32::from_le_bytes(o[k..k + 4].try_into().unwrap());
        let long = |k: usize| u64::from_le_bytes(o[k..k + 8].try_into().unwrap());
        match op {
            46 => out.short.extend([short(0)]),
            50 => out.short.extend([short(0), short(4), short(8), short(12)]),
            235 => out.short.extend([short(0), short(4)]),
            48 => out.long.extend([long(0)]),
            236 => out.long.extend([long(0), long(8)]),
            _ => {}
        }
        at += len;
    }
    out.short.retain(|v| (*v as i32).unsigned_abs() >= 0x10000);
    Ok(out)
}

/// Whether `name` reads as one that a script can use.
pub fn is_name(name: &str) -> bool {
    name.len() >= 3 && name.bytes().any(|b| b.is_ascii_alphabetic()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@.:-".contains(&b))
}

/// Whether `name` can stand for the constant `h`: it reads as a name and has that hash. Name lists also hold other
/// hashes, and names no one checked.
pub fn names_constant(h: u32, name: &str) -> bool {
    name.len() < 64 && is_name(name) && joaat(name) == h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::tests::program;

    #[test]
    fn constants_that_may_be_hashes_are_listed() {
        let ins = |op: u16, ops: &[u8]| [&op.to_le_bytes(), ops].concat();
        let short = |v: i32| ins(46, &v.to_le_bytes());
        let two = [5u64.to_le_bytes(), 0x42DC_813E_B4C3_3611u64.to_le_bytes()].concat();
        let four: Vec<u8> = [1u32, 0x0A0B_0C0D, 2, 0x0A0B_0C0E].iter().flat_map(|v| v.to_le_bytes()).collect();
        let code = [ins(50, &four), short(7), short(-7), short(0x1234_5678), short(0x1234_5678), ins(48, &0xF57B_B1C9_7ED1_48F6u64.to_le_bytes()), ins(236, &two), ins(235, &[9, 0, 0, 0, 0x21, 0x43, 0x65, 0x07]), ins(144, &[])].concat();
        let found = constants_of(&program(&code)).unwrap();
        assert_eq!(found, Constants { short: [0x1234_5678, 0x0765_4321, 0x0A0B_0C0D, 0x0A0B_0C0E].into(), long: [5, 0x42DC_813E_B4C3_3611, 0xF57B_B1C9_7ED1_48F6].into() });
        assert!(constants_of(b"no script").is_err());
    }

    #[test]
    fn a_name_must_have_the_hash_and_read_as_a_name() {
        assert!(names_constant(joaat("jason"), "Jason"));
        assert!(!names_constant(joaat("jason") ^ 1, "Jason"));
        for t in ["ab", "1234", "two words", "folder/file"] {
            assert!(!names_constant(joaat(t), t), "{t}");
        }
    }
}
