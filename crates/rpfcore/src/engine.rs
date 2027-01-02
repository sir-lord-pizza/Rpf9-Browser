use crate::{find, meta, model, psin, texttable, texture, ttpf, view};
use anyhow::{ensure, Context, Result};
use rpfscript::{constants, script};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use vicerpf_core::exe::Exe;
use vicerpf_core::hash;
use vicerpf_core::names::Names;
use vicerpf_core::platform::Platform;
use vicerpf_core::rpf::{Archive, Entry, Source};

const XBOX_EXTS: &[&str] = &["rpf", "zmf", "zdr", "zft", "zdd", "ztd", "zbn", "zbd", "zpd", "zbs", "zsd", "zmt", "zsc", "zcs", "zdatb", "zbdr", "zbdd", "zbft", "zvert"];

/// The keys, the names and the open archives. Reading only needs `&self`, so many threads can read at the same time.
pub struct Engine {
    exe: Option<Exe>,
    plain: Exe,
    names: Names,
    archives: Vec<Option<Arc<Archive>>>,
    stores: Vec<Option<Arc<ttpf::Store>>>,
    textures: Mutex<Option<Dictionary>>,
    exe_strings: HashMap<u32, String>,
    hash_names: HashMap<u32, String>,
    listed: HashMap<u32, String>,
    /// The 64-bit hash of every name above with its place there, made when it is needed.
    by_hash64: OnceLock<Vec<(u64, u32)>>,
    texts: HashMap<u32, String>,
}

type Dictionary = ((u32, u32), Arc<Vec<texture::Texture>>);

/// What the executable of the game gives: its keys, and its strings that can name fields.
pub struct ReadExe {
    pub exe: Exe,
    strings: HashMap<u32, String>,
}

impl ReadExe {
    pub fn new(read: &dyn Fn(u64, usize) -> Result<Vec<u8>>, size: u64) -> Result<ReadExe> {
        Ok(ReadExe { exe: Exe::load_with(read).context("reading the game executable")?, strings: meta::exe_strings(read, size) })
    }
}

/// What a list of files shows of one entry.
pub struct Row<'a> {
    pub entry: &'a Entry,
    pub name: Option<&'a str>,
    pub ext: Option<String>,
    pub codec: &'static str,
    pub nested: bool,
}

/// 8 bit RGBA, or a PNG for a format with a high dynamic range.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub is_png: bool,
    pub bytes: Vec<u8>,
}

pub struct ModelTexture {
    pub hash: u64,
    pub name: Option<String>,
    pub found: bool,
    pub in_store: bool,
    pub placeholder: bool,
}

pub struct Model {
    pub glb: Vec<u8>,
    pub textures: Vec<ModelTexture>,
    /// How many texture stores are open.
    pub stores: usize,
}

pub struct SearchHit {
    pub size: usize,
    pub is_text: bool,
    pub hash_at: Option<usize>,
    /// The bytes of the entry, when the text is in it.
    pub data: Option<Vec<u8>>,
}

pub struct Found {
    pub size: usize,
    pub found: Vec<script::Found>,
    pub more: bool,
}

impl Default for Engine {
    fn default() -> Engine {
        Engine {
            exe: None,
            plain: Exe::with_exts(XBOX_EXTS),
            names: Names::default(),
            archives: Vec::new(),
            stores: Vec::new(),
            textures: Mutex::default(),
            exe_strings: HashMap::new(),
            hash_names: HashMap::new(),
            listed: HashMap::new(),
            by_hash64: OnceLock::new(),
            texts: HashMap::new(),
        }
    }
}

impl Engine {
    pub fn exe(&self) -> &Exe {
        self.exe.as_ref().unwrap_or(&self.plain)
    }

    /// The keys, when they are loaded.
    pub fn keys(&self) -> Option<&Exe> {
        self.exe.as_ref()
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    pub fn name32(&self, h: u32) -> Option<&String> {
        [&self.exe_strings, &self.hash_names, &self.listed].into_iter().find_map(|m| m.get(&h))
    }

    pub fn name64(&self, h: u64) -> Option<String> {
        let maps = [&self.exe_strings, &self.hash_names, &self.listed];
        let all = self.by_hash64.get_or_init(|| {
            let mut all: Vec<_> = maps.iter().flat_map(|m| m.iter()).map(|(k, n)| (hash::name64(n), *k)).collect();
            all.sort_unstable();
            all.dedup_by_key(|x| x.0);
            all
        });
        let listed = all.binary_search_by_key(&h, |x| x.0).ok().and_then(|i| maps.iter().filter_map(|m| m.get(&all[i].1)).find(|n| hash::name64(n) == h));
        listed.cloned().or_else(|| self.names.get(h).map(str::to_string))
    }

    /// A name for a number in a script, which is only a name when it looks like one.
    pub fn constant_name(&self, h: u32) -> Option<&String> {
        [&self.exe_strings, &self.hash_names, &self.listed].into_iter().filter_map(|m| m.get(&h)).find(|n| constants::names_constant(h, n))
    }

    pub fn load_exe(&mut self, read: &dyn Fn(u64, usize) -> Result<Vec<u8>>, size: u64) -> Result<()> {
        self.use_exe(ReadExe::new(read, size)?);
        Ok(())
    }

    pub fn use_exe(&mut self, read: ReadExe) {
        (self.exe, self.exe_strings) = (Some(read.exe), read.strings);
        self.by_hash64.take();
    }

    pub fn load_key_file(&mut self, bytes: &[u8]) -> Result<()> {
        self.exe = Some(Exe::from_keyfile(bytes)?);
        Ok(())
    }

    pub fn key_file(&self) -> Result<Vec<u8>> {
        Ok(self.exe.as_ref().context("no keys loaded")?.to_keyfile())
    }

    /// The strings of the executable that can name fields, one a line, to keep beside the key file.
    pub fn field_names(&self) -> Vec<u8> {
        meta::join(&self.exe_strings)
    }

    pub fn load_field_names(&mut self, text: &str) -> usize {
        self.by_hash64.take();
        self.exe_strings = meta::split(text);
        self.exe_strings.len()
    }

    /// One name a line. A tab ends the name, and `#` starts a comment line.
    pub fn load_names(&mut self, text: &str, append: bool) -> usize {
        if !append {
            self.names = Names::default();
        }
        for l in text.lines() {
            let n = l.split('\t').next().unwrap_or("").trim();
            if !n.is_empty() && !n.starts_with('#') {
                self.names.add(n);
            }
        }
        self.names.len()
    }

    pub fn reset_names(&mut self) {
        self.names = Names::default();
        self.hash_names = HashMap::new();
        self.listed = HashMap::new();
        self.by_hash64.take();
    }

    /// Adds a name list to what is loaded, and says how many file names and hash names it gave.
    pub fn load_name_source(&mut self, text: &str, format: meta::Format) -> Result<(usize, usize)> {
        self.by_hash64.take();
        meta::load_source(text, format, &mut self.names, &mut self.hash_names)
    }

    /// Takes the names of another one, which can load them while this one is in use.
    pub fn take_names(&mut self, from: Engine) {
        self.by_hash64.take();
        (self.names, self.hash_names, self.listed) = (from.names, from.hash_names, from.listed);
    }

    /// Ends a run of `load_name_source`: the joaat names of the parts of the file names.
    pub fn finish_names(&mut self) -> (usize, usize) {
        self.by_hash64.take();
        self.listed = meta::listed(&self.names);
        (self.names.len(), self.hash_names.len() + self.listed.len())
    }

    pub fn open(&mut self, source: Arc<dyn Source>, size: u64, label: String) -> Result<u32> {
        let archive = self.read_archive(source, size, label)?;
        Ok(self.add(archive))
    }

    pub fn open_nested(&mut self, h: u32, i: u32) -> Result<u32> {
        let inner = self.read_nested(h, i)?;
        Ok(self.add(inner))
    }

    /// Reads an archive for `add`, which others do not have to wait for.
    pub fn read_archive(&self, source: Arc<dyn Source>, size: u64, label: String) -> Result<Archive> {
        Archive::open_source(self.exe(), source, Path::new(""), 0, size, label).map_err(|e| match self.exe {
            Some(_) => e,
            None => e.context("this archive is encrypted: load the game executable or a key file first"),
        })
    }

    pub fn read_nested(&self, h: u32, i: u32) -> Result<Archive> {
        let (a, e) = self.entry(h, i)?;
        a.nested(self.exe(), e, &self.display_name(e))
    }

    pub fn add(&mut self, archive: Archive) -> u32 {
        self.archives.push(Some(Arc::new(archive)));
        self.archives.len() as u32 - 1
    }

    pub fn close(&mut self, h: u32) {
        if let Some(slot) = self.archives.get_mut(h as usize) {
            *slot = None;
        }
        self.textures.get_mut().unwrap().take_if(|t| t.0 .0 == h);
    }

    pub fn archive(&self, h: u32) -> Result<&Arc<Archive>> {
        self.archives.get(h as usize).and_then(Option::as_ref).context("this archive is closed")
    }

    pub fn entry(&self, h: u32, i: u32) -> Result<(&Arc<Archive>, &Entry)> {
        let a = self.archive(h)?;
        Ok((a, entry(a, i)?))
    }

    pub fn read(&self, h: u32, i: u32) -> Result<Vec<u8>> {
        let (a, e) = self.entry(h, i)?;
        a.read(self.exe(), e)
    }

    pub fn read_raw(&self, h: u32, i: u32) -> Result<Vec<u8>> {
        let (a, e) = self.entry(h, i)?;
        a.read_raw(e)
    }

    /// Learns the names in the list of files that some archives hold.
    pub fn learn_chunklist(&mut self, h: u32) {
        let Ok(a) = self.archive(h) else { return };
        let Some(e) = a.entries.iter().find(|e| self.names.get(e.name).is_some_and(|n| n.ends_with("chunklist.txt"))) else { return };
        let Ok(d) = a.read(self.exe(), e) else { return };
        let text = String::from_utf8_lossy(&d).into_owned();
        meta::chunklist_names(&text, |n| {
            self.names.add(n);
        });
    }

    fn ext(&self, e: &Entry) -> Option<String> {
        e.ty.map(|t| self.exe().ext(t).map_or_else(|| format!("type{t}"), str::to_string))
    }

    pub fn display_name(&self, e: &Entry) -> String {
        let base = self.names.get(e.name).map_or_else(|| format!("{:016x}", e.name), str::to_string);
        match self.ext(e) {
            Some(x) => format!("{base}.{x}"),
            None => base,
        }
    }

    pub fn rows<'a>(&'a self, a: &'a Archive) -> impl Iterator<Item = Row<'a>> {
        a.entries.iter().map(move |e| Row { entry: e, name: self.names.get(e.name), ext: self.ext(e), codec: codec_name(e), nested: e.ty == Some(0) && a.is_archive(e) })
    }

    /// What is wrong with an archive, and other notes about it.
    pub fn verify(&self, h: u32) -> Result<(Vec<String>, Vec<String>)> {
        Ok(vicerpf_core::verify::archive(self.exe(), &self.names, self.archive(h)?, None))
    }

    pub fn entry_xml(&self, h: u32, i: u32) -> Result<String> {
        let (a, e) = self.entry(h, i)?;
        let d = a.read(self.exe(), e)?;
        let lookup = |k: u32| self.name32(k).cloned();
        meta::to_xml_local(&d, e.virt, &psin::Dict(&lookup, &|h| self.name64(h)), &[&a.label, &self.display_name(e)])
    }

    pub fn bytes_xml(&self, d: &[u8]) -> Result<String> {
        let lookup = |k: u32| self.name32(k).cloned();
        meta::to_xml(d, 0, &psin::Dict(&lookup, &|h| self.name64(h)))
    }

    fn view(&self, platform: &'static Platform, d: &[u8], name: &str, virt: u64, label: &str, list_sounds: bool) -> Result<Vec<view::Part>> {
        let lookup = |k: u32| self.name32(k).cloned();
        let names64 = |h: u64| self.name64(h);
        let dict = psin::Dict(&lookup, &names64);
        let all = || self.names.all().map(str::to_string).collect::<Vec<_>>();
        let c = view::Ctx { platform, dict: &dict, all_names: &all, context: vec![label.to_string(), name.to_string()], list_sounds };
        view::parts(&c, d, name, virt)
    }

    /// What an entry reads as: text, pictures, a model or sounds. With `list_sounds` it only gives a list of the sounds.
    pub fn view_entry(&self, h: u32, i: u32, list_sounds: bool) -> Result<Vec<view::Part>> {
        let (a, e) = self.entry(h, i)?;
        self.view(a.platform, &a.read(self.exe(), e)?, &self.display_name(e), e.virt, &a.label, list_sounds)
    }

    pub fn view_bytes(&self, d: &[u8], name: &str, list_sounds: bool) -> Result<Vec<view::Part>> {
        self.view(self.exe().platform, d, name, 0, "", list_sounds)
    }

    /// Looks in an entry for a text and for hashes of `size` bytes each.
    pub fn find(&self, h: u32, i: u32, text: &[u8], any_case: bool, hashes: &[u8], size: usize) -> Result<SearchHit> {
        let d = self.read(h, i)?;
        let is_text = find::text(&d, text, any_case);
        Ok(SearchHit { size: d.len(), is_text, hash_at: find::hash(&d, hashes, size), data: is_text.then_some(d) })
    }

    pub fn find_in_script(&self, h: u32, i: u32, wanted: &script::Wanted, natives: &HashMap<u32, String>, most: usize) -> Result<Found> {
        let d = self.read(h, i)?;
        let (found, more) = script::find(&d, wanted, natives, most)?;
        Ok(Found { size: d.len(), found, more })
    }

    /// Remembers every text of the text tables in an archive, and says how many there are.
    pub fn load_texts(&mut self, h: u32) -> Result<usize> {
        let all = self.read_texts(h)?;
        Ok(self.add_texts(all))
    }

    pub fn add_texts(&mut self, texts: Vec<(u32, String)>) -> usize {
        self.texts.extend(texts);
        self.texts.len()
    }

    /// The texts of an archive, without keeping them.
    pub fn read_texts(&self, h: u32) -> Result<Vec<(u32, String)>> {
        let a = self.archive(h)?;
        let mut all = Vec::new();
        for e in &a.entries {
            // a table that does not read should not take the others away
            let Ok(d) = a.read(self.exe(), e) else { continue };
            if texttable::is_table(&d) {
                all.extend(texttable::entries(&d).ok().flatten().unwrap_or_default());
            }
        }
        Ok(all)
    }

    pub fn text_of(&self, h: u32) -> Option<&String> {
        self.texts.get(&h)
    }

    /// The textures of a dictionary. The last one is kept, because a page asks for its textures one by one.
    pub fn textures(&self, h: u32, i: u32) -> Result<Arc<Vec<texture::Texture>>> {
        // a damaged file can crash its reader, so nothing is locked while it reads
        let held = || self.textures.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, list)) = held().as_ref().filter(|t| t.0 == (h, i)) {
            return Ok(list.clone());
        }
        let (a, e) = self.entry(h, i)?;
        ensure!(e.virt > 0, "not a resource");
        let list = Arc::new(texture::dictionary(a.platform, &a.read(self.exe(), e)?, e.virt as usize)?);
        *held() = Some(((h, i), list.clone()));
        Ok(list)
    }

    pub fn texture_pixels(&self, h: u32, i: u32, t: u32, slice: u32, level: u32) -> Result<Pixels> {
        let list = self.textures(h, i)?;
        let t = list.get(t as usize).context("no such texture")?;
        pixels(t, &texture::slices(t)?, slice, level)
    }

    pub fn texture_dds(&self, h: u32, i: u32, t: u32) -> Result<Vec<u8>> {
        dds(self.textures(h, i)?.get(t as usize).context("no such texture")?)
    }

    pub fn open_store(&mut self, source: Arc<dyn Source>, size: u64) -> Result<u32> {
        Ok(self.add_store(ttpf::Store::open(source, size)?))
    }

    pub fn add_store(&mut self, store: ttpf::Store) -> u32 {
        self.stores.push(Some(Arc::new(store)));
        self.stores.len() as u32 - 1
    }

    pub fn close_store(&mut self, h: u32) {
        if let Some(slot) = self.stores.get_mut(h as usize) {
            *slot = None;
        }
    }

    pub fn store(&self, h: u32) -> Result<&Arc<ttpf::Store>> {
        self.stores.get(h as usize).and_then(Option::as_ref).context("this texture store is closed")
    }

    pub fn store_pixels(&self, h: u32, t: u32, slice: u32, level: u32) -> Result<Pixels> {
        let st = self.store(h)?;
        let tex = st.textures.get(t as usize).context("no such texture")?;
        if tex.array_size > 1 {
            let (whole, slices) = st.array_slices(tex)?;
            return pixels(&whole, &slices, slice, level);
        }
        let one = st.texture(tex)?.0;
        pixels(&one, &texture::slices(&one)?, slice, level)
    }

    pub fn store_dds(&self, h: u32, t: u32) -> Result<Vec<u8>> {
        let st = self.store(h)?;
        let tex = st.textures.get(t as usize).context("no such texture")?;
        if tex.array_size > 1 {
            let (whole, slices) = st.array_slices(tex)?;
            return Ok(texture::dds_slices(&whole, &slices));
        }
        dds(&st.texture(tex)?.0)
    }

    /// A drawable, fragment, drawable dictionary or vertex set as glTF binary. Textures come from the open texture stores.
    pub fn model(&self, h: u32, i: u32) -> Result<Model> {
        let (a, e) = self.entry(h, i)?;
        ensure!(e.virt > 0, "this file is not a resource, so it holds no model");
        let d = a.read(self.exe(), e)?;
        let name = self.display_name(e);
        let mut ds = if name.ends_with(&a.platform.ext("vert")) { model::vertex_sets(&d, e.virt as usize)? } else { model::drawables(&d, e.virt as usize)? };
        ensure!(!ds.is_empty(), "this file holds no model that can be read");
        for b in ds.iter_mut().flat_map(|d| &mut d.bones).filter(|b| b.name.is_empty()) {
            b.name = self.exe_strings.get(&b.hash).or_else(|| self.hash_names.get(&b.hash)).cloned().unwrap_or_default();
        }
        if e.virt as usize <= d.len() {
            for (m, names) in ds.iter_mut().zip(model::shader_names(&d, e.virt as usize).unwrap_or_default()) {
                m.alpha = names.iter().map(|h| self.name32(*h).map_or_else(Default::default, |n| model::Alpha::of(n))).collect();
            }
        }
        // the clothes of a ped get their colour from the game, so their materials name none
        if let Some(own) = model::part_albedo(&name, &d) {
            for m in &mut ds {
                for (colour, bump) in m.diffuse.iter_mut().zip(&m.bump) {
                    if bump.is_some() && colour.is_none_or(|h| h == model::NO_TEXTURE) {
                        *colour = Some(own);
                    }
                }
            }
        }
        let stores: Vec<&Arc<ttpf::Store>> = self.stores.iter().flatten().collect();
        let in_stores = |h: u64| stores.iter().any(|st| st.textures.iter().any(|t| t.hash == h));
        if e.virt as usize <= d.len() {
            for (m, layers) in ds.iter_mut().zip(model::more_layers(&d, e.virt as usize).unwrap_or_default()) {
                for (colour, layers) in m.diffuse.iter_mut().zip(layers) {
                    if let Some(other) = layers.into_iter().find(|&h| in_stores(h)).filter(|_| colour.is_none_or(|h| !in_stores(h))) {
                        *colour = Some(other);
                    }
                }
            }
        }
        let checker = hash::name64("givemechecker");
        let mut cache: HashMap<u64, Option<Vec<u8>>> = HashMap::new();
        let mut tex = |hash: u64| -> Option<Vec<u8>> {
            let stored = || stores.iter().find_map(|st| st.textures.iter().find(|t| t.hash == hash).and_then(|t| st.png(t).ok()));
            cache.entry(hash).or_insert_with(|| stored().or_else(|| (hash == checker).then(checker_png).flatten())).clone()
        };
        let glb = model::glb(&name, &ds, &mut tex)?;
        // only what a part of the model uses: a file can have materials that nothing is made of
        let mut wanted: Vec<u64> = cache.keys().copied().collect();
        wanted.sort_unstable();
        let textures = wanted
            .iter()
            .map(|h| {
                let in_store = in_stores(*h);
                let placeholder = *h == checker && !in_store;
                let found = cache.get(h).is_some_and(Option::is_some) && !placeholder;
                ModelTexture { hash: *h, name: self.names.get(*h).map(str::to_string), found, in_store, placeholder }
            })
            .collect();
        Ok(Model { glb, textures, stores: stores.len() })
    }
}

fn entry(a: &Archive, i: u32) -> Result<&Entry> {
    a.entries.get(i as usize).context("no such entry")
}

fn codec_name(e: &Entry) -> &'static str {
    if e.chunks.is_empty() {
        return if e.size > e.stored { "deflate" } else { "none" };
    }
    let zlib = e.chunks.iter().any(|c| c.codec == 3);
    let other = e.chunks.iter().any(|c| c.codec != 3);
    match (zlib, other) {
        (true, false) => "zlib",
        (true, true) => "mixed",
        _ => "stored",
    }
}

/// One level of one layer. Formats with a high dynamic range give a tone mapped PNG of level 0 instead.
fn pixels(t: &texture::Texture, slices: &[Vec<Vec<u8>>], slice: u32, level: u32) -> Result<Pixels> {
    let levels = slices.get(slice as usize).context("no such layer")?;
    if texture::is_hdr(t.format.dxgi) {
        return Ok(Pixels { width: t.width, height: t.height, is_png: true, bytes: texture::hdr_png(t, &levels[0], 0.0)? });
    }
    let level = (level as usize).min(levels.len() - 1);
    let (width, height) = ((t.width >> level).max(1), (t.height >> level).max(1));
    Ok(Pixels { width, height, is_png: false, bytes: rgba8(texture::decode(t.format.dxgi, width, height, &levels[level])?) })
}

fn rgba8(img: texture::Image) -> Vec<u8> {
    match img.kind {
        texture::Px::Rgba8 => img.px,
        texture::Px::Rgba16 => img.px.chunks_exact(2).map(|b| b[1]).collect(),
        texture::Px::Grey16 => img.px.chunks_exact(2).flat_map(|b| [b[1], b[1], b[1], 255]).collect(),
    }
}

fn dds(t: &texture::Texture) -> Result<Vec<u8>> {
    let slices = texture::slices(t)?;
    Ok(if slices.len() == 1 { texture::dds(t, &slices[0]) } else { texture::dds_slices(t, &slices) })
}

/// The game's placeholder for a part with no texture of its own: a grey and white checkerboard.
fn checker_png() -> Option<Vec<u8>> {
    const SIZE: u32 = 64;
    let px: Vec<u8> = (0..SIZE * SIZE)
        .flat_map(|i| {
            let on = ((i % SIZE) / 8 + (i / SIZE) / 8) % 2 == 0;
            if on { [235, 235, 235, 255] } else { [120, 120, 120, 255] }
        })
        .collect();
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, SIZE, SIZE);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().ok()?.write_image_data(&px).ok()?;
    Some(out)
}
