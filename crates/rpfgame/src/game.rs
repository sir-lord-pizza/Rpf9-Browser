use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use rpfcore::view::Part;
use rpfcore::vicerpf::rpf::FileSource;
use rpfcore::{Engine, Model, Pixels, ReadExe};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard};

pub const EXE: &str = "game_scarlett_master.exe";
const SCRIPT: u8 = 89;

/// A folder or file that was opened. Every path starts with its name.
struct Root {
    name: String,
    path: PathBuf,
}

/// What to do with a folder or file that is open already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    Replace,
    Skip,
    Copy,
}

/// An archive on disk, or one inside another archive. `chain` has the place of each next one in the one before it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArchiveId {
    /// The path, with `/` in it, which starts with the name of what was opened.
    pub disk: Arc<str>,
    pub chain: Vec<u32>,
}

/// What can be opened as a list of files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A folder on disk by its path, or everything that is open when the text is empty.
    Folder(String),
    /// An archive, or a folder in it when the text is not empty.
    Archive(ArchiveId, String),
    /// A texture store on disk.
    Store(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FileId {
    Disk(Arc<str>),
    Entry(ArchiveId, u32),
    StoreTexture(Arc<str>, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Folder,
    Archive,
    Store,
    File,
}

/// One line in a list of files.
#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Where its own list is, for everything that is not a file.
    pub place: Option<Place>,
    pub file: Option<FileId>,
    /// What an archive says about it.
    pub entry: Option<Entry>,
    /// What a texture store says about it.
    pub texture: Option<StoreTexture>,
    /// Its real name is known, and this is not only a hash.
    pub is_named: bool,
}

/// A texture of a texture store.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreTexture {
    pub hash: u64,
    pub format: &'static str,
    pub dxgi: u32,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub slices: u32,
    pub tile_mode: u32,
    pub is_cube: bool,
    pub is_volume: bool,
}

impl Item {
    /// The last part of its name, in lower case.
    pub fn ext(&self) -> String {
        self.name.rsplit_once('.').map_or(String::new(), |x| x.1.to_lowercase())
    }

    /// By its name, or by the hash of it, which is all that some lists have.
    fn is_named(&self, name: &str) -> bool {
        let hash = || name.split('.').next().filter(|h| h.len() == 16).and_then(|h| u64::from_str_radix(h, 16).ok());
        self.name.eq_ignore_ascii_case(name) || self.entry.as_ref().is_some_and(|e| hash() == Some(e.hash))
    }

    pub fn is_menu(&self) -> bool {
        self.kind == Kind::File && matches!(self.ext().as_str(), "gfx" | "swf")
    }

    pub fn is_script(&self) -> bool {
        self.entry.as_ref().is_some_and(Entry::is_script)
    }
}

/// One file of an archive.
#[derive(Clone, Debug)]
pub struct Entry {
    pub index: u32,
    /// The whole name, which can have folders in it.
    pub name: Arc<str>,
    pub hash: u64,
    pub ty: Option<u8>,
    pub size: u64,
    pub stored: u64,
    pub virt: u64,
    pub codec: &'static str,
    pub encrypted: bool,
    pub nested: bool,
    pub is_named: bool,
    pub hash32: Option<u32>,
    pub offset: u64,
    pub chunks: usize,
    pub chunk_format: u8,
}

/// What an archive says about itself.
#[derive(Clone, Debug)]
pub struct ArchiveInfo {
    pub id: u64,
    pub entries: usize,
    pub size: u64,
    pub crypt: u8,
    pub toc_size: u32,
    pub columns: usize,
    pub is_signed: bool,
    pub platform: &'static str,
}

/// Which files `Game::walk` goes through.
#[derive(Clone, Copy)]
pub struct Walk<'a> {
    /// Also the folders in folders.
    pub deep: bool,
    /// Also the archives in archives.
    pub nested: bool,
    /// Gives the folders and archives themselves too.
    pub containers: bool,
    /// Also the textures in texture stores.
    pub stores: bool,
    /// Leaves out what has this path, with everything in it.
    pub skip: &'a (dyn Fn(&str) -> bool + Sync),
    pub stop: &'a (dyn Fn() -> bool + Sync),
}

impl Default for Walk<'_> {
    fn default() -> Self {
        Walk { deep: true, nested: true, containers: false, stores: true, skip: &|_| false, stop: &|| false }
    }
}

impl Entry {
    pub fn is_script(&self) -> bool {
        self.ty == Some(SCRIPT) && !self.nested
    }
}

/// Everything that is open. It can be more than one game folder, or only a few files.
pub struct Game {
    roots: RwLock<Vec<Root>>,
    engine: RwLock<Engine>,
    open: Mutex<HashMap<ArchiveId, u32>>,
    lists: Mutex<HashMap<ArchiveId, Arc<Vec<Entry>>>>,
    stores: Mutex<HashMap<Arc<str>, u32>>,
    /// How many kinds of archives the saved key file can open. It learns a kind when the first archive of it opens.
    known: AtomicUsize,
}

/// A crash in one file, which `guard` catches, should not make this useless for the others.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

fn join(at: &str, name: &str) -> String {
    if at.is_empty() { name.to_owned() } else { format!("{at}/{name}") }
}

fn is_store(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".ttpf")
}

fn is_archive(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".rpf")
}

/// The size of everything in a folder on disk.
fn folder_size(path: &Path) -> u64 {
    let Ok(list) = std::fs::read_dir(path) else { return 0 };
    list.flatten().map(|x| x.metadata().map_or(0, |m| if m.is_dir() { folder_size(&x.path()) } else { m.len() })).sum()
}

/// A name that no root has yet, like `a (2).rpf`.
fn free_name(name: &str, taken: &[Root]) -> String {
    let (stem, ext) = name.rfind('.').filter(|i| *i > 0).map_or((name, ""), |i| name.split_at(i));
    let mut names = std::iter::once(name.to_owned()).chain((2..).map(|i| format!("{stem} ({i}){ext}")));
    names.find(|n| !taken.iter().any(|r| r.name == *n)).unwrap_or_default()
}

fn key_path() -> PathBuf {
    crate::data_dir().join("keys.vrpfkey")
}

fn field_path() -> PathBuf {
    crate::data_dir().join("fields.txt")
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(path))?;
    std::fs::write(path, bytes)
}

impl Default for Game {
    fn default() -> Game {
        Game { roots: RwLock::default(), engine: RwLock::default(), open: Mutex::default(), lists: Mutex::default(), stores: Mutex::default(), known: AtomicUsize::new(0) }
    }
}

impl Game {
    /// Nothing is open yet, but the keys of the last time are there.
    pub fn new() -> Game {
        let game = Game::default();
        if let Ok(bytes) = std::fs::read(key_path()) {
            let mut engine = game.change();
            if engine.load_key_file(&bytes).is_ok() {
                engine.load_field_names(&std::fs::read_to_string(field_path()).unwrap_or_default());
                game.known.store(engine.exe().known_ivs(), Ordering::Relaxed);
            }
        }
        game
    }

    /// The name of the game that the keys are for.
    pub fn keys(&self) -> Option<&'static str> {
        self.engine().keys().map(|k| k.platform.name)
    }

    /// Reads the keys from the executable of the game, and keeps them for the next time.
    pub fn load_exe(&self, exe: &Path) -> Result<()> {
        let source = FileSource::open(exe)?;
        let size = std::fs::metadata(exe)?.len();
        // slow, and the window asks for the keys all the time, so the engine is not locked yet
        let read = ReadExe::new(&|at, len| rpfcore::vicerpf::rpf::Source::read_at(&source, at, len), size)?;
        self.known.store(read.exe.known_ivs(), Ordering::Relaxed);
        self.change().use_exe(read);
        let engine = self.engine();
        save(&key_path(), &engine.key_file()?)?;
        Ok(save(&field_path(), &engine.field_names())?)
    }

    pub fn load_key_file(&self, path: &Path) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let mut engine = self.change();
        engine.load_key_file(&bytes)?;
        self.known.store(engine.exe().known_ivs(), Ordering::Relaxed);
        Ok(save(&key_path(), &bytes)?)
    }

    pub fn export_keys(&self, to: &Path) -> Result<()> {
        Ok(std::fs::write(to, self.engine().key_file()?)?)
    }

    /// The keys are gone after the next start.
    pub fn forget_keys(&self) {
        // as if they are all saved, so that the next archive does not save them again
        self.known.store(usize::MAX, Ordering::Relaxed);
        for path in [key_path(), field_path()] {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn is_open(&self, path: &Path) -> bool {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self.roots.read().unwrap().iter().any(|r| Some(&r.name) == name.as_ref())
    }

    /// Opens a folder or a file. A game folder also gives the keys, when there are none yet. Gives the name that it got.
    pub fn open(&self, path: &Path, again: Again) -> Result<Option<String>> {
        let path = std::path::absolute(path)?;
        anyhow::ensure!(path.exists(), "{} does not exist", path.display());
        let name = path.file_name().map_or_else(|| path.display().to_string().replace(['/', '\\', ':'], ""), |n| n.to_string_lossy().into_owned());
        // a saved key file may not know every kind of archive yet, but the executable does
        if let Some(exe) = Self::exe_in(&path) {
            self.load_exe(&exe)?;
        }
        if path.is_file() && name.eq_ignore_ascii_case(EXE) {
            return Ok(None);
        }
        let at = self.roots.read().unwrap().iter().position(|r| r.name == name);
        let mut place = None;
        if at.is_some() {
            match again {
                Again::Skip => return Ok(None),
                Again::Copy => {}
                Again::Replace => {
                    self.close(&name);
                    place = at;
                }
            }
        }
        let mut roots = self.roots.write().unwrap();
        let name = free_name(&name, &roots);
        let place = place.unwrap_or(roots.len()).min(roots.len());
        roots.insert(place, Root { name: name.clone(), path });
        Ok(Some(name))
    }

    /// The executable of the game at this path, in this folder, or in a folder in it.
    fn exe_in(path: &Path) -> Option<PathBuf> {
        if path.is_file() {
            return path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE)).then(|| path.to_owned());
        }
        let inside = std::fs::read_dir(path).ok()?.flatten().map(|x| x.path().join(EXE));
        std::iter::once(path.join(EXE)).chain(inside).find(|p| p.is_file())
    }

    pub fn close(&self, name: &str) {
        self.roots.write().unwrap().retain(|r| r.name != name);
        let is_in = |disk: &str| disk.split('/').next() == Some(name);
        lock(&self.lists).retain(|id, _| !is_in(&id.disk));
        // the engine comes after these locks, the same as everywhere else, or two threads can wait for each other
        let stores: Vec<u32> = lock(&self.stores).extract_if(|disk, _| is_in(disk)).map(|x| x.1).collect();
        let archives: Vec<u32> = lock(&self.open).extract_if(|id, _| is_in(&id.disk)).map(|x| x.1).collect();
        let mut engine = self.change();
        stores.into_iter().for_each(|h| engine.close_store(h));
        archives.into_iter().for_each(|h| engine.close(h));
    }

    /// The folders that hold a whole game, as the start of a path.
    pub(crate) fn game_folders(&self) -> Vec<String> {
        let roots = self.roots.read().unwrap();
        roots.iter().filter_map(|r| {
            let folder = Self::exe_in(&r.path)?.parent()?.to_owned();
            let inside = folder.strip_prefix(&r.path).ok()?.to_string_lossy().replace('\\', "/");
            Some(if inside.is_empty() { r.name.clone() } else { format!("{}/{inside}", r.name) })
        }).collect()
    }

    pub fn engine(&self) -> RwLockReadGuard<'_, Engine> {
        self.engine.read().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self) -> std::sync::RwLockWriteGuard<'_, Engine> {
        self.engine.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Uses these names from now on. Lists that were made before have the old ones.
    pub fn take_names(&self, names: Engine) {
        let handles: Vec<u32> = lock(&self.open).values().copied().collect();
        let mut engine = self.change();
        engine.take_names(names);
        handles.into_iter().for_each(|h| engine.learn_chunklist(h));
        drop(engine);
        lock(&self.lists).clear();
    }

    /// Loads the English texts of the game, for the code of scripts.
    pub fn load_english(&self) {
        crate::scripts::load_texts(self);
    }

    pub(crate) fn load_texts(&self, id: &ArchiveId) -> Result<usize> {
        let h = self.handle(id)?;
        let texts = self.engine().read_texts(h)?;
        Ok(self.change().add_texts(texts))
    }

    fn disk(&self, path: &str) -> PathBuf {
        let (name, rest) = path.split_once('/').unwrap_or((path, ""));
        let roots = self.roots.read().unwrap();
        let root = roots.iter().find(|r| r.name == name).map(|r| r.path.clone()).unwrap_or_default();
        // a file stays the same path, where an empty part would add a slash
        if rest.is_empty() { root } else { root.join(rest) }
    }

    /// Where this is on the computer. For something in an archive, that is the archive.
    pub fn on_disk(&self, item: &Item) -> PathBuf {
        let path = match (&item.file, &item.place) {
            (Some(FileId::Disk(disk) | FileId::StoreTexture(disk, _)), _) | (_, Some(Place::Store(disk))) => disk,
            (Some(FileId::Entry(id, _)), _) | (_, Some(Place::Archive(id, _))) => &*id.disk,
            (_, Some(Place::Folder(path))) => path,
            _ => "",
        };
        // Explorer only knows paths with the slashes of Windows
        self.disk(path).components().collect()
    }

    /// The number of an archive in the engine, which opens it the first time.
    pub fn handle(&self, id: &ArchiveId) -> Result<u32> {
        if let Some(h) = lock(&self.open).get(id) {
            return Ok(*h);
        }
        let archive = match id.chain.split_last() {
            None => {
                let source = FileSource::open(&self.disk(&id.disk))?;
                let size = std::fs::metadata(self.disk(&id.disk))?.len();
                self.engine().read_archive(Arc::new(source), size, id.disk.to_string())?
            }
            Some((last, before)) => {
                let parent = self.handle(&ArchiveId { disk: id.disk.clone(), chain: before.to_vec() })?;
                self.engine().read_nested(parent, *last)?
            }
        };
        let mut open = lock(&self.open);
        // another thread can have been faster
        if let Some(h) = open.get(id) {
            return Ok(*h);
        }
        let mut engine = self.change();
        let h = engine.add(archive);
        engine.learn_chunklist(h);
        open.insert(id.clone(), h);
        let known = engine.exe().known_ivs();
        if engine.keys().is_some() && self.known.fetch_max(known, Ordering::Relaxed) < known {
            // without it, the next start only needs the executable again
            let _ = engine.key_file().map(|k| save(&key_path(), &k));
        }
        Ok(h)
    }

    /// Every file of an archive, without those of the archives inside it.
    pub fn entries(&self, id: &ArchiveId) -> Result<Arc<Vec<Entry>>> {
        if let Some(list) = lock(&self.lists).get(id) {
            return Ok(list.clone());
        }
        let h = self.handle(id)?;
        let engine = self.engine();
        let archive = engine.archive(h)?;
        let rows = engine.rows(archive).enumerate().map(|(i, r)| {
            let base = r.name.map_or_else(|| format!("{:016x}", r.entry.name), str::to_owned);
            Entry {
                index: i as u32,
                name: r.ext.map_or(base.clone(), |x| format!("{base}.{x}")).into(),
                hash: r.entry.name,
                ty: r.entry.ty,
                size: r.entry.size as u64,
                stored: r.entry.stored as u64,
                virt: r.entry.virt,
                codec: r.codec,
                encrypted: r.entry.cipher.is_some(),
                nested: r.nested,
                is_named: r.name.is_some(),
                hash32: r.entry.hash32,
                offset: r.entry.offset,
                chunks: r.entry.chunks.len(),
                chunk_format: r.entry.chunk_fmt,
            }
        });
        let list = Arc::new(rows.collect::<Vec<_>>());
        lock(&self.lists).insert(id.clone(), list.clone());
        Ok(list)
    }

    pub fn archive_info(&self, id: &ArchiveId) -> Result<ArchiveInfo> {
        let h = self.handle(id)?;
        let engine = self.engine();
        let a = engine.archive(h)?;
        let head = &a.header;
        Ok(ArchiveInfo {
            id: head.id(),
            entries: a.entries.len(),
            size: a.len,
            crypt: head.crypt(),
            toc_size: head.toc_size(),
            columns: a.columns.len(),
            is_signed: a.toc_chunks.iter().any(|c| c.0 == 6),
            platform: a.platform.name,
        })
    }

    /// What is wrong with the signature of an archive. Nothing means that it is as the game made it.
    pub fn verify(&self, id: &ArchiveId) -> Result<Vec<String>> {
        let h = self.handle(id)?;
        Ok(self.engine().verify(h)?.0)
    }

    fn store(&self, disk: &Arc<str>) -> Result<Arc<rpfcore::ttpf::Store>> {
        let h = self.store_handle(disk)?;
        Ok(self.engine().store(h)?.clone())
    }

    fn store_handle(&self, disk: &Arc<str>) -> Result<u32> {
        if let Some(h) = lock(&self.stores).get(disk) {
            return Ok(*h);
        }
        let path = self.disk(disk);
        let store = rpfcore::ttpf::Store::open(Arc::new(FileSource::open(&path)?), std::fs::metadata(&path)?.len())?;
        let mut stores = lock(&self.stores);
        // another thread can have been faster
        Ok(*stores.entry(disk.clone()).or_insert_with(|| self.change().add_store(store)))
    }

    /// Opens all texture stores of the game, which models need for their textures.
    pub fn open_stores(&self) -> Result<usize> {
        let mut found = Vec::new();
        let mut todo: Vec<String> = self.game_folders().into_iter().map(|at| format!("{at}/data/ttdb")).collect();
        found.extend(self.folder("").unwrap_or_default().into_iter().filter_map(|x| if let Some(Place::Store(disk)) = x.place { Some(disk) } else { None }));
        while let Some(at) = todo.pop() {
            for x in self.folder(&at).unwrap_or_default() {
                match x.place {
                    Some(Place::Folder(at)) => todo.push(at),
                    Some(Place::Store(disk)) => found.push(disk),
                    _ => {}
                }
            }
        }
        found.sort();
        found.iter().try_for_each(|disk| self.store(disk).map(drop))?;
        Ok(found.len())
    }

    pub fn list(&self, place: &Place) -> Result<Vec<Item>> {
        let mut out = match place {
            Place::Folder(at) => self.folder(at)?,
            Place::Archive(id, at) => self.in_archive(id, at)?,
            Place::Store(disk) => self.in_store(disk)?,
        };
        if !matches!(place, Place::Folder(at) if at.is_empty()) {
            out.sort_by(|a, b| (a.kind == Kind::File, !a.is_named).cmp(&(b.kind == Kind::File, !b.is_named)).then_with(|| crate::natural(&a.name, &b.name)));
        }
        Ok(out)
    }

    /// The folders in this place that have no folder or archive in them.
    pub fn leaves(&self, place: &Place) -> Vec<Place> {
        let is_opened = |name: &str| is_archive(name) || is_store(name);
        match place {
            Place::Folder(_) => {
                let has_more = |path: &str| std::fs::read_dir(self.disk(path)).is_ok_and(|list| list.flatten().any(|x| x.file_type().is_ok_and(|t| t.is_dir()) || is_opened(&x.file_name().to_string_lossy())));
                let folders = self.list(place).unwrap_or_default().into_iter().filter(|i| i.kind == Kind::Folder).filter_map(|i| i.place);
                folders.filter(|p| matches!(p, Place::Folder(path) if !has_more(path))).collect()
            }
            Place::Archive(id, at) => {
                let start = if at.is_empty() { String::new() } else { format!("{at}/") };
                let Ok(list) = self.entries(id) else { return Vec::new() };
                let mut folders: BTreeMap<&str, bool> = BTreeMap::new();
                for (folder, inside) in list.iter().filter_map(|e| e.name.strip_prefix(start.as_str())?.split_once('/')) {
                    *folders.entry(folder).or_default() |= inside.contains('/') || is_opened(inside);
                }
                folders.into_iter().filter(|f| !f.1).map(|(name, _)| Place::Archive(id.clone(), format!("{start}{name}"))).collect()
            }
            Place::Store(_) => Vec::new(),
        }
    }

    /// The whole path of a file in an archive, and what the archive says about it.
    pub fn item(&self, file: &FileId) -> Option<(String, Item)> {
        let FileId::Entry(id, entry) = file else { return None };
        let list = self.entries(id).ok()?;
        let e = list.iter().find(|e| e.index == *entry)?;
        let name = e.name.rsplit('/').next().unwrap_or(&e.name);
        Some((format!("{}/{}", self.path(&Place::Archive(id.clone(), String::new())), e.name), item_of(id, e, name)))
    }

    /// A path as people copy it. Parts in front of the name of what is open do not matter. Gives the place that it is in, or
    /// that it is, and the file when it is one.
    pub fn find(&self, path: &str) -> Result<(Place, Option<Item>)> {
        let path = path.trim().replace('\\', "/");
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        anyhow::ensure!(!parts.is_empty(), "type a path first");
        let roots = self.list(&Place::Folder(String::new()))?;
        let start = |name: &str| roots.iter().find(|r| r.name.eq_ignore_ascii_case(name));
        let mut why = anyhow::anyhow!("a path must start with something that is open, like {}", roots.first().map_or("the game folder", |r| &r.name));
        for (i, name) in parts.iter().enumerate() {
            let Some(root) = start(name) else { continue };
            match self.find_in(root, &parts[i + 1..]) {
                Ok(found) => return Ok(found),
                Err(e) => why = e,
            }
        }
        // a path from the game folder itself
        for root in &roots {
            if let Ok(found) = self.find_in(root, &parts) {
                return Ok(found);
            }
        }
        Err(why)
    }

    fn find_in(&self, root: &Item, parts: &[&str]) -> Result<(Place, Option<Item>)> {
        let mut at = root.clone();
        let mut before = Place::Folder(String::new());
        for name in parts {
            let Some(place) = at.place.clone() else { bail!("\"{}\" is a file, so there is nothing in it", at.name) };
            at = self.list(&place)?.into_iter().find(|x| x.is_named(name)).with_context(|| format!("there is no \"{name}\" in \"{}\"", at.name))?;
            before = place;
        }
        Ok(match at.place.clone() {
            Some(place) => (place, None),
            None => (before, Some(at)),
        })
    }

    /// The names on the way to a place, each with its own place.
    pub fn trail(&self, place: &Place) -> Vec<(String, Place)> {
        let mut out = Vec::new();
        let (disk, inside) = match place {
            Place::Folder(at) => (at.as_str(), None),
            Place::Store(disk) => (&**disk, None),
            Place::Archive(id, at) => (&*id.disk, Some((id, at))),
        };
        let mut path = String::new();
        for name in disk.split('/').filter(|n| !n.is_empty()) {
            path = join(&path, name);
            out.push((name.to_owned(), Place::Folder(path.clone())));
        }
        if let (Some(last), false) = (out.last_mut(), matches!(place, Place::Folder(_))) {
            last.1 = match inside {
                Some((id, _)) => Place::Archive(ArchiveId { disk: id.disk.clone(), chain: Vec::new() }, String::new()),
                None => place.clone(),
            };
        }
        let Some((id, at)) = inside else { return out };
        fn add(out: &mut Vec<(String, Place)>, id: &ArchiveId, names: &str) {
            let mut folder = String::new();
            for name in names.split('/').filter(|n| !n.is_empty()) {
                folder = join(&folder, name);
                out.push((name.to_owned(), Place::Archive(id.clone(), folder.clone())));
            }
        }
        let mut parent = ArchiveId { disk: id.disk.clone(), chain: Vec::new() };
        for i in &id.chain {
            let name = self.entries(&parent).ok().and_then(|l| l.get(*i as usize).map(|e| e.name.clone())).unwrap_or_else(|| "?".into());
            let (folders, own) = name.rsplit_once('/').unwrap_or(("", &name));
            add(&mut out, &parent, folders);
            parent.chain.push(*i);
            out.push((own.to_owned(), Place::Archive(parent.clone(), String::new())));
        }
        add(&mut out, id, at);
        out
    }

    /// The path of a place, as `find` reads it.
    pub fn path(&self, place: &Place) -> String {
        self.trail(place).into_iter().map(|t| t.0).collect::<Vec<_>>().join("/")
    }

    fn disk_item(name: String, full: String, path: &Path) -> Item {
        let is_folder = path.is_dir();
        let disk: Arc<str> = full.as_str().into();
        let (kind, place, file) = match () {
            _ if is_folder => (Kind::Folder, Some(Place::Folder(full)), None),
            _ if is_archive(&name) => (Kind::Archive, Some(Place::Archive(ArchiveId { disk: disk.clone(), chain: Vec::new() }, String::new())), Some(FileId::Disk(disk))),
            _ if is_store(&name) => (Kind::Store, Some(Place::Store(disk.clone())), Some(FileId::Disk(disk))),
            _ => (Kind::File, None, Some(FileId::Disk(disk))),
        };
        let size = if is_folder { folder_size(path) } else { std::fs::metadata(path).map_or(0, |m| m.len()) };
        Item { name, kind, size, place, file, entry: None, texture: None, is_named: true }
    }

    fn folder(&self, at: &str) -> Result<Vec<Item>> {
        if at.is_empty() {
            return Ok(self.roots.read().unwrap().iter().map(|r| Self::disk_item(r.name.clone(), r.name.clone(), &r.path)).collect());
        }
        let path = self.disk(at);
        let list = std::fs::read_dir(&path).with_context(|| format!("reading {}", path.display()))?;
        Ok(list.flatten().map(|x| {
            let name = x.file_name().to_string_lossy().into_owned();
            Self::disk_item(name.clone(), join(at, &name), &x.path())
        }).collect())
    }

    // archives have no folders of their own, these come from the names
    fn in_archive(&self, id: &ArchiveId, at: &str) -> Result<Vec<Item>> {
        let list = self.entries(id)?;
        let start = if at.is_empty() { String::new() } else { format!("{at}/") };
        let mut folders: BTreeMap<&str, u64> = BTreeMap::new();
        let mut out = Vec::new();
        for e in list.iter() {
            let Some(rest) = e.name.strip_prefix(start.as_str()) else { continue };
            match rest.split_once('/') {
                Some((folder, _)) => *folders.entry(folder).or_default() += e.size,
                None => out.push(item_of(id, e, rest)),
            }
        }
        out.extend(folders.into_iter().map(|(name, size)| Item {
            name: name.to_owned(),
            kind: Kind::Folder,
            size,
            place: Some(Place::Archive(id.clone(), format!("{start}{name}"))),
            file: None,
            entry: None,
            texture: None,
            is_named: true,
        }));
        Ok(out)
    }

    fn in_store(&self, disk: &Arc<str>) -> Result<Vec<Item>> {
        let store = self.store(disk)?;
        let engine = self.engine();
        let items = store.textures.iter().enumerate().map(|(i, t)| {
            let name = engine.names().get(t.hash);
            Item {
                name: format!("{}.dds", name.map_or_else(|| format!("{:016x}", t.hash), str::to_owned)),
                kind: Kind::File,
                size: 0,
                place: None,
                file: Some(FileId::StoreTexture(disk.clone(), i as u32)),
                entry: None,
                texture: Some(StoreTexture {
                    hash: t.hash,
                    format: rpfcore::texture::dxgi_name(t.dxgi),
                    dxgi: t.dxgi,
                    width: t.width,
                    height: t.height,
                    levels: t.mips,
                    slices: t.array_size.max(1),
                    tile_mode: t.tile_mode,
                    is_cube: t.is_cube(),
                    is_volume: rpfcore::ttpf::is_volume(t),
                }),
                // the website does not put these at the end either
                is_named: true,
            }
        });
        Ok(items.collect())
    }

    /// Every file under a place with its path from there. Many archives are opened at the same time.
    pub fn walk(&self, place: &Place, how: Walk) -> Vec<(String, Item)> {
        self.walk_in(String::new(), place, &how)
    }

    fn walk_in(&self, at: String, place: &Place, how: &Walk) -> Vec<(String, Item)> {
        if (how.stop)() {
            return Vec::new();
        }
        let one = |item: Item| {
            let path = join(&at, &item.name);
            if (how.skip)(&path) {
                return Vec::new();
            }
            let go_in = match item.kind {
                Kind::Folder => how.deep,
                Kind::Archive => how.deep && (how.nested || item.entry.is_none()),
                Kind::Store => how.deep && how.stores,
                Kind::File => false,
            };
            let inside = item.place.as_ref().filter(|_| go_in).map(|p| self.walk_in(path.clone(), p, how));
            // an archive that stays closed is a file like the others
            let is_given = how.containers || inside.is_none() && item.file.is_some();
            is_given.then_some((path, item)).into_iter().chain(inside.into_iter().flatten()).collect::<Vec<_>>()
        };
        // one archive that can not be opened should not hide the others
        crate::guard(|| self.list(place)).unwrap_or_default().into_par_iter().flat_map_iter(one).collect()
    }

    /// The bytes as the archive stores them, still packed and encrypted.
    pub fn read_raw(&self, file: &FileId) -> Result<Vec<u8>> {
        let FileId::Entry(id, i) = file else { return self.read(file) };
        let h = self.handle(id)?;
        self.engine().read_raw(h, *i)
    }

    pub fn read(&self, file: &FileId) -> Result<Vec<u8>> {
        match file {
            FileId::Disk(path) => std::fs::read(self.disk(path)).with_context(|| format!("reading {path}")),
            FileId::Entry(id, i) => {
                let h = self.handle(id)?;
                self.engine().read(h, *i)
            }
            FileId::StoreTexture(disk, i) => {
                let h = self.store_handle(disk)?;
                self.engine().store_dds(h, *i)
            }
        }
    }

    /// What a file reads as. Sounds come as a list, and `sound` gives each of them.
    pub fn view(&self, file: &FileId) -> Result<Vec<Part>> {
        match file {
            FileId::Disk(path) => {
                let data = self.read(file)?;
                self.engine().view_bytes(&data, path, true)
            }
            FileId::Entry(id, i) => {
                let h = self.handle(id)?;
                self.engine().view_entry(h, *i, true)
            }
            FileId::StoreTexture(..) => Ok(Vec::new()),
        }
    }

    pub fn sound(&self, file: &FileId, at: usize) -> Result<Part> {
        rpfcore::view::sound(&self.read(file)?, at)
    }

    /// The textures of a texture dictionary, or the one texture of a store.
    pub fn textures(&self, file: &FileId) -> Result<Vec<TextureInfo>> {
        match file {
            FileId::Entry(id, i) => {
                let h = self.handle(id)?;
                let list = self.engine().textures(h, *i)?;
                Ok(list.iter().map(|t| TextureInfo { name: t.name.clone(), width: t.width, height: t.height, levels: t.levels, layers: t.depth.max(1), format: rpfcore::texture::dxgi_name(t.format.dxgi), kind: t.kind, bytes: t.data.len() as u64 }).collect())
            }
            FileId::StoreTexture(disk, i) => {
                let store = self.store(disk)?;
                let t = store.textures.get(*i as usize).context("no such texture")?;
                let name = self.engine().names().get(t.hash).map_or_else(|| format!("{:016x}", t.hash), str::to_owned);
                Ok(vec![TextureInfo { name, width: t.width, height: t.height, levels: t.mips as _, layers: t.array_size.max(1) as u32, format: rpfcore::texture::dxgi_name(t.dxgi), kind: if rpfcore::ttpf::is_volume(t) { 3 } else if t.is_cube() { 2 } else { 1 }, bytes: 0 }])
            }
            FileId::Disk(_) => bail!("this file holds no textures"),
        }
    }

    pub fn texture(&self, file: &FileId, texture: u32, layer: u32, level: u32) -> Result<Pixels> {
        match file {
            FileId::Entry(id, i) => {
                let h = self.handle(id)?;
                self.engine().texture_pixels(h, *i, texture, layer, level)
            }
            FileId::StoreTexture(disk, i) => {
                let h = self.store_handle(disk)?;
                self.engine().store_pixels(h, *i, layer, level)
            }
            FileId::Disk(_) => bail!("this file holds no textures"),
        }
    }

    pub fn texture_dds(&self, file: &FileId, texture: u32) -> Result<Vec<u8>> {
        let FileId::Entry(id, i) = file else { return self.read(file) };
        let h = self.handle(id)?;
        self.engine().texture_dds(h, *i, texture)
    }

    /// A 3D model, with the textures of all stores of the game.
    pub fn model(&self, file: &FileId) -> Result<Model> {
        let FileId::Entry(id, i) = file else { bail!("a model can only be opened from its archive") };
        let h = self.handle(id)?;
        self.open_stores()?;
        self.engine().model(h, *i)
    }
}

#[derive(Clone, Debug)]
pub struct TextureInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub layers: u32,
    pub format: &'static str,
    /// 1 for an array, 2 for a cube and 3 for a volume.
    pub kind: u8,
    pub bytes: u64,
}

fn item_of(id: &ArchiveId, e: &Entry, name: &str) -> Item {
    let place = e.nested.then(|| {
        let mut chain = id.chain.clone();
        chain.push(e.index);
        Place::Archive(ArchiveId { disk: id.disk.clone(), chain }, String::new())
    });
    Item { name: name.to_owned(), kind: if e.nested { Kind::Archive } else { Kind::File }, size: e.size, place, file: Some(FileId::Entry(id.clone(), e.index)), entry: Some(e.clone()), texture: None, is_named: e.is_named }
}
