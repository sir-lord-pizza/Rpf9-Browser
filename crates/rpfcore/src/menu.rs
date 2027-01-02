//! Menus (`.gfx`, type 66): Flash movies with `GFX` as their first three bytes where a `.swf` has `FWS`,
//! and two kinds of tag of their own. `convert` writes one as a `.swf` for Flash tools, and an
//! edited `.swf` goes back. The layout is in docs/FORMAT.md, "Menus".

use anyhow::{ensure, Context, Result};

const GFX: &[u8] = b"GFX";
const SPRITE: u16 = 39;
pub fn is_menu(d: &[u8]) -> bool {
    d.starts_with(GFX)
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().unwrap()))
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().unwrap()))
}

/// The tags in `d`, which has to end with its end tag: each one's kind and body.
fn tags(d: &[u8]) -> Result<Vec<(u16, &[u8])>> {
    let (mut o, mut out) = (0, Vec::new());
    loop {
        let h = u16_at(d, o).context("it ends before its end tag")?;
        o += 2;
        let (kind, mut len) = (h >> 6, h as usize & 0x3F);
        if len == 0x3F {
            len = u32_at(d, o).with_context(|| format!("tag {kind} is cut off"))? as usize;
            o += 4;
        }
        let body = o.checked_add(len).and_then(|e| d.get(o..e)).with_context(|| format!("tag {kind} runs past the end"))?;
        o += len;
        out.push((kind, body));
        if kind == 0 {
            ensure!(o == d.len(), "{} bytes follow its end tag", d.len() - o);
            return Ok(out);
        }
    }
}

/// The tags of a whole movie (menu or uncompressed `.swf`), its size and the tags of its sprites checked.
fn movie(d: &[u8]) -> Result<Vec<(u16, &[u8])>> {
    let len = u32_at(d, 4).context("it is shorter than a movie's header")?;
    ensure!(len as usize == d.len(), "its header says {len} bytes, it has {}", d.len());
    // the stage: four numbers of as many bits as the first five say, then the frame rate and count
    let bits = *d.get(8).context("it has no stage")? as usize >> 3;
    let start = 8 + (5 + 4 * bits).div_ceil(8) + 4;
    let all = tags(d.get(start..).context("its stage is cut off")?)?;
    for (_, b) in all.iter().filter(|t| t.0 == SPRITE) {
        let id = u16_at(b, 0).context("a sprite is cut off")?;
        tags(b.get(4..).with_context(|| format!("sprite {id} is cut off"))?).with_context(|| format!("sprite {id}"))?;
    }
    Ok(all)
}

/// The menu `d` as a `.swf`.
pub fn to_swf(d: &[u8]) -> Result<Vec<u8>> {
    ensure!(is_menu(d), "it does not begin with GFX");
    movie(d)?;
    let mut out = d.to_vec();
    out[..3].copy_from_slice(b"FWS");
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    

}
