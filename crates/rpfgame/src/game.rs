use anyhow::{Context, Result, bail};
use rpfcore::view::Part;
use rpfcore::vicerpf::rpf::FileSource;
use rpfcore::{Engine, Model, Pixels};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};

pub const EXE: &str = "game_scarlett_master.exe";
const SCRIPT: u8 = 89;

/// An archive on disk, or one inside another archive. `chain` has the place of each next one in the one before it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArchiveId {
    /// The path from the game folder, with `/` in it.
    pub disk: Arc<str>,
    pub chain: Vec<u32>,
}

/// What can be opened as a list of files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A folder on disk, by its path from the game folder.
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
}

impl Item {
    pub fn ext(&self) -> &str {
        match self.file {
            Some(FileId::StoreTexture(..)) => "dds",
            _ => self.name.rsplit_once('.').map_or("", |x| x.1),
        }
    }

    /// By its name, or by the hash of it, which is all that some lists have.
    fn is_named(&self, name: &str) -> bool {
        let hash = || name.split('.').next().filter(|h| h.len() == 16).and_then(|h| u64::from_str_radix(h, 16).ok());
        self.name.eq_ignore_ascii_case(name) || self.entry.as_ref().is_some_and(|e| hash() == Some(e.hash))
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
}

impl Entry {
    pub fn is_script(&self) -> bool {
        self.ty == Some(SCRIPT) && !self.nested
    }
}

pub struct Game {
    root: PathBuf,
    engine: RwLock<Engine>,
    open: Mutex<HashMap<ArchiveId, u32>>,
    lists: Mutex<HashMap<ArchiveId, Arc<Vec<Entry>>>>,
    stores: Mutex<HashMap<Arc<str>, u32>>,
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

impl Game {
    /// Opens the folder that holds the game, and reads the keys from its executable.
    pub fn open(root: &Path) -> Result<Game> {
        let exe = root.join(EXE);
        anyhow::ensure!(exe.is_file(), "{EXE} is not in {}. Pick the folder that holds it.", root.display());
        let source = FileSource::open(&exe)?;
        let size = std::fs::metadata(&exe)?.len();
        let mut engine = Engine::default();
        engine.load_exe(&|at, len| rpfcore::vicerpf::rpf::Source::read_at(&source, at, len), size)?;
        Ok(Game { root: root.to_owned(), engine: RwLock::new(engine), open: Mutex::default(), lists: Mutex::default(), stores: Mutex::default() })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(|| self.root.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    pub fn engine(&self) -> RwLockReadGuard<'_, Engine> {
        self.engine.read().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self) -> std::sync::RwLockWriteGuard<'_, Engine> {
        self.engine.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Uses these names from now on. Lists that were made before have the old ones.
    pub fn take_names(&self, names: Engine) {
        let handles: Vec<u32> = self.open.lock().unwrap().values().copied().collect();
        let mut engine = self.change();
        engine.take_names(names);
        handles.into_iter().for_each(|h| engine.learn_chunklist(h));
        drop(engine);
        self.lists.lock().unwrap().clear();
    }

    /// Loads the English texts of the game, for the code of scripts.
    pub fn load_english(&self) {
        crate::scripts::load_texts(self);
    }

    pub(crate) fn load_texts(&self, id: &ArchiveId) -> Result<usize> {
        let h = self.handle(id)?;
        self.change().load_texts(h)
    }

    fn disk(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// The number of an archive in the engine, which opens it the first time.
    pub fn handle(&self, id: &ArchiveId) -> Result<u32> {
        if let Some(h) = self.open.lock().unwrap().get(id) {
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
        let mut open = self.open.lock().unwrap();
        // another thread can have been faster
        if let Some(h) = open.get(id) {
            return Ok(*h);
        }
        let mut engine = self.change();
        let h = engine.add(archive);
        engine.learn_chunklist(h);
        open.insert(id.clone(), h);
        Ok(h)
    }

    /// Every file of an archive, without those of the archives inside it.
    pub fn entries(&self, id: &ArchiveId) -> Result<Arc<Vec<Entry>>> {
        if let Some(list) = self.lists.lock().unwrap().get(id) {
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
            }
        });
        let list = Arc::new(rows.collect::<Vec<_>>());
        self.lists.lock().unwrap().insert(id.clone(), list.clone());
        Ok(list)
    }

    fn store(&self, disk: &Arc<str>) -> Result<Arc<rpfcore::ttpf::Store>> {
        let mut stores = self.stores.lock().unwrap();
        let h = match stores.get(disk) {
            Some(h) => *h,
            None => {
                let path = self.disk(disk);
                let (source, size) = (FileSource::open(&path)?, std::fs::metadata(&path)?.len());
                let h = self.change().open_store(Arc::new(source), size)?;
                stores.insert(disk.clone(), h);
                h
            }
        };
        Ok(self.engine().store(h)?.clone())
    }

    fn store_handle(&self, disk: &Arc<str>) -> Result<u32> {
        self.store(disk)?;
        Ok(self.stores.lock().unwrap()[disk])
    }

    /// Opens all texture stores of the game, which models need for their textures.
    pub fn open_stores(&self) -> Result<usize> {
        let mut found = Vec::new();
        let mut todo = vec!["data/ttdb".to_owned()];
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
        out.sort_by(|a, b| (a.kind, a.name.to_lowercase()).cmp(&(b.kind, b.name.to_lowercase())));
        Ok(out)
    }

    /// Finds a path as people copy it, with or without the name of the game folder in front. Gives the place that it is in, or
    /// that it is, and the file when it is one.
    pub fn find(&self, path: &str) -> Result<(Place, Option<Item>)> {
        let path = path.trim().replace('\\', "/");
        let mut rest: &str = path.trim_matches('/');
        let own = self.name();
        if rest.get(..own.len()).is_some_and(|p| p.eq_ignore_ascii_case(&own)) && matches!(rest.as_bytes().get(own.len()), None | Some(b'/')) {
            rest = rest[own.len()..].trim_start_matches('/');
        }
        let mut place = Place::Folder(String::new());
        while !rest.is_empty() {
            let (name, next) = rest.split_once('/').unwrap_or((rest, ""));
            let item = self.list(&place)?.into_iter().find(|x| x.is_named(name)).with_context(|| format!("there is no \"{name}\" in this path"))?;
            match &item.place {
                Some(inside) => place = inside.clone(),
                None if next.is_empty() => return Ok((place, Some(item))),
                None => bail!("\"{name}\" is a file, so there is nothing in it"),
            }
            rest = next;
        }
        Ok((place, None))
    }

    fn folder(&self, at: &str) -> Result<Vec<Item>> {
        let path = self.disk(at);
        let mut out = Vec::new();
        for x in std::fs::read_dir(&path).with_context(|| format!("reading {}", path.display()))? {
            let x = x?;
            let meta = x.metadata()?;
            let name = x.file_name().to_string_lossy().into_owned();
            let full = join(at, &name);
            let item = |kind, place, file| Item { name: name.clone(), kind, size: if meta.is_dir() { 0 } else { meta.len() }, place, file, entry: None };
            let disk: Arc<str> = full.as_str().into();
            out.push(if meta.is_dir() {
                item(Kind::Folder, Some(Place::Folder(full)), None)
            } else if is_archive(&name) {
                item(Kind::Archive, Some(Place::Archive(ArchiveId { disk: disk.clone(), chain: Vec::new() }, String::new())), Some(FileId::Disk(disk)))
            } else if is_store(&name) {
                item(Kind::Store, Some(Place::Store(disk.clone())), Some(FileId::Disk(disk)))
            } else {
                item(Kind::File, None, Some(FileId::Disk(disk)))
            });
        }
        Ok(out)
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
        }));
        Ok(out)
    }

    fn in_store(&self, disk: &Arc<str>) -> Result<Vec<Item>> {
        let store = self.store(disk)?;
        let engine = self.engine();
        let items = store.textures.iter().enumerate().map(|(i, t)| Item {
            name: engine.names().get(t.hash).map_or_else(|| format!("{:016x}", t.hash), str::to_owned),
            kind: Kind::File,
            size: 0,
            place: None,
            file: Some(FileId::StoreTexture(disk.clone(), i as u32)),
            entry: None,
        });
        Ok(items.collect())
    }

    /// Every file under a place with its path from there. Gives up when `stop` says so.
    pub fn walk(&self, place: &Place, into_archives: bool, stop: &dyn Fn() -> bool) -> Vec<(String, Item)> {
        let mut out = Vec::new();
        let mut todo = vec![(String::new(), place.clone())];
        while let Some((at, place)) = todo.pop() {
            if stop() {
                break;
            }
            // one archive that can not be opened should not hide the others
            for item in self.list(&place).unwrap_or_default() {
                let path = join(&at, &item.name);
                let go_in = match item.kind {
                    Kind::Folder => true,
                    Kind::Archive => into_archives,
                    Kind::Store | Kind::File => false,
                };
                match &item.place {
                    Some(place) if go_in => todo.push((path, place.clone())),
                    _ => out.push((path, item)),
                }
            }
        }
        out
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
                Ok(list.iter().map(|t| TextureInfo { name: t.name.clone(), width: t.width, height: t.height, levels: t.levels, layers: t.depth.max(1), format: rpfcore::texture::dxgi_name(t.format.dxgi) }).collect())
            }
            FileId::StoreTexture(disk, i) => {
                let store = self.store(disk)?;
                let t = store.textures.get(*i as usize).context("no such texture")?;
                let name = self.engine().names().get(t.hash).map_or_else(|| format!("{:016x}", t.hash), str::to_owned);
                Ok(vec![TextureInfo { name, width: t.width, height: t.height, levels: t.mips as _, layers: t.array_size.max(1) as u32, format: rpfcore::texture::dxgi_name(t.dxgi) }])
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

    /// A 3D model, with the textures of all stores of the game.
    pub fn model(&self, file: &FileId) -> Result<Model> {
        let FileId::Entry(id, i) = file else { bail!("a model can only be opened from its archive") };
        let h = self.handle(id)?;
        self.open_stores()?;
        self.engine().model(h, *i)
    }
}

pub struct TextureInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub layers: u32,
    pub format: &'static str,
}

fn item_of(id: &ArchiveId, e: &Entry, name: &str) -> Item {
    let place = e.nested.then(|| {
        let mut chain = id.chain.clone();
        chain.push(e.index);
        Place::Archive(ArchiveId { disk: id.disk.clone(), chain }, String::new())
    });
    Item { name: name.to_owned(), kind: if e.nested { Kind::Archive } else { Kind::File }, size: e.size, place, file: Some(FileId::Entry(id.clone(), e.index)), entry: Some(e.clone()) }
}
