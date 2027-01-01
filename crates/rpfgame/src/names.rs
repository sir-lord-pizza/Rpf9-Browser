use crate::natives::Natives;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rpfcore::Engine;
use rpfcore::meta::Format;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const MOST: u64 = 200 << 20;
const AUTO: u32 = 9;

/// What a list is for. The lists without one have the names of files and hashes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListKind {
    Natives,
    Types,
    Csharp,
    Labels,
}

/// A list of names that other people made. The website uses the same ones.
#[derive(Clone, Debug, Deserialize)]
pub struct NameList {
    pub id: String,
    pub label: String,
    pub description: String,
    pub homepage: String,
    pub urls: Vec<String>,
    pub format: u32,
    pub size: String,
    #[serde(default)]
    pub unconfirmed: bool,
    pub kind: Option<ListKind>,
    /// Off until someone turns it on.
    #[serde(default)]
    pub optional: bool,
}

/// Which lists someone uses, and their own ones.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NameChoice {
    /// The lists that are off, and the optional ones that are on.
    pub off: Vec<String>,
    pub on: Vec<String>,
    pub urls: Vec<String>,
    pub files: Vec<PathBuf>,
}

impl NameChoice {
    pub fn is_on(&self, list: &NameList) -> bool {
        if list.optional { self.on.contains(&list.id) } else { !self.off.contains(&list.id) }
    }

    pub fn set(&mut self, list: &NameList, is_on: bool) {
        let changed = if list.optional { &mut self.on } else { &mut self.off };
        changed.retain(|id| *id != list.id);
        if is_on == list.optional {
            changed.push(list.id.clone());
        }
    }
}

pub static NAME_LISTS: LazyLock<Vec<NameList>> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/names.json")).expect("our own list reads"));

#[derive(Deserialize)]
struct FileType {
    title: String,
    text: String,
}

static FILE_TYPES: LazyLock<HashMap<String, FileType>> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/filetypes.json")).expect("our own list reads"));

/// A title and an explanation for the files that end like this.
pub fn describe(ext: &str) -> Option<(&'static str, &'static str)> {
    FILE_TYPES.get(&ext.to_lowercase()).map(|t| (t.title.as_str(), t.text.as_str()))
}

/// Where this program keeps its own files.
pub fn data_dir() -> PathBuf {
    // macOS can empty its cache folder, and the keys and settings are in here too
    let folder = if cfg!(target_os = "macos") { dirs::data_local_dir() } else { dirs::cache_dir() };
    folder.unwrap_or_else(std::env::temp_dir).join("rpf9-browser")
}

fn own(url: &str) -> Option<&'static [u8]> {
    match url {
        "names/rpf9-browser-names.txt" => Some(include_bytes!("../../../public/names/rpf9-browser-names.txt")),
        "names/rpf9-browser-names-unsure.txt" => Some(include_bytes!("../../../public/names/rpf9-browser-names-unsure.txt")),
        _ => None,
    }
}

fn cache_file(url: &str) -> PathBuf {
    let hash = rpfcore::vicerpf::hash::name64(url);
    data_dir().join("names").join(format!("{hash:016x}"))
}

fn age(file: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(std::fs::metadata(file).ok()?.modified().ok()?).ok()
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).build().into();
    Ok(agent.get(url).call()?.body_mut().with_config().limit(MOST).read_to_vec()?)
}

/// A copy of today is good enough, and an old copy is better than none.
fn download(url: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = own(url) {
        return Ok(bytes.to_vec());
    }
    let file = cache_file(url);
    if age(&file).is_some_and(|age| age < DAY) {
        return unzip(std::fs::read(&file)?);
    }
    match fetch(url) {
        Ok(bytes) => {
            // without a copy it is downloaded again next time
            let part = file.with_extension(std::process::id().to_string());
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| std::fs::write(&part, &bytes)).and_then(|()| std::fs::rename(&part, &file));
            unzip(bytes)
        }
        Err(why) => std::fs::read(&file).map_err(|_| why).and_then(unzip),
    }
}

fn unzip(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if !bytes.starts_with(&[0x1F, 0x8B]) {
        return Ok(bytes);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out).context("unpacking a list")?;
    Ok(out)
}

/// What a list without a known form can be.
fn detect(text: &str) -> Vec<Format> {
    let head = text.trim_start();
    if head.starts_with('{') {
        return vec![Format::Json];
    }
    let is_row = |line: &str| line.split_once('\t').is_some_and(|(hash, _)| matches!(hash.trim_start_matches("0x"), h if h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit())));
    if head.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).take(2).any(is_row) {
        return vec![Format::Table];
    }
    vec![Format::Paths, Format::Words]
}

pub(crate) struct ScriptList {
    pub label: String,
    pub file: String,
    pub kind: ListKind,
    pub bytes: Vec<u8>,
}

/// Everything that the name lists gave.
pub struct Names {
    pub engine: Engine,
    /// How many names of files and of hashes there are.
    pub files: usize,
    pub hashes: usize,
    /// What went wrong, one sentence each.
    pub problems: Vec<String>,
}

fn gather(lists: Vec<&NameList>) -> Vec<(&NameList, &String, Result<Vec<u8>>)> {
    let jobs: Vec<_> = lists.into_iter().flat_map(|x| x.urls.iter().map(move |url| (x, url))).collect();
    jobs.into_par_iter().map(|(x, url)| (x, url, download(url))).collect()
}

impl Names {
    /// Downloads and reads the lists for files and hashes.
    pub fn load(choice: &NameChoice) -> Names {
        let mut out = Names { engine: Engine::default(), files: 0, hashes: 0, problems: Vec::new() };
        for (list, _, bytes) in gather(NAME_LISTS.iter().filter(|x| x.kind.is_none() && choice.is_on(x)).collect()) {
            out.add(&list.label, bytes, list.format);
        }
        for url in &choice.urls {
            out.add(url, download(url), AUTO);
        }
        for file in &choice.files {
            out.add(&file.display().to_string(), std::fs::read(file).map_err(Into::into).and_then(unzip), AUTO);
        }
        (out.files, out.hashes) = out.engine.finish_names();
        out
    }

    fn add(&mut self, label: &str, bytes: Result<Vec<u8>>, format: u32) {
        let text = bytes.map(|b| String::from_utf8_lossy(&b).into_owned());
        let read = text.and_then(|text| {
            let forms = if format == AUTO { detect(&text) } else { vec![Format::of(format)] };
            forms.into_iter().try_for_each(|f| self.engine.load_name_source(&text, f).map(drop))
        });
        if let Err(why) = read {
            self.problems.push(format!("The list \"{label}\" could not be loaded: {why:#}."));
        }
    }
}

/// The lists for scripts, and what went wrong.
pub(crate) fn script_lists(choice: &NameChoice) -> (Vec<ScriptList>, Vec<String>) {
    let (mut lists, mut problems) = (Vec::new(), Vec::new());
    for (list, url, bytes) in gather(NAME_LISTS.iter().filter(|x| x.kind.is_some() && choice.is_on(x)).collect()) {
        match bytes {
            Ok(bytes) => lists.push(ScriptList { label: list.label.split(':').next().unwrap_or_default().to_owned(), file: url.rsplit('/').next().unwrap_or(url).to_owned(), kind: list.kind.unwrap_or(ListKind::Types), bytes }),
            Err(why) => problems.push(format!("The list \"{}\" could not be loaded: {why:#}. Some names in the code are missing.", list.label)),
        }
    }
    // the types of the arguments in the list of OpenRage belong to its own names, so that list goes first
    lists.sort_by_key(|x: &ScriptList| !x.file.contains("merged"));
    (lists, problems)
}

pub(crate) fn natives_of(lists: &[ScriptList]) -> Natives {
    let mut natives = Natives::default();
    for list in lists.iter().filter(|x| x.kind == ListKind::Natives) {
        natives.add(&list.bytes, &list.label);
    }
    natives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_lists_read() {
        assert!(NAME_LISTS.iter().any(|x| x.kind == Some(ListKind::Csharp)) && NAME_LISTS.iter().any(|x| x.optional));
        assert!(NAME_LISTS.iter().flat_map(|x| &x.urls).all(|url| url.starts_with("https://") || own(url).is_some()));
        assert_eq!(describe("ZDR").unwrap().0, "Drawable (3D model)");
    }

    #[test]
    fn a_choice_only_keeps_what_is_different() {
        let (normal, optional) = (&NAME_LISTS[0], NAME_LISTS.iter().find(|x| x.optional).unwrap());
        let mut choice = NameChoice::default();
        assert!(choice.is_on(normal) && !choice.is_on(optional));
        (choice.set(normal, false), choice.set(optional, true));
        assert!(!choice.is_on(normal) && choice.is_on(optional));
        (choice.set(normal, true), choice.set(optional, false));
        assert!(choice.off.is_empty() && choice.on.is_empty());
    }

    #[test]
    fn the_form_of_a_list_is_found() {
        assert!(matches!(detect("{\"a\": 1}")[..], [Format::Json]));
        assert!(matches!(detect("# a\n0x12345678\tname\n")[..], [Format::Table]));
        assert!(matches!(detect("levels/a\nlevels/b\n")[..], [Format::Paths, Format::Words]));
    }
}
