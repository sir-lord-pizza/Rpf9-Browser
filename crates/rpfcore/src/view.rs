use crate::psin::Dict;
use crate::{animdict, audiosettings, awc, bounds, faceshape, framefilter, freespace, fxdb, graph, heightmap, jointlimit, matcher, menu, motion, movenet, particles, raytrace, rig, script, secondary, surfacemask, tables, texttable};
use anyhow::{Context, Result};
use serde_json::json;
use vicerpf_core::platform::Platform;

pub struct Part {
    pub label: String,
    pub kind: &'static str,
    pub lang: &'static str,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

fn text(label: &str, lang: &'static str, s: String) -> Part {
    Part { label: label.to_string(), kind: "text", lang, mime: "text/plain", bytes: s.into_bytes() }
}

fn json_part(s: String) -> Part {
    text("JSON", "json", s)
}

pub struct Ctx<'a> {
    pub platform: &'static Platform,
    pub dict: &'a Dict<'a>,
    pub all_names: &'a dyn Fn() -> Vec<String>,
    pub context: Vec<String>,
    /// Only a list of the sounds, because converting thousands of them takes long.
    pub list_sounds: bool,
}

/// What a decoded entry reads as, the way vicerpf's `convert` picks it. Empty when no reader knows it.
pub fn parts(c: &Ctx, data: &[u8], name: &str, virt: u64) -> Result<Vec<Part>> {
    let pf = c.platform;
    let dict = c.dict;
    let is = |rest: &str| name.ends_with(&pf.ext(rest));
    let vb = || data.get(..virt as usize).context("shorter than its virtual block");
    let has_virt = virt > 0;
    let out = if data.starts_with(b"PSIN") || data.starts_with(crate::rbf::MAGIC) {
        vec![text("XML", "xml", xml(c, data, virt)?)]
    } else if script::is_program(data) {
        vec![text("Script listing", "asm", script::disassemble(data, &Default::default()).unwrap_or_else(|e| format!("; this program cannot be listed: {e:#}\n")))]
    } else if fxdb::is_fxdb(data) {
        vec![json_part(serde_json::to_string_pretty(&fxdb::to_json(&fxdb::parse(data)?, dict))?)]
    } else if texttable::is_table(data) {
        match texttable::entries(data) {
            Ok(Some(list)) if !list.is_empty() => {
                let map: serde_json::Map<String, serde_json::Value> = list.into_iter().map(|(k, v)| ((dict.0)(k).unwrap_or_else(|| format!("0x{k:08X}")), v.into())).collect();
                vec![json_part(serde_json::to_string_pretty(&map)?)]
            }
            Ok(Some(_)) => Vec::new(),
            _ => match crate::pso::to_xml(data, virt, dict)? {
                Some(_) => vec![text("XML", "xml", xml(c, data, virt)?)],
                None => Vec::new(),
            },
        }
    } else if heightmap::is(data) {
        let h = heightmap::read(data)?;
        let image = |label: &str, bytes: Vec<u8>| Part { label: label.into(), kind: "image", lang: "", mime: "image/png", bytes };
        let mut out = vec![image("Map", heightmap::map(&h)?), image("Highest ground", heightmap::png(&h, &h.high)?)];
        if !h.low.is_empty() {
            out.push(image("Lowest ground", heightmap::png(&h, &h.low)?));
        }
        out.push(text("Facts", "", heightmap::facts(&h)));
        out
    } else if tables::contents(data).is_some() {
        vec![json_part(tables::to_json(data, dict.1)?)]
    } else if is("sm") {
        let m = secondary::read(data, if has_virt { virt as usize } else { data.len() })?;
        let mut out = vec![json_part(secondary::to_json(&m, dict))];
        if let Ok(bytes) = secondary::glb(&m, dict) {
            out.insert(0, Part { label: "3D view".into(), kind: "model", lang: "", mime: "model/gltf-binary", bytes });
        }
        out
    } else if is("smam") {
        vec![json_part(secondary::map_json(if has_virt { vb()? } else { data }, dict)?)]
    } else if is("asd") {
        vec![json_part(crate::zasd::to_json(data, dict)?)]
    } else if is("rd") && has_virt {
        vec![json_part(rig::to_json(vb()?, dict)?)]
    } else if audiosettings::is(data) {
        vec![json_part(audiosettings::to_json(data, dict)?)]
    } else if audiosettings::is_name_table(data) {
        vec![json_part(serde_json::to_string_pretty(&audiosettings::name_table(data)?)?)]
    } else if is("datb") {
        vec![json_part(tables::datb_json(data, dict)?)]
    } else if (is("ad") || is("cd")) && has_virt {
        let d = vb()?;
        let dicts = if is("ad") { vec![animdict::read(d, 0)?] } else { animdict::of_clip(d)? };
        vec![json_part(animdict::to_json(d, &dicts, dict)?)]
    } else if is("pm") && has_virt {
        vec![json_part(motion::to_json(vb()?, dict)?)]
    } else if is("fd") && has_virt {
        vec![json_part(framefilter::to_json(vb()?, dict)?)]
    } else if is("cg") && has_virt {
        vec![json_part(graph::to_json(vb()?)?)]
    } else if is("cps") && has_virt {
        vec![json_part(graph::scheme_json(vb()?, dict)?)]
    } else if is("jd") && has_virt {
        vec![json_part(jointlimit::to_json(vb()?, dict)?)]
    } else if (is("mmd") || is("pmd")) && has_virt {
        let all = (c.all_names)();
        let names = all.iter().map(String::as_str);
        let s = if is("mmd") { matcher::to_json(vb()?, dict, names)? } else { matcher::poses_json(vb()?, dict, names)? };
        vec![json_part(s)]
    } else if is("sp") && has_virt {
        vec![json_part(freespace::to_json(&freespace::read(data)?))]
    } else if is("msk") {
        let m = surfacemask::read(data)?;
        vec![
            Part { label: "Mask".into(), kind: "image", lang: "", mime: "image/png", bytes: surfacemask::png(&m)? },
            json_part(surfacemask::to_json(&m, name)),
        ]
    } else if is("fid") && has_virt {
        vec![json_part(faceshape::to_json(&faceshape::read(data, virt as usize)?))]
    } else if is("tsl") && has_virt {
        vec![json_part(faceshape::normals_json(&faceshape::read_normals(data, virt as usize)?))]
    } else if is("pt") && has_virt {
        vec![json_part(particles::to_json(data, virt as usize, dict)?)]
    } else if is("bn") {
        // an extracted file does not say how big its virtual block is, but that is all of it
        let b = bounds::read(data, if has_virt { virt as usize } else { data.len() })?;
        let mut out = vec![json_part(bounds::to_json(&b))];
        if let Ok(bytes) = bounds::glb(name.rsplit('/').next().unwrap_or(name), &b) {
            out.insert(0, Part { label: "3D view".into(), kind: "model", lang: "", mime: "model/gltf-binary", bytes });
        }
        out
    } else if (is("bdr") || is("bft")) && has_virt {
        vec![json_part(raytrace::to_json(&raytrace::read(data, virt as usize)?))]
    } else if is("bdd") && has_virt {
        vec![json_part(raytrace::dictionary_json(&raytrace::dictionary(data)?, dict))]
    } else if movenet::is_network(data) {
        vec![json_part(movenet::to_json(data, dict)?)]
    } else if menu::is_menu(data) {
        vec![Part { label: "Flash movie".into(), kind: "file", lang: "", mime: "application/x-shockwave-flash", bytes: menu::to_swf(data)? }]
    } else if data.starts_with(b"ADAT") {
        if c.list_sounds { sound_list(data)? } else { audio(data)? }
    } else if let Ok(Some(_)) = crate::pso::to_xml(data, virt, dict) {
        vec![text("XML", "xml", xml(c, data, virt)?)]
    } else {
        Vec::new()
    };
    Ok(out)
}

fn xml(c: &Ctx, data: &[u8], virt: u64) -> Result<String> {
    let context: Vec<&str> = c.context.iter().map(String::as_str).collect();
    crate::meta::to_xml_local(data, virt, c.dict, &context)
}

/// The name of the part that says which sounds could not be read.
pub const BROKEN: &str = "Broken sounds";

fn audio(data: &[u8]) -> Result<Vec<Part>> {
    let (mut out, mut broken, mut first) = (Vec::new(), Vec::new(), None);
    for (i, s) in awc::streams(data)?.iter().enumerate().filter(|(_, s)| !s.empty) {
        match sound_part(i, s) {
            Ok(part) => out.push(part),
            Err(why) => {
                broken.push(format!("{}: {why:#}", sound_label(i, s)));
                first = first.or(Some(why));
            }
        }
    }
    match first {
        // the other sounds are still good
        Some(why) if out.is_empty() => return Err(why),
        Some(_) => out.push(text(BROKEN, "", broken.join("\n"))),
        None => {}
    }
    Ok(out)
}

fn sound_label(i: usize, s: &awc::Stream) -> String {
    format!("Sound {} ({:08x}, {} Hz)", i + 1, s.hash, s.rate)
}

fn sound_list(data: &[u8]) -> Result<Vec<Part>> {
    let list: Vec<_> = awc::streams_of(data, &|_| false)?.iter().enumerate().filter(|(_, s)| !s.empty).map(|(i, s)| {
        // Opus counts at 48 kHz, whatever rate the header gives
        let rate = match s.codec {
            0x0B => 48_000,
            0x02 => 0,
            _ => s.rate as u64,
        };
        let seconds = s.samples.filter(|_| rate > 0).map(|n| n as f64 / rate as f64);
        json!({ "at": i, "label": sound_label(i, s), "seconds": seconds })
    }).collect();
    if list.is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![Part { label: "Sounds".into(), kind: "sounds", lang: "", mime: "application/json", bytes: serde_json::to_vec(&list)? }])
}

/// The sound at place `i` of an audio container.
pub fn sound(data: &[u8], i: usize) -> Result<Part> {
    let streams = awc::streams_of(data, &|k| k == i)?;
    sound_part(i, streams.get(i).context("no such sound")?)
}

fn sound_part(i: usize, s: &awc::Stream) -> Result<Part> {
    let label = sound_label(i, s);
    if s.codec == 0x05 {
        if let Ok(bytes) = crate::xma::wav(&s.raw, 1, s.rate as u32, s.samples.map(|n| n as usize)) {
            return Ok(Part { label, kind: "audio", lang: "", mime: "audio/wav", bytes });
        }
    }
    if matches!(s.codec, 0x02 | 0x05) {
        let (ext, bytes) = awc::kept(s)?;
        let playable = ext == "wav";
        return Ok(Part { label, kind: if playable { "audio" } else { "file" }, lang: "", mime: if playable { "audio/wav" } else { "application/octet-stream" }, bytes });
    }
    if s.codec == 0x00 {
        return Ok(Part { label, kind: "audio", lang: "", mime: "audio/wav", bytes: awc::wav(s)? });
    }
    Ok(Part { label, kind: "audio", lang: "", mime: "audio/ogg", bytes: awc::ogg_opus(s)? })
}

/// The parts as one buffer: u32 length of a JSON list of { label, kind, lang, mime, len }, the list, then each part's bytes.
pub fn pack(parts: Vec<Part>) -> Vec<u8> {
    let head = serde_json::to_vec(&parts.iter().map(|p| json!({ "label": p.label, "kind": p.kind, "lang": p.lang, "mime": p.mime, "len": p.bytes.len() })).collect::<Vec<_>>()).unwrap_or_default();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&head);
    for p in parts {
        out.extend_from_slice(&p.bytes);
    }
    out
}
