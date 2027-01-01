use crate::names::{self, ListKind, NameChoice, ScriptList};
use crate::natives::Natives;
use crate::{ArchiveId, FileId, Game, Kind, Place, Progress};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use regex::{Captures, Regex};
use rpfcore::constants;
use rpfcore::vicerpf::hash::{joaat, name64};
use rpfcs::kept::{self, Calls, Kept};
use rpfcs::session::{ListKind as CsKind, Session, Text, with_threads};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

/// The texts of the game in English.
const TEXTS: [(&str, &str); 3] = [("data.rpf", "american_final.rpf"), ("pack/story000/story000.rpf", "american_story000.rpf"), ("pack/shared_minigame000/shared_minigame000.rpf", "american_minigame000.rpf")];
const LONGEST: usize = 60;
/// Scripts that are connected together, which takes hardly longer than for one of them.
const GROUP: usize = 12;
/// The memory that one thread needs for a group, and what stays free for everything else.
const GROUP_MEMORY: u64 = 1500 << 20;
const FREE_MEMORY: u64 = 2 << 30;

/// A script as C#.
pub struct Code {
    pub text: String,
    /// What the words in the code mean, one sentence each.
    pub about: Vec<String>,
    /// The scripts that the code names, and the scripts that have a type of it.
    pub modules: HashMap<String, FileId>,
    pub types: HashMap<String, FileId>,
    /// Made with the code of the scripts that many others use, which gives more types and names.
    pub is_better: bool,
    pub functions: usize,
    pub failed: usize,
}

/// The lists for scripts. They take a while to load, so all archives share them.
#[derive(Default)]
pub struct Lists {
    lists: Vec<ScriptList>,
    natives: Option<Vec<u8>>,
    long: HashMap<u64, String>,
    pub(crate) names: Natives,
    pub problems: Vec<String>,
}

impl Lists {
    /// What other lists call a native, like "ENTITY::GET_X" with where that comes from.
    pub fn other_names(&self, space: &str, name: &str) -> Vec<(String, String)> {
        self.names.other_names(space, name).iter().map(|x| (x.name.clone(), format!("{}, {}", x.source, x.sure))).collect()
    }

    pub fn load(choice: &NameChoice) -> Lists {
        let (lists, problems) = names::script_lists(choice);
        let names = names::natives_of(&lists);
        let mut long = HashMap::new();
        for list in lists.iter().filter(|x| x.file == "names-text64.tsv") {
            for line in String::from_utf8_lossy(&list.bytes).lines().skip(1) {
                if let Some((hash, text)) = line.split_once('\t').and_then(|(h, t)| Some((u64::from_str_radix(h.trim_start_matches("0x"), 16).ok()?, t.split('\t').next()?))) {
                    if name64(text) == hash {
                        long.insert(hash, text.to_owned());
                    }
                }
            }
        }
        Lists { natives: names.to_json(), names, lists, long, problems }
    }

    fn session(&self) -> Session {
        let mut session = Session::default();
        for list in &self.lists {
            let kind = match list.kind {
                ListKind::Natives => continue,
                ListKind::Labels => CsKind::Labels,
                ListKind::Types | ListKind::Csharp => CsKind::Names,
            };
            // code without one list is still good code
            let _ = session.add_list(kind, &list.file, &list.bytes);
        }
        if let Some(json) = &self.natives {
            let _ = session.add_list(CsKind::Natives, "the lists of native names", json);
        }
        session
    }
}

struct Script {
    entry: u32,
    hash: u64,
}

/// All scripts of one archive. They need each other.
pub struct Scripts {
    id: ArchiveId,
    lists: Arc<Lists>,
    scripts: Vec<Script>,
    /// The entry of each program.
    programs: BTreeMap<u32, u32>,
    session: Mutex<Session>,
    /// The work on the scripts that many others use.
    shared: Mutex<Option<Arc<Kept>>>,
}

fn program_of(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(16..20)?.try_into().ok()?))
}

fn place_of(session: &Session, program: u32) -> Result<usize> {
    (0..).map_while(|i| session.program(i)).position(|p| p.program == program).context("this script could not be read")
}

impl Scripts {
    pub fn open(game: &Game, id: &ArchiveId, lists: Arc<Lists>) -> Result<Scripts> {
        let scripts: Vec<Script> = game.entries(id)?.iter().filter(|e| e.is_script()).map(|e| Script { entry: e.index, hash: e.hash }).collect();
        let program = |s: &Script| Some((program_of(&game.read(&FileId::Entry(id.clone(), s.entry)).ok()?)?, s.entry));
        let programs = scripts.par_iter().filter_map(program).collect();
        let session = Mutex::new(lists.session());
        Ok(Scripts { id: id.clone(), lists, scripts, programs, session, shared: Mutex::new(None) })
    }

    pub fn len(&self) -> usize {
        self.scripts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty()
    }

    fn file(&self, entry: u32) -> FileId {
        FileId::Entry(self.id.clone(), entry)
    }

    fn add(&self, game: &Game, session: &mut Session, entry: u32) -> Result<usize> {
        let hash = self.scripts.iter().find(|s| s.entry == entry).map_or(0, |s| s.hash);
        session.add_script(hash, game.read(&self.file(entry))?)
    }

    /// Whether `code` gives the better text.
    pub fn is_improved(&self) -> bool {
        self.shared.lock().unwrap().is_some()
    }

    fn cache_file(&self, game: &Game) -> Result<PathBuf> {
        let mut key = rpfcs::session::OPENRAGE.as_bytes().to_vec();
        for list in &self.lists.lists {
            key.extend(list.file.bytes());
            key.extend(rpfcore::vicerpf::hash::murmur3_lo(&list.bytes).to_le_bytes());
        }
        for e in game.entries(&self.id)?.iter().filter(|e| e.is_script()) {
            key.extend([e.hash, e.size, e.stored].iter().flat_map(|v| v.to_le_bytes()));
        }
        Ok(names::data_dir().join("scripts").join(format!("{:016x}", rpfcore::vicerpf::hash::murmur3_lo(&key))))
    }

    /// Reads the code of the scripts that many others use, which makes the text of all scripts better. The result is kept on
    /// disk for a next time.
    pub fn improve(&self, game: &Game, progress: &Progress) -> Result<()> {
        if self.is_improved() {
            return Ok(());
        }
        let file = self.cache_file(game)?;
        let known = std::fs::read(&file).ok().and_then(|bytes| Kept::read(&bytes).ok());
        let kept = match known {
            Some(kept) => kept,
            None => {
                progress.say("Working on the scripts that many others use");
                let bytes = self.make_shared(game)?;
                // without a copy on disk the work is done again next time
                let part = file.with_extension(std::process::id().to_string());
                let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| std::fs::write(&part, &bytes)).and_then(|()| std::fs::rename(&part, &file));
                Kept::read(&bytes)?
            }
        };
        ensure!(!progress.is_stopped(), "stopped");
        let kept = Arc::new(kept);
        self.session.lock().unwrap_or_else(|e| e.into_inner()).share(kept.clone());
        *self.shared.lock().unwrap() = Some(kept);
        Ok(())
    }

    fn make_shared(&self, game: &Game) -> Result<Vec<u8>> {
        // a script that can not be read is not used by the others either
        let uses = |s: &Script| kept::uses(&game.read(&self.file(s.entry)).ok()?).ok();
        let mut calls = Calls::new();
        let mut imports = BTreeMap::new();
        for u in self.scripts.par_iter().filter_map(uses).collect::<Vec<_>>() {
            imports.insert(u.program, u.imports);
            u.calls.into_iter().for_each(|(program, places)| calls.entry(program).or_default().extend(places));
        }
        let shared = kept::shared(&imports);
        ensure!(!shared.is_empty(), "no script here is used by many others");
        calls.retain(|program, _| shared.contains(program));
        let mut session = self.lists.session();
        for program in &shared {
            self.add(game, &mut session, self.programs[program])?;
        }
        session.set_calls(calls);
        with_threads(0, move || {
            crate::guard(|| {
                session.library(1)?;
                session.save()
            })
        })?
    }

    /// One script as C#, with the work of `improve` when that is done.
    pub fn code(&self, game: &Game, entry: u32) -> Result<Code> {
        let bytes = game.read(&self.file(entry))?;
        let program = program_of(&bytes).context("this script is too short to be one")?;
        with_threads(0, || {
            crate::guard(|| {
                let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
                self.gather(game, &mut session, &[(entry, program)])?;
                let is_better = self.connect(&mut session, self.is_improved())?;
                let at = place_of(&session, program)?;
                self.write(game, &session, at, &bytes, is_better)
            })
        })?
    }

    fn connect(&self, session: &mut Session, is_better: bool) -> Result<bool> {
        if session.is_ready() && session.is_better() == is_better {
            return Ok(is_better);
        }
        if is_better && session.better().is_ok() {
            return Ok(true);
        }
        session.tables()?;
        Ok(false)
    }

    /// Reads these scripts and all scripts that they need.
    fn gather(&self, game: &Game, session: &mut Session, wanted: &[(u32, u32)]) -> Result<()> {
        for (entry, program) in wanted {
            if place_of(session, *program).is_err() {
                self.add(game, session, *entry)?;
            }
        }
        let programs: Vec<u32> = wanted.iter().map(|w| w.1).collect();
        let mut absent = HashSet::new();
        loop {
            let next: Vec<u32> = session.keep_only(&programs)?.into_iter().filter(|p| !absent.contains(p)).collect();
            if next.is_empty() {
                return Ok(());
            }
            for p in next {
                if self.programs.get(&p).is_none_or(|entry| self.add(game, session, *entry).is_err()) {
                    absent.insert(p);
                }
            }
        }
    }

    /// How many groups fit in the memory that is free now.
    fn lanes() -> usize {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        let fit = system.available_memory().saturating_sub(FREE_MEMORY) / GROUP_MEMORY;
        (fit as usize).clamp(1, std::thread::available_parallelism().map_or(1, |n| n.get()))
    }

    /// Writes every script of `entries` with as many threads as fit in memory, and gives each one to `done`.
    pub fn write_all(&self, game: &Game, entries: &[u32], better: bool, progress: &Progress, done: &(dyn Fn(u32, Result<Code>) + Sync)) -> Result<()> {
        if better {
            // without the shared work, the quick text is still possible
            let _ = self.improve(game, progress);
        }
        ensure!(!progress.is_stopped(), "stopped");
        progress.say("Writing the code");
        let list = game.entries(&self.id)?;
        let mut order = entries.to_vec();
        order.sort_by_key(|e| std::cmp::Reverse(list.get(*e as usize).map_or(0, |e| e.size)));
        // a large script alone takes as long as a whole group of small ones
        let mut groups: Vec<Vec<u32>> = Vec::new();
        let mut size = 0;
        for e in order {
            let own = list.get(e as usize).map_or(0, |e| e.size);
            match groups.last_mut().filter(|g| g.len() < GROUP && size + own < 4 << 20) {
                Some(group) => group.push(e),
                None => {
                    groups.push(vec![e]);
                    size = 0;
                }
            }
            size += own;
        }
        with_threads(Self::lanes(), || {
            // in this order, and not in parts of the list, so that no thread starts with a large one at the end
            groups.iter().par_bridge().for_each_init(
                || None,
                |session: &mut Option<Session>, group| {
                    if progress.is_stopped() {
                        return;
                    }
                    let is_done = self.write_group(game, session, group, better, progress, done);
                    if is_done.is_err() {
                        // one of them is broken, so the others get their turn alone
                        for e in group {
                            *session = None;
                            if let Err(why) = self.write_group(game, session, &[*e], better, progress, done) {
                                *session = None;
                                done(*e, Err(why));
                            }
                        }
                    }
                },
            );
        })
    }

    /// An error means that nothing was given to `done` yet.
    fn write_group(&self, game: &Game, held: &mut Option<Session>, group: &[u32], better: bool, progress: &Progress, done: &(dyn Fn(u32, Result<Code>) + Sync)) -> Result<()> {
        let session = held.get_or_insert_with(|| {
            let mut session = self.lists.session();
            if let Some(kept) = self.shared.lock().unwrap().clone().filter(|_| better) {
                session.share(kept);
            }
            session
        });
        let read = |e: &u32| {
            let bytes = game.read(&self.file(*e))?;
            Ok((*e, program_of(&bytes).context("this script is too short to be one")?, bytes))
        };
        let scripts: Vec<(u32, u32, Vec<u8>)> = group.iter().map(read).collect::<Result<_>>()?;
        let wanted: Vec<(u32, u32)> = scripts.iter().map(|s| (s.0, s.1)).collect();
        let is_better = crate::guard(|| {
            self.gather(game, session, &wanted)?;
            self.connect(session, better && self.is_improved())
        })?;
        for (entry, program, bytes) in scripts {
            if progress.is_stopped() {
                return Ok(());
            }
            done(entry, crate::guard(|| self.write(game, session, place_of(session, program)?, &bytes, is_better)));
        }
        Ok(())
    }

    fn write(&self, game: &Game, session: &Session, at: usize, bytes: &[u8], is_better: bool) -> Result<Code> {
        let found = constants::constants_of(bytes)?;
        let engine = game.engine();
        let name = |h: u32| engine.constant_name(h).map(|n| (h, n.clone()));
        let mut more: Vec<(u32, String)> = found.short.iter().copied().chain(session.members(at)).filter_map(name).collect();
        more.sort_unstable();
        more.dedup();
        let long: HashMap<u64, String> = found.long.iter().filter_map(|h| Some((*h, engine.name64(*h).filter(|n| constants::is_name(n)).or_else(|| self.lists.long.get(h).cloned())?))).collect();
        let texts: HashMap<u32, String> = found.short.iter().filter_map(|h| Some((*h, engine.text_of(*h)?.clone()))).collect();
        drop(engine);
        let Text { code, about, stats, types } = session.text(at, &more)?;
        let place = |(name, program): (String, u32)| Some((name, self.file(*self.programs.get(&program)?)));
        Ok(Code {
            text: with_texts(&with_long_names(&code, &long), &texts),
            about: crate::code::sentences(&about),
            modules: session.modules()?.into_iter().filter_map(place).collect(),
            types: types.into_iter().filter_map(place).collect(),
            is_better,
            functions: stats.functions,
            failed: stats.incomplete,
        })
    }
}

/// Loads the English texts of the game, which stand behind their hash in the code.
pub(crate) fn load_texts(game: &Game) {
    let folders = game.game_folders();
    for (archive, name) in folders.iter().flat_map(|at| TEXTS.map(|(archive, name)| (format!("{at}/{archive}"), name))) {
        let mut place = Place::Archive(ArchiveId { disk: archive.as_str().into(), chain: Vec::new() }, String::new());
        for part in ["data", "lang", name] {
            let Some(next) = game.list(&place).ok().and_then(|l| l.into_iter().find(|x| x.kind != Kind::File && x.name.eq_ignore_ascii_case(part))?.place) else { break };
            place = next;
        }
        if let Place::Archive(id, _) = &place {
            if !id.chain.is_empty() {
                let _ = game.load_texts(id);
            }
        }
    }
}

/// Calls `change` for each number in the code. Comments and texts in quotes stay as they are, but `change` also gets `Hash("...")`.
fn each_number(code: &str, change: impl Fn(Number) -> Option<String>) -> String {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^ *//.*$|\bHash\("([^"\\\n]+)"\)|"(?:[^"\\\n]|\\.)*"|[\w.]+"#).expect("a good pattern"));
    let replace = |c: &Captures| {
        let all = &c[0];
        if let Some(word) = c.get(1) {
            return change(Number::Word(word.as_str())).unwrap_or_else(|| all.to_owned());
        }
        if !all.as_bytes()[0].is_ascii_digit() {
            return all.to_owned();
        }
        let before = code[..c.get(0).map_or(0, |m| m.start())].as_bytes();
        let is_word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.');
        let minus = before.last() == Some(&b'-') && !is_word(before.len().checked_sub(2).and_then(|i| before.get(i)));
        let number = match all.strip_prefix("0x") {
            Some(hex) => Number::Hex(hex),
            None => Number::Decimal(minus, all.trim_end_matches(['U', 'L'])),
        };
        change(number).unwrap_or_else(|| all.to_owned())
    };
    PARTS.replace_all(code, replace).into_owned()
}

enum Number<'a> {
    Word(&'a str),
    Hex(&'a str),
    /// Whether there is a minus in front, and the digits.
    Decimal(bool, &'a str),
}

fn with_long_names(code: &str, names: &HashMap<u64, String>) -> String {
    if names.is_empty() {
        return code.to_owned();
    }
    let out = each_number(code, |n| {
        let hash = match n {
            Number::Hex(h) if h.len() > 8 => u64::from_str_radix(h, 16).ok()?,
            Number::Decimal(minus, d) if d.len() >= 10 => d.parse::<u64>().ok().map(|v| if minus { v.wrapping_neg() } else { v })?,
            _ => return None,
        };
        let minus = if matches!(n, Number::Decimal(true, _)) { "\u{1}" } else { "" };
        names.get(&hash).map(|name| format!("{minus}Hash64(\"{name}\")"))
    });
    // the minus belonged to the number that is now a name
    out.replace("-\u{1}", "")
}

fn with_texts(code: &str, texts: &HashMap<u32, String>) -> String {
    if texts.is_empty() {
        return code.to_owned();
    }
    each_number(code, |n| {
        let (hash, all) = match n {
            Number::Word(w) => (joaat(w), format!("Hash(\"{w}\")")),
            Number::Hex(h) if h.len() == 8 => (u32::from_str_radix(h, 16).ok()?, format!("0x{h}")),
            Number::Decimal(minus, d) if (6..=10).contains(&d.len()) => (d.parse::<u64>().ok().map(|v| if minus { v.wrapping_neg() } else { v } as u32)?, d.to_owned()),
            _ => return None,
        };
        let text = texts.get(&hash).filter(|t| !t.is_empty())?;
        let mut short: String = text.chars().take(LONGEST).collect();
        if short.len() < text.len() {
            short += "...";
        }
        Some(format!("{all} /* \"{}\" */", short.replace("*/", "* /").replace(['\r', '\n'], " ")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_stand_behind_their_hash() {
        let texts = HashMap::from([(0x1234ABCD, "a\ntext".to_owned()), (joaat("word"), "x".repeat(70)), (4_294_967_295 - 999_999, "minus".to_owned())]);
        let code = "// 0x1234ABCD\na(0x1234ABCD, \"0x1234ABCD\", Hash(\"word\"), -1000000, b.1234567);";
        let out = with_texts(code, &texts);
        assert_eq!(out, format!("// 0x1234ABCD\na(0x1234ABCD /* \"a text\" */, \"0x1234ABCD\", Hash(\"word\") /* \"{}...\" */, -1000000 /* \"minus\" */, b.1234567);", "x".repeat(60)));
    }

    #[test]
    fn long_hashes_become_names() {
        let names = HashMap::from([(0xF234_5678_9ABC_DEF0u64, "some_name".to_owned())]);
        let signed = (0xF234_5678_9ABC_DEF0u64 as i64).to_string();
        assert_eq!(with_long_names(&format!("a(0xF23456789ABCDEF0, {signed}, {signed}L, 0x12);"), &names), "a(Hash64(\"some_name\"), Hash64(\"some_name\"), Hash64(\"some_name\"), 0x12);");
    }
}
