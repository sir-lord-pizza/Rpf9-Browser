use rpfcore::awc::{ogg_opus, streams, streams_of, Stream};

/// Three Opus sounds. The one in the middle has no packets.
fn file() -> Vec<u8> {
    let (words, data) = (0x10, 0x80);
    let mut d = b"ADAT".to_vec();
    for v in [0xFF00_0001u32, 3, data as u32] {
        d.extend(v.to_le_bytes());
    }
    d.resize(data + 3 * 16, 0);
    for i in 0..3usize {
        d[words + 4 * i..][..4].copy_from_slice(&(1u32 << 29 | (0x100 + i as u32)).to_le_bytes());
        let tag = 0x55u64 << 56 | 16 << 28 | (data + 16 * i) as u64;
        d[words + 12 + 8 * i..][..8].copy_from_slice(&tag.to_le_bytes());
        if i != 1 {
            d[data + 16 * i..][..6].copy_from_slice(&[4, 0, 0x78, i as u8, 7, 7]);
        }
    }
    d
}

fn known(s: &[Stream]) -> Vec<(u32, bool)> {
    s.iter().map(|s| (s.hash, s.empty)).collect()
}

#[test]
fn a_list_has_the_same_sounds_without_their_data() {
    let d = file();
    let (all, list) = (streams(&d).unwrap(), streams_of(&d, &|_| false).unwrap());
    assert_eq!(known(&all), [(0x100, false), (0x101, true), (0x102, false)]);
    assert_eq!(known(&list), known(&all));
    assert!(list.iter().all(|s| s.packets.is_empty()));
}

#[test]
fn one_sound_reads_by_itself() {
    let d = file();
    let (all, one) = (streams(&d).unwrap(), streams_of(&d, &|i| i == 2).unwrap());
    assert!(one[0].packets.is_empty());
    assert_eq!(one[2].packets, [[0x78, 2, 7, 7]]);
    assert_eq!(ogg_opus(&one[2]).unwrap(), ogg_opus(&all[2]).unwrap());
}
