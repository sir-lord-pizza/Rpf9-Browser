#![allow(dead_code)]

#[path = "../src/texture.rs"]
mod texture;
#[path = "../src/ttpf.rs"]
mod ttpf;

use std::sync::Arc;
use vicerpf_core::rpf::Source;

struct Bytes(Vec<u8>);

impl Source for Bytes {
    fn read_at(&self, off: u64, len: usize) -> anyhow::Result<Vec<u8>> {
        Ok(self.0.get(off as usize..off as usize + len).ok_or_else(|| anyhow::anyhow!("past the end"))?.to_vec())
    }
}

fn store(w: u32, h: u32, d: u32, dxgi: u32, dimension: u32, data: &[u8]) -> ttpf::Store {
    let word = |virt: u64, off: u64| virt << 18 | off >> 8;
    let (index, first) = (0x100u64, 0x200u64);
    let mut f = b"RDS5".to_vec();
    f.extend(3u32.to_le_bytes());
    f.resize(0x10, 0);
    for v in [index >> 8, word(0x1000, first), word(0x1000 + data.len() as u64, first + data.len() as u64)] {
        f.extend(v.to_le_bytes());
    }
    f.resize(index as usize, 0);
    f.extend(b"ETPF");
    f.extend([0, 2, 0, 0]);
    f.extend(1u32.to_le_bytes());
    f.extend(0u32.to_le_bytes());
    for v in [(w - 1) | (h - 1) << 14 | 1 << 28, dxgi << 3 | (d - 1) << 10 | dimension << 21 | 1 << 24, 1, 0] {
        f.extend(v.to_le_bytes());
    }
    f.extend(0x325a463e5738bef9u64.to_le_bytes());
    f.resize(first as usize, 0);
    f.extend(data);
    let size = f.len() as u64;
    ttpf::Store::open(Arc::new(Bytes(f)), size).unwrap()
}

fn numbered(bytes: usize, elem: usize) -> Vec<u8> {
    (0..bytes / elem).flat_map(|i| (i as u64).to_le_bytes()[..elem].to_vec()).collect()
}

fn pixel(slices: &[Vec<Vec<u8>>], w: usize, elem: usize, [x, y, z]: [usize; 3]) -> u64 {
    let mut b = [0; 8];
    b[..elem].copy_from_slice(&slices[z][0][(y * w + x) * elem..][..elem]);
    u64::from_le_bytes(b)
}

#[test]
fn a_store_volume_of_8_byte_pixels_is_read_in_3d_tiles() {
    let st = store(32, 64, 32, 10, 3, &numbered(524288, 8));
    let (t, slices) = st.array_slices(&st.textures[0]).unwrap();
    assert_eq!((t.kind, t.depth, slices.len(), slices[0][0].len()), (3, 32, 32, 32 * 64 * 8));
    let at = |p| pixel(&slices, 32, 8, p);
    assert_eq!([at([1, 0, 0]), at([0, 0, 1]), at([0, 1, 0]), at([2, 0, 0])], [1, 2, 4, 8]);
    assert_eq!([at([8, 0, 0]), at([0, 8, 0]), at([0, 0, 8])], [512, 4 * 512, 32 * 512]);
    assert_eq!(at([31, 63, 31]), 65535);
}

#[test]
fn a_store_volume_of_2_byte_pixels_is_read_in_3d_tiles() {
    let st = store(64, 32, 8, 54, 3, &numbered(65536, 2));
    let (t, slices) = st.array_slices(&st.textures[0]).unwrap();
    assert_eq!((t.kind, slices.len(), slices[0][0].len()), (3, 8, 64 * 32 * 2));
    let at = |p| pixel(&slices, 64, 2, p);
    assert_eq!([at([1, 0, 0]), at([0, 0, 1]), at([0, 1, 0]), at([0, 0, 2]), at([2, 0, 0])], [1, 2, 4, 8, 32]);
    assert_eq!([at([8, 0, 0]), at([0, 16, 0])], [2048, 8 * 2048]);
}

#[test]
fn an_array_of_the_same_size_stays_flat() {
    let st = store(32, 64, 32, 10, 1, &numbered(524288, 8));
    let (t, slices) = st.array_slices(&st.textures[0]).unwrap();
    assert_eq!((t.kind, slices.len()), (1, 32));
    assert_eq!(pixel(&slices, 32, 8, [0, 0, 1]), 2048);
}

#[test]
fn every_layer_of_an_hdr_volume_has_a_picture_and_the_dds_is_a_volume() {
    let grey = |v: f32| [v, v, v, 1.0].iter().flat_map(|&f| half::f16::from_f32(f).to_le_bytes()).collect::<Vec<u8>>();
    let data: Vec<u8> = (0..524288 / 8).flat_map(|_| grey(1.0)).collect();
    let st = store(32, 64, 32, 10, 3, &data);
    let (t, slices) = st.array_slices(&st.textures[0]).unwrap();
    for s in &slices {
        let img = texture::read_png(&texture::hdr_png(&t, &s[0], 0.0).unwrap()).unwrap();
        assert_eq!((img.width, img.height, &img.px[..4]), (32, 64, &[186, 186, 186, 255][..]));
    }
    let d = texture::dds_slices(&t, &slices);
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    assert_eq!((u(12), u(16), u(24), u(128), u(132), u(140)), (64, 32, 32, 10, 4, 1));
    assert_eq!(d.len(), 148 + 524288);
}
