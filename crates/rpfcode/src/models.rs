//! Lists of all vehicles, peds, weapons, attachments and objects, with their hash and their names. Someone else reads the
//! files, because the website and the desktop app do that in their own way.
use crate::regex;
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vicerpf_core::hash::{joaat, name64};

const DATA: &str = "packs.rpf/packs/base/data";
const PROPS: &str = "levels.rpf/levels/americas/props";
const TEXT: &str = "data.rpf/data/lang/american_final.rpf";
const TABLES: [&str; 4] = ["global", "idb_vehicle", "idb_weapon", "idb_weapon_mod"];
const VEHICLES: &str = "packs.rpf/packs/base/data/vehicles/vehicle_metadata.rpf";
const WEAPONS: &str = "packs.rpf/packs/base/data/weapons/weapon_metadata.rpf";
const KITS: &str = "packs.rpf/packs/base/data/character_kits_streamed.rpf";
const PEDS: &str = "packs.rpf/packs/base/data/metapeds.zmt";
/// The combined files repeat the others, and need a lot of memory.
const COMBINED: [&str; 3] = ["/lights.zmt", "/lights_and_vehicleinfo.zmt", "/vehiclecontent.zmt"];
const LODS: [&str; 6] = ["_hi", "_mid", "_lod", "_slod", "+hi", "+lo"];

const WEAPON_KINDS: [&str; 5] = ["CWeaponTypeData", "CWeaponSpecData", "CWeaponModTypeData", "CWeaponElementData", "CElementProfileData"];
const OBJECT_FIELDS: [&str; 5] = ["name", "name64", "drawableAssetName", "fragmentAssetName", "drawableDictionary64"];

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
    /// By the name of its list.
    pub fn named(name: &str) -> Option<Group> {
        GROUPS.iter().find(|g| g.1 == name).map(|g| g.0)
    }

    /// The folders and archives that a [`Maker`] has to know the files of.
    pub fn folders(self, with_files: bool) -> Vec<&'static str> {
        let data = match self {
            Group::Vehicles => vec![TEXT, VEHICLES],
            Group::Peds => vec![TEXT, DATA],
            Group::Weapons | Group::Attachments => vec![TEXT, WEAPONS],
            Group::Objects => vec![PROPS],
        };
        let mut out = data;
        for folder in self.models().iter().filter(|_| with_files) {
            if !out.contains(folder) {
                out.push(folder);
            }
        }
        out
    }

    fn models(self) -> &'static [&'static str] {
        match self {
            Group::Vehicles => &["levels.rpf/levels/americas/vehicles"],
            Group::Peds => &["packs.rpf/packs/base/models", "pack/core_restofworld/core_restofworld.rpf/characters/data"],
            Group::Weapons | Group::Attachments => &["data.rpf/models/weapons.rpf", PROPS],
            Group::Objects => &[PROPS],
        }
    }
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
    format!("(?i-u:{name}|_0x{:08x})", tag_hash(name))
}

fn tag_hash(name: &str) -> u32 {
    name.strip_prefix("_0x").filter(|h| h.len() == 8).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or_else(|| joaat(&name.to_lowercase()))
}

/// The texts between the start and the end of a tag.
fn inside(name: &str) -> Regex {
    regex(&format!("<{}>([^<]*)<", tag(name)))
}

fn all(re: &Regex, text: &str) -> Vec<String> {
    re.captures_iter(text).filter_map(|c| Some(c.get(1)?.as_str().to_owned())).collect()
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
    let is_start = |l: &&str| l.strip_prefix("      <").and_then(|l| l.split_once(" n=\"")).is_some_and(|l| tag_hash(l.0) == tag_hash(name) && !l.1.ends_with("/>"));
    let body = record.lines().skip_while(|l| !is_start(l)).skip(1).take_while(|l| !l.starts_with("      </"));
    body.filter_map(|l| Some(l.trim_start().strip_prefix("<Item>")?.split('<').next()?.to_owned())).collect()
}

/// Leaves out every element of a type, with everything in it.
fn without(xml: &str, name: &str) -> String {
    let (mut out, mut end) = (String::new(), None);
    for line in xml.lines() {
        if let Some(wanted) = &end {
            if line.starts_with(wanted) {
                end = None;
            }
            continue;
        }
        let rest = line.trim_start_matches(' ');
        let element = rest.strip_prefix('<').and_then(|l| l.split_once(" type=\"")).filter(|l| l.1.split_once('"').is_some_and(|t| tag_hash(t.0) == tag_hash(name) && t.1 == ">"));
        match element {
            Some((tag, _)) => end = Some(format!("{}</{tag}>", &line[..line.len() - rest.len()])),
            None => {
                out += line;
                out.push('\n');
            }
        }
    }
    out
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

/// A file that the game has.
pub struct File {
    pub path: String,
    /// The long hash of its name.
    pub hash: u64,
}

/// Files that have to be read before the work goes on.
pub struct Batch {
    pub what: &'static str,
    /// The places of these files in the list that the maker got.
    pub files: Vec<usize>,
}

/// What a list needs from one file.
pub enum Found {
    Records(Vec<String>),
    Texts(Vec<(u32, String)>),
    Models(Vec<u64>),
}

/// Makes one list. Ask for the `next` files, read them, `pick` what is needed from each text, and `give` that back. After the
/// last batch, `finish` makes the list. `pick` changes nothing, so many threads can do it at the same time.
pub struct Maker {
    group: Group,
    files: Vec<File>,
    /// Without these, the list has no files.
    models: Option<Models>,
    step: usize,
    texts: HashMap<u32, String>,
    records: Vec<Vec<String>>,
    /// The models of each file with outfits.
    outfits: HashMap<u64, Vec<u64>>,
    left_out: BTreeSet<String>,
    out: Vec<(String, Entry)>,
    /// The place in `out` of each hash.
    places: HashMap<String, usize>,
}

/// A list that is ready.
pub struct List {
    pub models: usize,
    pub json: String,
    /// Vehicles whose hash can not be known.
    pub left_out: Vec<String>,
}

impl Maker {
    /// `files` are those in `Group::folders`, with everything in the archives inside them.
    pub fn new(group: Group, with_files: bool, files: Vec<File>) -> Maker {
        let models = with_files.then(|| {
            let mut out = Models::default();
            let is_in = |f: &&File| group.models().iter().any(|m| f.path.strip_prefix(m).is_some_and(|rest| rest.starts_with('/')));
            for f in files.iter().filter(is_in).filter(|f| [".zdr", ".zft", ".zdd"].iter().any(|e| f.path.to_lowercase().ends_with(e))) {
                let stem = stem(&f.path);
                out.stems.insert(f.hash, stem.clone());
                out.by_stem.entry(stem).or_default().push(f.path.clone());
            }
            out
        });
        Maker { group, files, models, step: 0, texts: HashMap::new(), records: Vec::new(), outfits: HashMap::new(), left_out: BTreeSet::new(), out: Vec::new(), places: HashMap::new() }
    }

    fn those(&self, folder: &str, fits: impl Fn(&str) -> bool) -> Vec<usize> {
        let is_in = |path: &str| path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        (0..self.files.len()).filter(|i| is_in(&self.files[*i].path) && fits(&self.files[*i].path)).collect()
    }

    pub fn path(&self, file: usize) -> &str {
        &self.files[file].path
    }

    /// The files to read now, or nothing when everything is there.
    pub fn next(&mut self) -> Result<Option<Batch>> {
        self.step += 1;
        // objects have no names that players see
        let step = self.step + usize::from(self.group == Group::Objects);
        let batch = |what, files| Ok(Some(Batch { what, files }));
        match (step, self.group) {
            (1, _) => batch("Reading the names that players see", self.those(TEXT, |p| TABLES.contains(&p.rsplit('/').next().and_then(|n| n.split('.').next()).unwrap_or_default().to_lowercase().as_str()))),
            (2, Group::Vehicles) => batch("Reading vehicles", self.those(VEHICLES, |p| p.ends_with(".zmt") && !COMBINED.iter().any(|c| p.ends_with(c)))),
            (2, Group::Peds) => {
                let list = self.those(PEDS, |_| true);
                ensure!(!list.is_empty(), "The list of peds (metapeds.zmt) is not in packs.rpf.");
                batch("Reading peds", list)
            }
            (2, Group::Weapons | Group::Attachments) => batch("Reading weapons", self.those(WEAPONS, |p| p.ends_with(".zmt"))),
            (2, Group::Objects) => batch("Reading objects", self.those(PROPS, |p| p.ends_with(".ztyp"))),
            (3, Group::Peds) if self.models.is_some() => {
                let wanted: BTreeSet<u64> = self.records.iter().flatten().map(|r| file_hash(field(r, "ModelName64"))).collect();
                batch("Reading the outfits of peds", self.those(KITS, |_| true).into_iter().filter(|i| wanted.contains(&self.files[*i].hash)).collect())
            }
            _ => Ok(None),
        }
    }

    /// Takes what the list needs out of the text of a file.
    pub fn pick(&self, file: usize, text: &str) -> Found {
        let path = &self.files[file].path;
        if path.starts_with(TEXT) {
            let all = serde_json::from_str::<Map<String, Value>>(text).unwrap_or_default();
            return Found::Texts(all.into_iter().filter_map(|(k, v)| Some((hash_of(&k), v.as_str()?.to_owned()))).collect());
        }
        if path.starts_with(KITS) {
            return Found::Models(all(&inside("Drawable"), text).iter().map(|n| file_hash(n)).collect());
        }
        Found::Records(match self.group {
            Group::Vehicles => records(text, &["CVehicleTypeData", "CVehicleSpecData"]),
            Group::Peds => records(text, &["CPedModelInfo__InitData"]),
            Group::Weapons | Group::Attachments => records(text, &WEAPON_KINDS),
            Group::Objects => {
                let kinds = ["CBaseArchetypeDef", "CTimeArchetypeDef", "CMloArchetypeDef"].map(tag_hash);
                // only a few fields of each are needed, and there are many
                let short = |r: String| r.lines().take(1).chain(r.lines().filter(|l| OBJECT_FIELDS.iter().any(|f| find(l, f).is_some()))).fold(String::new(), |all, l| all + l + "\n");
                records_where(text, &|name| name.to_lowercase().ends_with("archetypedef") || kinds.contains(&tag_hash(name))).into_iter().map(short).collect()
            }
        })
    }

    /// Gives back what was picked, in the order of the batch.
    pub fn give(&mut self, file: usize, found: Found) {
        match found {
            Found::Texts(list) => self.texts.extend(list),
            Found::Models(list) => drop(self.outfits.insert(self.files[file].hash, list)),
            Found::Records(list) => self.records.push(list),
        }
    }

    pub fn finish(mut self) -> Result<List> {
        let (records, texts, models) = (std::mem::take(&mut self.records).into_iter().flatten().collect(), std::mem::take(&mut self.texts), self.models.take());
        match self.group {
            Group::Vehicles => self.vehicles(records, &texts, models.as_ref()),
            Group::Peds => self.peds(records, &texts, models.as_ref()),
            Group::Weapons => self.weapons(records, &texts, models.as_ref()),
            Group::Attachments => self.attachments(records, &texts, models.as_ref()),
            Group::Objects => self.objects(records, models.as_ref()),
        }?;
        let mut out = self.out;
        out.sort_by(|(a, x), (b, y)| (x.model_name.is_empty(), &x.model_name, a).cmp(&(y.model_name.is_empty(), &y.model_name, b)));
        ensure!(!out.is_empty(), "nothing was found. The name lists are needed for this, so check that they are on.");
        Ok(List { models: out.len(), json: serde_json::to_string_pretty(&Listed(out))?, left_out: self.left_out.into_iter().collect() })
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

    fn vehicles(&mut self, found: Vec<String>, texts: &Texts, models: Option<&Models>) -> Result<()> {
        let (types, specs): (Vec<String>, Vec<String>) = found.into_iter().partition(|r| is_type(r, "CVehicleTypeData"));
        let mut items: HashMap<u32, Vec<String>> = HashMap::new();
        for r in specs.iter().filter(|r| !field(r, "gameName").is_empty()) {
            items.entry(hash_of(field(r, "gameName"))).or_default().push(field(r, "itemId").to_owned());
        }
        let mut owned: HashMap<String, Vec<String>> = HashMap::new();
        if let Some(models) = models {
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
            let actual = labels.filter_map(|l| text_of(texts, l)).next().unwrap_or_default();
            let files = models.is_some().then(|| {
                let mut list = owned.get(&name.to_lowercase()).cloned().unwrap_or_default();
                list.sort();
                list
            });
            self.add_model(name, name, actual, files);
        }
        Ok(())
    }

    fn peds(&mut self, found: Vec<String>, texts: &Texts, models: Option<&Models>) -> Result<()> {
        for r in &found {
            let name = name_of(r, "ModelName64")?;
            let files = models.map(|m| m.of(self.outfits.get(&file_hash(name)).into_iter().flatten().copied()));
            let actual = text_of(texts, field(r, "DiscoverableName")).unwrap_or_default();
            self.add_model(name, name_of(r, "Name")?, actual, files);
        }
        Ok(())
    }

    fn weapons(&mut self, found: Vec<String>, texts: &Texts, models: Option<&Models>) -> Result<()> {
        let d = WeaponData::new(found)?;
        let element = inside("Element");
        for r in &d.types {
            let name = name_of(r, "Name")?;
            let variants: Vec<(&str, &str, &str)> = d.specs.iter().filter(|s| hash_of(field(s, "WeaponType")) == hash_of(name)).map(|s| (field(s, "Name"), text_of(texts, field(s, "Name")).unwrap_or_default(), field(s, "ElementProfile"))).collect();
            let named = || variants.iter().filter(|v| !v.1.is_empty());
            let main = named().find(|v| v.0.to_lowercase().ends_with("_default")).or(named().next());
            let files = models.map(|m| {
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

    fn attachments(&mut self, found: Vec<String>, texts: &Texts, models: Option<&Models>) -> Result<()> {
        let d = WeaponData::new(found)?;
        let option = regex(&format!(r#"<Item type="{}">([\s\S]*?)<{}"#, tag("CElementProfileOption"), tag("Variants")));
        let and = regex(&tag("CElementProfileConditionAnd"));
        let (element, mods) = (inside("Element"), inside("Mod"));
        // a part that needs two attachments belongs to neither of them, unless there is nothing better
        let (mut alone, mut together): (HashMap<u32, BTreeSet<u64>>, HashMap<u32, BTreeSet<u64>>) = Default::default();
        for text in d.profiles.values().flat_map(|p| all(&option, p)) {
            let condition = without(&text, "CElementProfileConditionNot");
            let Some(asset) = all(&element, &text).first().and_then(|e| d.assets.get(&hash_of(e))).copied().filter(|a| *a != 0) else { continue };
            let links = if and.is_match(&condition) { &mut together } else { &mut alone };
            for m in all(&mods, &condition) {
                links.entry(hash_of(&m)).or_default().insert(asset);
            }
        }
        for r in &d.mods {
            let name = name_of(r, "Name")?;
            let Some(parts) = alone.get(&hash_of(name)).or(together.get(&hash_of(name))) else { continue };
            let files = models.map(|m| m.of(parts.iter().copied()));
            self.add(hex(hash_of(name)), name, text_of(texts, name).unwrap_or_default(), None, files);
        }
        Ok(())
    }

    fn objects(&mut self, found: Vec<String>, models: Option<&Models>) -> Result<()> {
        for r in &found {
            let assets = ["name64", "drawableAssetName", "fragmentAssetName", "drawableDictionary64"].map(|f| file_hash(field(r, f)));
            self.add_model(name_of(r, "name64")?, name_of(r, "name")?, "", models.map(|m| m.of(assets)));
        }
        Ok(())
    }
}

struct WeaponData {
    types: Vec<String>,
    specs: Vec<String>,
    mods: Vec<String>,
    assets: HashMap<u32, u64>,
    profiles: BTreeMap<u32, String>,
}

impl WeaponData {
    fn new(found: Vec<String>) -> Result<WeaponData> {
        let of = |kind: &str| found.iter().filter(|r| is_type(r, kind)).cloned().collect::<Vec<_>>();
        let named = |r: &String| anyhow::Ok(hash_of(name_of(r, "Name")?));
        Ok(WeaponData {
            types: of(WEAPON_KINDS[0]),
            specs: of(WEAPON_KINDS[1]),
            mods: of(WEAPON_KINDS[2]),
            assets: of(WEAPON_KINDS[3]).iter().map(|r| Ok((named(r)?, file_hash(field(r, "Asset"))))).collect::<Result<_>>()?,
            profiles: of(WEAPON_KINDS[4]).into_iter().map(|r| Ok((named(&r)?, r))).collect::<Result<_>>()?,
        })
    }
}

type Texts = HashMap<u32, String>;

fn text_of<'a>(texts: &'a Texts, name: &str) -> Option<&'a str> {
    (!name.is_empty()).then(|| texts.get(&hash_of(name))).flatten().map(String::as_str).filter(|t| !t.is_empty())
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

    #[test]
    fn an_element_goes_with_everything_in_it() {
        let xml = "  <a type=\"Keep\">\n    <b type=\"Gone\">\n      <Mod>x</Mod>\n    </b>\n    <Mod>y</Mod>\n  </a>\n";
        assert_eq!(all(&inside("Mod"), &without(xml, "Gone")), ["y"]);
    }

    #[test]
    fn a_list_asks_for_its_files_and_is_made_of_them() {
        let file = |path: &str| File { path: path.into(), hash: name64(&stem(path)) };
        let files = vec![file(&format!("{TEXT}/global.zldbmt")), file(&format!("{VEHICLES}/a.zmt")), file(&format!("{VEHICLES}/lights.zmt")), file("levels.rpf/levels/americas/vehicles/x.rpf/kamacho_hi.zft")];
        let mut m = Maker::new(Group::Vehicles, true, files);
        let item = |kind: &str, fields: &str| format!("    <Item type=\"{kind}\">\n{fields}    </Item>\n");
        let data = item("CVehicleTypeData", "      <modelName>kamacho</modelName>\n      <gameName>KAM</gameName>\n") + &item("CVehicleTypeData", "      <modelName>0x42DC813EB4C33611</modelName>\n");
        let mut read = Vec::new();
        while let Some(batch) = m.next().unwrap() {
            for i in batch.files {
                let found = m.pick(i, if i == 0 { "{\"KAM\": \"Kamacho\"}" } else { &data });
                m.give(i, found);
                read.push(i);
            }
        }
        assert_eq!(read, [0, 1]);
        let list = m.finish().unwrap();
        assert_eq!((list.models, list.left_out), (1, vec!["0x42DC813EB4C33611".to_owned()]));
        let json: Value = serde_json::from_str(&list.json).unwrap();
        assert_eq!(json["0x42DC813EB4C33611"]["ActualName"], "Kamacho");
        assert_eq!(json["0x42DC813EB4C33611"]["Files"][0], "levels.rpf/levels/americas/vehicles/x.rpf/kamacho_hi.zft");
    }
}
