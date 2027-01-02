//! Lists of all vehicles, peds, weapons, attachments and objects, with their hash and their names.
use crate::{Game, Item, Progress, Walk};
use anyhow::{Context, Result, ensure};
use fancy_regex::Regex;
use rayon::prelude::*;
use rpfcore::vicerpf::hash::{joaat, name64};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::Ordering;

const DATA: &str = "packs.rpf/packs/base/data";
const PROPS: &str = "levels.rpf/levels/americas/props";
const TEXT: &str = "data.rpf/data/lang/american_final.rpf";
const TABLES: [&str; 4] = ["global", "idb_vehicle", "idb_weapon", "idb_weapon_mod"];
const LODS: [&str; 6] = ["_hi", "_mid", "_lod", "_slod", "+hi", "+lo"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Vehicles,
    Peds,
    Weapons,
    Attachments,
    Objects,
}

/// Each kind with the name of its file, its title and what is in it.
pub const GROUPS: [(Group, &str, &str, &str); 5] = [
    (Group::Vehicles, "vehicles", "Vehicles", "Cars, boats, aircraft, bikes and trailers"),
    (Group::Peds, "peds", "Peds", "People and animals"),
    (Group::Weapons, "weapons", "Weapons", "Also the versions of each weapon"),
    (Group::Attachments, "attachments", "Weapon attachments", "Barrels, magazines, sights, grips and other parts"),
    (Group::Objects, "objects", "Objects", "Props. The game has no display names for these"),
];

impl Group {
    fn folders(self) -> &'static [&'static str] {
        match self {
            Group::Vehicles => &["levels.rpf/levels/americas/vehicles"],
            Group::Peds => &["packs.rpf/packs/base/models", "pack/core_restofworld/core_restofworld.rpf/characters/data"],
            Group::Weapons | Group::Attachments => &["data.rpf/models/weapons.rpf", PROPS],
            Group::Objects => &[PROPS],
        }
    }
}

pub struct Lists {
    pub models: usize,
    /// The name of each list with its JSON.
    pub files: Vec<(&'static str, String)>,
    pub failed: Vec<String>,
    /// Files that could not be read, and vehicles whose hash can not be known.
    pub skipped: usize,
    pub left_out: usize,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    model_name: String,
    actual_name: String,
    /// The short hash, for models that the game knows by the long one.
    #[serde(skip_serializing_if = "Option::is_none")]
    joaat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    variants: Option<Listed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Vec<String>>,
}

/// Entries by their hash, which keep their order in JSON.
struct Listed(Vec<(String, Entry)>);

impl Serialize for Listed {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(self.0.iter().map(|(hash, entry)| (hash, entry)))
    }
}

/// A name as the lists have it, or nothing for a hash.
fn shown(name: &str) -> String {
    if is_known(name) { name.to_lowercase() } else { String::new() }
}

struct File {
    path: String,
    hash: u64,
    item: Item,
}

fn is_known(name: &str) -> bool {
    !name.strip_prefix("0x").or(name.strip_prefix("0X")).is_some_and(|h| matches!(h.len(), 8 | 16) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn hash_of(name: &str) -> u32 {
    if is_known(name) { joaat(&name.to_lowercase()) } else { u64::from_str_radix(&name[2..], 16).unwrap_or(0) as u32 }
}

fn file_hash(name: &str) -> u64 {
    match name {
        "" => 0,
        _ if is_known(name) => name64(&name.to_lowercase()),
        _ => u64::from_str_radix(&name[2..], 16).unwrap_or(0),
    }
}

fn hex(hash: u32) -> String {
    format!("0x{hash:08X}")
}

/// Names in the XML come from lists that can change, so a tag can also be its hash.
fn tag(name: &str) -> String {
    format!("(?:{name}|_0x{:08x})", tag_hash(name))
}

fn tag_hash(name: &str) -> u32 {
    name.strip_prefix("_0x").filter(|h| h.len() == 8).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or_else(|| joaat(&name.to_lowercase()))
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a good pattern")
}

fn all(re: &Regex, text: &str) -> Vec<String> {
    re.captures_iter(text).filter_map(|c| Some(c.ok()?.get(1)?.as_str().to_owned())).collect()
}

/// The records of some types in the XML of a file.
fn records(xml: &str, types: &[&str]) -> Vec<String> {
    let types: Vec<u32> = types.iter().map(|t| tag_hash(t)).collect();
    records_where(xml, &|name| types.contains(&tag_hash(name)))
}

fn records_where(xml: &str, is_wanted: &dyn Fn(&str) -> bool) -> Vec<String> {
    const START: &str = "    <Item type=\"";
    let (mut out, mut held): (Vec<String>, Option<String>) = (Vec::new(), None);
    for line in xml.lines() {
        match &mut held {
            Some(text) if line == "    </Item>" => {
                out.push(std::mem::take(text));
                held = None;
            }
            Some(text) => {
                text.push_str(line);
                text.push('\n');
            }
            None => held = line.strip_prefix(START).and_then(|l| l.strip_suffix("\">")).filter(|name| is_wanted(name)).map(|_| format!("{}\n", line.trim())),
        }
    }
    out
}

fn is_type(record: &str, name: &str) -> bool {
    record.split('"').nth(1).is_some_and(|t| tag_hash(t) == tag_hash(name))
}

fn find<'a>(record: &'a str, name: &str) -> Option<&'a str> {
    let want = tag_hash(name);
    record.lines().filter_map(|l| l.strip_prefix("      <")).find_map(|l| {
        let (key, rest) = l.split_once('>')?;
        (!key.contains(' ') && tag_hash(key) == want).then(|| rest.split('<').next().unwrap_or(""))
    })
}

fn field<'a>(record: &'a str, name: &str) -> &'a str {
    find(record, name).unwrap_or("")
}

fn name_of<'a>(record: &'a str, name: &str) -> Result<&'a str> {
    find(record, name).with_context(|| format!("The game data has no field \"{name}\" where it should be, so this list would be wrong."))
}

fn list_items(record: &str, name: &str) -> Vec<String> {
    let body = pattern(&format!(r#"(?mi)^ {{6}}<({}) n="\d+">\n([\s\S]*?)^ {{6}}</\1>"#, tag(name)));
    let Some(body) = body.captures(record).ok().flatten().and_then(|c| Some(c.get(2)?.as_str().to_owned())) else { return Vec::new() };
    all(&pattern("<Item>([^<]*)<"), &body)
}

fn stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let name = name.rsplit_once('.').map_or(name.as_str(), |x| x.0);
    LODS.iter().find_map(|l| name.strip_suffix(l)).unwrap_or(name).to_owned()
}

/// The model files, by their name without the level of detail.
#[derive(Default)]
struct Models {
    by_stem: BTreeMap<String, Vec<String>>,
    stems: HashMap<u64, String>,
}

impl Models {
    fn of(&self, hashes: impl IntoIterator<Item = u64>) -> Vec<String> {
        let stems: BTreeSet<&String> = hashes.into_iter().filter(|h| *h != 0).filter_map(|h| self.stems.get(&h)).collect();
        let mut out: Vec<String> = stems.into_iter().flat_map(|s| self.by_stem[s].clone()).collect();
        out.sort();
        out
    }
}

struct Maker<'a> {
    game: &'a Game,
    /// The game folder that is open, as the start of a path.
    start: String,
    progress: &'a Progress,
    with_files: bool,
    skipped: BTreeSet<String>,
    left_out: BTreeSet<String>,
    out: Vec<(String, Entry)>,
    /// The place in `out` of each hash.
    places: HashMap<String, usize>,
}

impl Maker<'_> {
    fn step(&self, what: &str, done: usize, total: usize) -> Result<()> {
        ensure!(!self.progress.is_stopped(), "Stopped");
        self.progress.say(what);
        self.progress.done.store(done, Ordering::Relaxed);
        self.progress.total.store(total, Ordering::Relaxed);
        Ok(())
    }

    fn files(&self, path: &str) -> Result<Vec<File>> {
        let (place, _) = self.game.find(&format!("{}/{path}", self.start)).with_context(|| format!("{path} was not found. Folders are found by their name, so check that the name lists are on."))?;
        let files = self.game.walk(&place, Walk { stop: &|| self.progress.is_stopped(), ..Walk::default() });
        Ok(files.into_iter().filter_map(|(at, item)| Some(File { path: format!("{path}/{at}"), hash: item.entry.as_ref()?.hash, item })).collect())
    }

    fn xml(&self, file: &File) -> Result<String> {
        let id = file.item.file.as_ref().context("not a file")?;
        let part = crate::guard(|| self.game.view(id))?.into_iter().find(|p| p.kind == "text").context("no text")?;
        Ok(String::from_utf8_lossy(&part.bytes).into_owned())
    }

    /// What `pick` finds in each file. The order stays the same, whatever thread is first.
    fn read_all<T: Send>(&mut self, what: &str, files: &[&File], pick: impl Fn(&str) -> Vec<T> + Sync) -> Result<Vec<T>> {
        self.step(what, 0, files.len())?;
        let read = |f: &&File| {
            let found = if self.progress.is_stopped() { Err(f.path.clone()) } else { self.xml(f).map(|x| pick(&x)).map_err(|_| f.path.clone()) };
            self.progress.add_done();
            found
        };
        let found: Vec<Result<Vec<T>, String>> = files.par_iter().map(read).collect();
        ensure!(!self.progress.is_stopped(), "Stopped");
        let mut out = Vec::new();
        for f in found {
            match f {
                Ok(list) => out.extend(list),
                Err(path) => {
                    self.skipped.insert(path);
                }
            }
        }
        Ok(out)
    }

    fn models(&self, group: Group) -> Result<Option<Models>> {
        if !self.with_files {
            return Ok(None);
        }
        let mut out = Models::default();
        for (i, folder) in group.folders().iter().enumerate() {
            self.step("Looking for model files", i, group.folders().len())?;
            for f in self.files(folder)?.into_iter().filter(|f| matches!(f.item.ext().as_str(), "zdr" | "zft" | "zdd")) {
                let stem = stem(&f.path);
                out.stems.insert(f.hash, stem.clone());
                out.by_stem.entry(stem).or_default().push(f.path);
            }
        }
        Ok(Some(out))
    }

    /// The names that players see, by their hash.
    fn texts(&mut self) -> Result<HashMap<u32, String>> {
        let files: Vec<File> = self.files(TEXT)?.into_iter().filter(|f| TABLES.contains(&f.path.rsplit('/').next().and_then(|n| n.split('.').next()).unwrap_or_default().to_lowercase().as_str())).collect();
        let read = |text: &str| serde_json::from_str::<Map<String, Value>>(text).unwrap_or_default().into_iter().filter_map(|(k, v)| Some((hash_of(&k), v.as_str()?.to_owned()))).collect();
        Ok(self.read_all("Reading the names that players see", &files.iter().collect::<Vec<_>>(), read)?.into_iter().collect())
    }

    fn add(&mut self, hash: String, name: &str, actual: &str, short: Option<&str>, files: Option<Vec<String>>) {
        let entry = Entry { model_name: shown(name), actual_name: actual.to_owned(), joaat: short.map(|s| hex(hash_of(s))), variants: None, files };
        match self.places.get(&hash) {
            Some(at) => self.out[*at].1 = entry,
            None => {
                self.places.insert(hash.clone(), self.out.len());
                self.out.push((hash, entry));
            }
        }
    }

    // scripts and data have models by their long hash, and only some data by the short one
    fn add_model(&mut self, name: &str, short: &str, actual: &str, files: Option<Vec<String>>) {
        self.add(format!("0x{:016X}", file_hash(name)), name, actual, Some(short), files);
    }

    fn vehicles(&mut self) -> Result<()> {
        let texts = self.texts()?;
        let models = self.models(Group::Vehicles)?;
        // the combined files repeat the others
        let combined = ["/lights.zmt", "/lights_and_vehicleinfo.zmt", "/vehiclecontent.zmt"];
        let data = self.files(&format!("{DATA}/vehicles/vehicle_metadata.rpf"))?;
        let data: Vec<&File> = data.iter().filter(|f| f.path.ends_with(".zmt") && !combined.iter().any(|c| f.path.ends_with(c))).collect();
        let found = self.read_all("Reading vehicles", &data, |x| records(x, &["CVehicleTypeData", "CVehicleSpecData"]))?;
        let (types, specs): (Vec<String>, Vec<String>) = found.into_iter().partition(|r| is_type(r, "CVehicleTypeData"));
        let mut items: HashMap<u32, Vec<String>> = HashMap::new();
        for r in specs.iter().filter(|r| !field(r, "gameName").is_empty()) {
            items.entry(hash_of(field(r, "gameName"))).or_default().push(field(r, "itemId").to_owned());
        }
        let mut owned: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(models) = &models {
            let names: BTreeSet<String> = types.iter().map(|r| Ok(name_of(r, "modelName")?.to_lowercase())).collect::<Result<_>>()?;
            for (stem, paths) in &models.by_stem {
                let mut name = stem.as_str();
                while !name.is_empty() && !names.contains(name) {
                    name = name.rfind('_').map_or("", |i| &name[..i]);
                }
                if !name.is_empty() {
                    owned.entry(name.to_owned()).or_default().extend(paths.iter().cloned());
                }
            }
        }
        for r in &types {
            let (name, game) = (name_of(r, "modelName")?, field(r, "gameName"));
            if !is_known(name) {
                self.left_out.insert(name.to_owned());
                continue;
            }
            let more = items.get(&hash_of(game)).into_iter().flatten().map(String::as_str);
            let labels = [game, field(r, "_0x27B00DC1")].into_iter().chain(more);
            let actual = labels.filter_map(|l| text_of(&texts, l)).next().unwrap_or_default();
            let files = models.is_some().then(|| {
                let mut list = owned.get(&name.to_lowercase()).cloned().unwrap_or_default();
                list.sort();
                list
            });
            self.add_model(name, name, actual, files);
        }
        Ok(())
    }

    fn peds(&mut self) -> Result<()> {
        let texts = self.texts()?;
        let models = self.models(Group::Peds)?;
        let list = self.files(DATA)?.into_iter().find(|f| f.path == format!("{DATA}/metapeds.zmt")).context("The list of peds (metapeds.zmt) is not in packs.rpf.")?;
        let found = self.read_all("Reading peds", &[&list], |x| records(x, &["CPedModelInfo__InitData"]))?;
        let mut outfits: HashMap<u64, Vec<u64>> = HashMap::new();
        if models.is_some() {
            let wanted: BTreeSet<u64> = found.iter().map(|r| file_hash(field(r, "ModelName64"))).collect();
            let kits = self.files(&format!("{DATA}/character_kits_streamed.rpf"))?;
            let kits: Vec<&File> = kits.iter().filter(|k| wanted.contains(&k.hash)).collect();
            let drawable = pattern(&format!("(?i)<{}>([^<]*)<", tag("Drawable")));
            self.step("Reading the outfits of peds", 0, kits.len())?;
            let read = |k: &&File| {
                let list = self.xml(k).map(|x| all(&drawable, &x).iter().map(|n| file_hash(n)).collect()).unwrap_or_default();
                self.progress.add_done();
                (k.hash, list)
            };
            outfits = kits.par_iter().map(read).collect();
        }
        for r in &found {
            let name = name_of(r, "ModelName64")?;
            let files = models.as_ref().map(|m| m.of(outfits.get(&file_hash(name)).cloned().unwrap_or_default()));
            let actual = text_of(&texts, field(r, "DiscoverableName")).unwrap_or_default();
            self.add_model(name, name_of(r, "Name")?, actual, files);
        }
        Ok(())
    }

    fn weapon_data(&mut self) -> Result<WeaponData> {
        const KINDS: [&str; 5] = ["CWeaponTypeData", "CWeaponSpecData", "CWeaponModTypeData", "CWeaponElementData", "CElementProfileData"];
        let data = self.files(&format!("{DATA}/weapons/weapon_metadata.rpf"))?;
        let data: Vec<&File> = data.iter().filter(|f| f.path.ends_with(".zmt")).collect();
        let found = self.read_all("Reading weapons", &data, |x| records(x, &KINDS))?;
        let of = |kind: &str| found.iter().filter(|r| is_type(r, kind)).cloned().collect::<Vec<_>>();
        let named = |r: &String| anyhow::Ok(hash_of(name_of(r, "Name")?));
        Ok(WeaponData {
            types: of(KINDS[0]),
            specs: of(KINDS[1]),
            mods: of(KINDS[2]),
            assets: of(KINDS[3]).iter().map(|r| Ok((named(r)?, file_hash(field(r, "Asset"))))).collect::<Result<_>>()?,
            profiles: of(KINDS[4]).into_iter().map(|r| Ok((named(&r)?, r))).collect::<Result<_>>()?,
        })
    }

    fn weapons(&mut self) -> Result<()> {
        let texts = self.texts()?;
        let models = self.models(Group::Weapons)?;
        let d = self.weapon_data()?;
        let element = pattern(&format!("(?i)<{}>([^<]*)<", tag("Element")));
        for r in &d.types {
            let name = name_of(r, "Name")?;
            let variants: Vec<(&str, &str, &str)> = d.specs.iter().filter(|s| hash_of(field(s, "WeaponType")) == hash_of(name)).map(|s| (field(s, "Name"), text_of(&texts, field(s, "Name")).unwrap_or_default(), field(s, "ElementProfile"))).collect();
            let named = || variants.iter().filter(|v| !v.1.is_empty());
            let main = named().find(|v| v.0.to_lowercase().ends_with("_default")).or(named().next());
            let files = models.as_ref().map(|m| {
                let profiles = std::iter::once(field(r, "ElementProfile")).chain(variants.iter().map(|v| v.2));
                let more = profiles.filter_map(|p| d.profiles.get(&hash_of(p))).flat_map(|p| all(&element, p));
                m.of(list_items(r, "Elements").into_iter().chain(more).map(|e| d.assets.get(&hash_of(&e)).copied().unwrap_or(0)))
            });
            self.add(hex(hash_of(name)), name, main.map_or("", |v| v.1), None, files);
            if variants.len() < 2 {
                continue;
            }
            let list = variants.iter().map(|v| (hex(hash_of(v.0)), Entry { model_name: shown(v.0), actual_name: v.1.to_owned(), ..Entry::default() })).collect();
            let at = self.places[&hex(hash_of(name))];
            self.out[at].1.variants = Some(Listed(list));
        }
        Ok(())
    }

    fn attachments(&mut self) -> Result<()> {
        let texts = self.texts()?;
        let models = self.models(Group::Attachments)?;
        let d = self.weapon_data()?;
        let option = pattern(&format!(r#"(?i)<Item type="{}">([\s\S]*?)<{}"#, tag("CElementProfileOption"), tag("Variants")));
        let not = pattern(&format!(r#"(?mi)^( *)<(\w+) type="{}">[\s\S]*?^\1</\2>"#, tag("CElementProfileConditionNot")));
        let and = pattern(&format!("(?i){}", tag("CElementProfileConditionAnd")));
        let (element, mods) = (pattern(&format!("(?i)<{}>([^<]*)<", tag("Element"))), pattern(&format!("(?i)<{}>([^<]*)<", tag("Mod"))));
        // a part that needs two attachments belongs to neither of them, unless there is nothing better
        let (mut alone, mut together): (HashMap<u32, BTreeSet<u64>>, HashMap<u32, BTreeSet<u64>>) = Default::default();
        for text in d.profiles.values().flat_map(|p| all(&option, p)) {
            let condition = not.replace_all(&text, "");
            let Some(asset) = all(&element, &text).first().and_then(|e| d.assets.get(&hash_of(e))).copied().filter(|a| *a != 0) else { continue };
            let links = if and.is_match(&condition)? { &mut together } else { &mut alone };
            for m in all(&mods, &condition) {
                links.entry(hash_of(&m)).or_default().insert(asset);
            }
        }
        for r in &d.mods {
            let name = name_of(r, "Name")?;
            let Some(parts) = alone.get(&hash_of(name)).or(together.get(&hash_of(name))) else { continue };
            let files = models.as_ref().map(|m| m.of(parts.iter().copied()));
            self.add(hex(hash_of(name)), name, text_of(&texts, name).unwrap_or_default(), None, files);
        }
        Ok(())
    }

    fn objects(&mut self) -> Result<()> {
        let models = self.models(Group::Objects)?;
        let data = self.files(PROPS)?;
        let data: Vec<&File> = data.iter().filter(|f| f.path.ends_with(".ztyp")).collect();
        let kinds = ["CBaseArchetypeDef", "CTimeArchetypeDef", "CMloArchetypeDef"].map(tag_hash);
        let pick = |x: &str| records_where(x, &|name| name.ends_with("ArchetypeDef") || kinds.contains(&tag_hash(name)));
        let fields = |r: String| (field(&r, "name64").to_owned(), find(&r, "name").map(str::to_owned), find(&r, "name64").is_some(), ["name64", "drawableAssetName", "fragmentAssetName", "drawableDictionary64"].map(|f| file_hash(field(&r, f))));
        let found = self.read_all("Reading objects", &data, |x| pick(x).into_iter().map(fields).collect())?;
        for (name, short, is_there, assets) in found {
            ensure!(is_there, "The game data has no field \"name64\" where it should be, so this list would be wrong.");
            let files = models.as_ref().map(|m| m.of(assets));
            self.add_model(&name, &short.context("The game data has no field \"name\" where it should be.")?, "", files);
        }
        Ok(())
    }

    fn list(&mut self, group: Group) -> Result<Listed> {
        self.out.clear();
        self.places.clear();
        match group {
            Group::Vehicles => self.vehicles(),
            Group::Peds => self.peds(),
            Group::Weapons => self.weapons(),
            Group::Attachments => self.attachments(),
            Group::Objects => self.objects(),
        }?;
        let mut out = std::mem::take(&mut self.out);
        out.sort_by(|(a, x), (b, y)| (x.model_name.is_empty(), &x.model_name, a).cmp(&(y.model_name.is_empty(), &y.model_name, b)));
        ensure!(!out.is_empty(), "nothing was found. The name lists are needed for this, so check that they are on.");
        Ok(Listed(out))
    }
}

struct WeaponData {
    types: Vec<String>,
    specs: Vec<String>,
    mods: Vec<String>,
    assets: HashMap<u32, u64>,
    profiles: BTreeMap<u32, String>,
}

fn text_of<'a>(texts: &'a HashMap<u32, String>, name: &str) -> Option<&'a str> {
    (!name.is_empty()).then(|| texts.get(&hash_of(name))).flatten().map(String::as_str).filter(|t| !t.is_empty())
}

/// Makes a list for each of `groups`. One that fails does not stop the others.
pub fn model_lists(game: &Game, groups: &[Group], with_files: bool, progress: &Progress) -> Result<Lists> {
    let start = game.game_folders().into_iter().next().context("Open the whole game folder first.")?;
    let mut maker = Maker { game, start, progress, with_files, skipped: BTreeSet::new(), left_out: BTreeSet::new(), out: Vec::new(), places: HashMap::new() };
    let mut out = Lists { models: 0, files: Vec::new(), failed: Vec::new(), skipped: 0, left_out: 0 };
    for (group, id, _, _) in GROUPS.iter().filter(|g| groups.contains(&g.0)) {
        match maker.list(*group) {
            Ok(list) => {
                out.models += list.0.len();
                out.files.push((id, serde_json::to_string_pretty(&list)?));
            }
            Err(_) if progress.is_stopped() => anyhow::bail!("Stopped"),
            Err(why) => out.failed.push(format!("The list of {id} could not be made: {why:#}")),
        }
    }
    (out.skipped, out.left_out) = (maker.skipped.len(), maker.left_out.len());
    Ok(out)
}


#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<a>\n    <Item type=\"CWeaponTypeData\">\n      <Name>W_ONE</Name>\n      <Elements n=\"2\">\n        <Item>E1</Item>\n        <Item>0x12345678</Item>\n      </Elements>\n    </Item>\n    <Item type=\"Other\">\n      <Name>no</Name>\n    </Item>\n</a>";

    #[test]
    fn records_and_their_fields_are_read() {
        let found = records(XML, &["CWeaponTypeData"]);
        assert_eq!(found.len(), 1);
        assert_eq!((field(&found[0], "Name"), list_items(&found[0], "Elements")), ("W_ONE", vec!["E1".to_owned(), "0x12345678".to_owned()]));
        let by_hash = XML.replace("<Name>", &format!("<_0x{:08x}>", joaat("name")));
        assert_eq!(field(&records(&by_hash, &["CWeaponTypeData"])[0], "Name"), "W_ONE");
        assert!(name_of(&found[0], "nothing").is_err());
    }

    #[test]
    fn a_file_belongs_to_its_model() {
        assert_eq!([stem("a/Kamacho_hi.zft"), stem("a/b+lo.zdr"), stem("c.zdd")], ["kamacho", "b", "c"]);
        assert_eq!((hash_of("0x0000000A"), file_hash("")), (10, 0));
    }
}
