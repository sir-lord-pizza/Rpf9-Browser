use anyhow::{bail, ensure, Context as _, Result};
use or_gta6_script::names::{slots, Names};
use or_gta6_script::program::Program;
use or_gta6_script::ir::TypeKey;
use or_gta6_script::project::{index, signatures, Project, TypeFacts};
use or_gta6_script::{lift, Context, Options, Pass, Profile, Stats};
use or_io::gta5::script::natives::NativeDb;
use or_io::hash::string_hash_str;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, OnceLock};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

use crate::builtins;
use crate::kept::{self, Calls, Kept};
use crate::tidy;

/// The commit of OpenRage in `Cargo.toml`.
pub const OPENRAGE: &str = "5f5c0d5dd4e38c6938434a289377b9694ededafc";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Names,
    Natives,
    /// Guesses for natives without a name.
    Labels,
}

struct List {
    label: String,
    text: String,
    proven: bool,
}

struct Script {
    /// Without its code, which only the readings need.
    program: Program,
    file: u64,
    bytes: Vec<u8>,
}

/// What is still needed for a script, after `Session::closure`.
#[derive(Debug, PartialEq, Eq)]
pub struct Closure {
    pub index: usize,
    /// The programs that were not added.
    pub missing: Vec<u32>,
}

pub struct Text {
    /// The code, under a few lines that say what it is.
    pub code: String,
    /// The long explanation of the words in the code, which OpenRage puts above it.
    pub about: String,
    pub stats: Stats,
    /// The type names in the code whose type is in another script, with the program of that script.
    pub types: BTreeMap<String, u32>,
}

/// A script alone is small, so a second reading costs little and gives more types.
const OWN_READINGS: usize = 2;

// types of .NET that a type can be based on
const VALUE: u64 = 0x8000_0001;
const ENUM: u64 = 0x8000_0029;
const DELEGATE: u64 = 0x8000_0002;
const MULTICAST: u64 = 0x8000_0003;
// the compiler made this type
const MADE: u32 = 0x10_0000;
const MOST_BASES: usize = 32;

const TEXTS: &str = "hash32\ttext\n";

/// Other names for hashes, as a list that `Names` reads. Where a list already has a name, that one stays: two names for
/// one hash would leave it without any.
fn more_names(names: &Names, more: &[(u32, String)]) -> String {
    let good = |hash: u32, name: &str| !name.contains(['\t', '\n', '\r', '"', '\\']) && string_hash_str(name) == hash && names.text(hash).is_none();
    let rows = more.iter().filter(|(hash, name)| good(*hash, name)).map(|(hash, name)| format!("0x{hash:08X}\t{name}\n"));
    rows.fold(TEXTS.to_owned(), |list, row| list + &row)
}

fn module(names: &Names, program: u32) -> String {
    names.program(program.into()).map_or(format!("program_{program:08X}"), str::to_owned)
}

struct Ready {
    names: Names,
    project: Project,
    index: lift::Index,
    better: bool,
}

pub struct Session {
    options: Options,
    lists: Vec<List>,
    labels: Vec<List>,
    natives: Vec<NativeDb>,
    /// What the lists say together, and why some were refused.
    listed: OnceLock<(Names, Vec<String>)>,
    scripts: Vec<Script>,
    tables: Option<index::Tables>,
    kept: Option<Arc<Kept>>,
    /// What scripts call that are not here.
    calls: Calls,
    ready: Option<Ready>,
}

impl Default for Session {
    fn default() -> Self {
        Session::new(Profile::Source)
    }
}

fn read_script(bytes: &[u8]) -> Result<Program> {
    let mut program = Program::read(bytes)?;
    program.code = Vec::new();
    Ok(program)
}

/// Does `work` for each script, on every thread there is. The decompiler calls itself deeply, so the threads need the large
/// stack of `with_threads`.
fn each<T: Send>(bodies: &[&[u8]], work: impl Fn(&&[u8]) -> Result<T> + Send + Sync) -> Result<Vec<T>> {
    #[cfg(target_arch = "wasm32")]
    return bodies.iter().map(work).collect();
    #[cfg(not(target_arch = "wasm32"))]
    bodies.par_iter().map(work).collect()
}

/// Runs `work` with `threads` threads, or with one for each core when it is 0.
#[cfg(not(target_arch = "wasm32"))]
pub fn with_threads<T: Send>(threads: usize, work: impl FnOnce() -> T + Send) -> Result<T> {
    Ok(rayon::ThreadPoolBuilder::new().num_threads(threads).stack_size(256 << 20).build()?.install(work))
}

fn first_parts(bodies: &[&[u8]], tables: &index::Tables, names: &Names, calls: &Calls) -> Result<Vec<Project>> {
    let first = lift::Index::of(tables.project());
    let part = |body: &&[u8]| {
        let mut program = Program::read(body)?;
        for at in calls.get(&program.program).into_iter().flatten() {
            // a call into another version of the script starts no function here
            let _ = program.add_function(*at);
        }
        Ok(index::of_program_in_program(&mut program, tables, &first, names))
    };
    each(bodies, part)
}

/// Reads the code again with what `project` knows by now, which gives more types.
fn read_again(project: &mut Project, bodies: &[&[u8]], tables: &index::Tables, names: &Names) -> Result<()> {
    let reading = index::for_reading(project);
    let known = lift::Index::of(&reading);
    let typed = each(bodies, |body| Ok(index::typed_part_with_index(body, tables, &reading, project, names, &known)?))?;
    drop(reading);
    index::refine(project, typed);
    Ok(())
}

fn split_header(text: &str) -> (&str, &str) {
    let end = text.split_inclusive('\n').take_while(|line| line.starts_with("//")).map(str::len).sum();
    text.split_at(end)
}

impl Session {
    pub fn new(profile: Profile) -> Session {
        let mut session = Session { options: Options::default().profiled(profile), lists: Vec::new(), labels: Vec::new(), natives: Vec::new(), listed: OnceLock::new(), scripts: Vec::new(), tables: None, kept: None, calls: Calls::new(), ready: None };
        for (label, text) in builtins::lists() {
            session.add_list(ListKind::Names, label, text.as_bytes()).expect("our own list reads");
        }
        session
    }

    pub fn add_list(&mut self, kind: ListKind, label: &str, bytes: &[u8]) -> Result<()> {
        if kind == ListKind::Natives {
            self.natives.push(NativeDb::parse(label, bytes)?);
        } else {
            let text = std::str::from_utf8(bytes).with_context(|| format!("list `{label}`"))?.to_owned();
            let mut alone = Names::default();
            if kind == ListKind::Labels {
                alone.read_labels(label, &text)?;
                self.labels.push(List { label: label.to_owned(), text, proven: false });
            } else {
                alone.read_list(label, &text)?;
                let proven = alone.rows.iter().all(|(proved, trusted)| *proved > 0 && *trusted == 0) && alone.candidates.iter().all(|words| *words == 0);
                self.lists.push(List { label: label.to_owned(), text, proven });
            }
        }
        self.listed.take();
        self.ready = None;
        Ok(())
    }

    /// Adds a script, or takes the place of the one with the same program hash. `file` is the hash of its file name, or 0.
    pub fn add_script(&mut self, file: u64, bytes: Vec<u8>) -> Result<usize> {
        let script = Script { program: read_script(&bytes)?, file, bytes };
        self.tables = None;
        self.ready = None;
        match self.scripts.iter().position(|s| s.program.program == script.program.program) {
            Some(at) => {
                self.scripts[at] = script;
                Ok(at)
            }
            None => {
                self.scripts.push(script);
                Ok(self.scripts.len() - 1)
            }
        }
    }

    /// Lets go of every script that `program` does not need, so that its text does not depend on what was open before.
    pub fn closure(&mut self, program: u32) -> Result<Closure> {
        let missing = self.keep_only(&[program])?;
        let index = self.scripts.iter().position(|s| s.program.program == program).context("there is no such script")?;
        Ok(Closure { index, missing })
    }

    /// Lets go of every script that none of `programs` needs, and says which ones they need that are not here.
    pub fn keep_only(&mut self, programs: &[u32]) -> Result<Vec<u32>> {
        let (mut needed, mut missing, mut todo) = (BTreeSet::new(), BTreeSet::new(), programs.to_vec());
        while let Some(next) = todo.pop() {
            match self.scripts.iter().find(|s| s.program.program == next) {
                Some(script) if needed.insert(next) => todo.extend(script.program.imports.iter().map(|i| i.program)),
                Some(_) => {}
                None => {
                    missing.insert(next);
                }
            }
        }
        for program in programs {
            ensure!(!missing.contains(program), "program {program:08X} was not added");
        }
        if needed.len() != self.scripts.len() || !self.scripts.is_sorted_by_key(|s| s.program.program) {
            self.scripts.retain(|s| needed.contains(&s.program.program));
            self.scripts.sort_by_key(|s| s.program.program);
            self.tables = None;
            self.ready = None;
        }
        Ok(missing.into_iter().collect())
    }

    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// Whether the text comes from the code of the scripts, and not only from their type tables.
    pub fn is_better(&self) -> bool {
        self.ready.as_ref().is_some_and(|r| r.better)
    }

    pub fn program(&self, at: usize) -> Option<&Program> {
        self.scripts.get(at).map(|s| &s.program)
    }

    fn names(&self) -> (Names, Vec<String>) {
        let (mut names, refused) = self.listed.get_or_init(|| self.read_lists()).clone();
        for script in &self.scripts {
            names.bind(&script.program);
            names.bind_program(script.program.program, script.file);
        }
        (names, refused)
    }

    fn read_lists(&self) -> (Names, Vec<String>) {
        let (mut names, mut refused) = (Names::default(), Vec::new());
        // a proven row can not be wrong, so those lists get the first say
        let (proven, trusted): (Vec<_>, Vec<_>) = self.lists.iter().partition(|l| l.proven);
        let lists = proven.into_iter().chain(trusted).map(|l| (l, false));
        for (list, label) in lists.chain(self.labels.iter().map(|l| (l, true))) {
            let mut with = names.clone();
            let read = if label { with.read_labels(&list.label, &list.text) } else { with.read_list(&list.label, &list.text) };
            match read {
                Ok(_) => names = with,
                Err(why) => refused.push(why.to_string()),
            }
        }
        let hashes = names.native_hashes.values().copied().collect();
        names.natives = Names::merged_natives(&self.natives, &hashes);
        (names, refused)
    }

    fn settle(&mut self, names: Names, project: Project, better: bool) {
        let index = lift::Index::of(&project);
        self.ready = Some(Ready { names, project, index, better });
    }

    fn bodies(&self) -> impl Iterator<Item = &[u8]> + Clone {
        self.scripts.iter().map(|s| s.bytes.as_slice())
    }

    /// The quick project, from the type tables of the scripts. Returns why a list was refused.
    pub fn tables(&mut self) -> Result<Vec<String>> {
        ensure!(!self.scripts.is_empty(), "there is no script yet");
        let (names, refused) = self.names();
        let tables = self.take_tables();
        self.settle(names, tables.project().clone(), false);
        self.tables = Some(tables);
        Ok(refused)
    }

    fn take_tables(&mut self) -> index::Tables {
        self.tables.take().unwrap_or_else(|| index::tables(self.bodies()))
    }

    /// Says which functions other scripts call, for `library`. Without that, it takes the scripts for all there are.
    pub fn set_calls(&mut self, calls: Calls) {
        self.calls = calls;
        self.ready = None;
    }

    /// The better project, which also reads the code of every script. Each of the `readings` after the first knows more types.
    pub fn library(&mut self, readings: usize) -> Result<Vec<String>> {
        ensure!(!self.scripts.is_empty(), "there is no script yet");
        self.ready = None;
        let (listed, refused) = self.names();
        let mut names = listed.clone();
        let tables = self.take_tables();
        let every: Vec<&[u8]> = self.bodies().collect();
        let mut project = index::merge(first_parts(&every, &tables, &names, &self.calls)?);
        if !self.calls.is_empty() {
            kept::open_to_others(&mut project, &self.calls);
        }
        self.state_natives(&mut project, &names);
        self.name_slots(&mut names, &project);
        for _ in 0..readings {
            read_again(&mut project, &every, &tables, &names)?;
        }
        signatures::switched(&mut project, &self.options);
        project.trim_scratch();
        self.settle_named(listed, project);
        Ok(refused)
    }

    /// The better project from the work of `keep`, where only the scripts that it does not have are read.
    pub fn better(&mut self) -> Result<Vec<String>> {
        ensure!(self.kept.is_some() && !self.scripts.is_empty(), "there is no saved work, or no script");
        self.ready = None;
        let tables = self.take_tables();
        let kept = self.kept.as_ref().context("there is no saved work")?;
        let mut own = Vec::new();
        for script in &self.scripts {
            match kept.has(script.program.program, &script.bytes) {
                Some(true) => {}
                Some(false) => bail!("the saved work is of another version of program {:08X}", script.program.program),
                None => own.push(script.bytes.as_slice()),
            }
        }
        let (listed, refused) = self.names();
        if own.is_empty() {
            let project = kept.project.clone();
            self.settle_named(listed, project);
            self.tables = Some(tables);
            return Ok(refused);
        }
        let mut names = listed.clone();
        let mut parts = first_parts(&own, &tables, &names, &Calls::new())?;
        parts.push(kept.as_part());
        let mut project = index::merge(parts);
        self.state_natives(&mut project, &names);
        kept.put_back(&mut project, tables.project());
        self.name_slots(&mut names, &project);
        for _ in 0..OWN_READINGS {
            read_again(&mut project, &own, &tables, &names)?;
            kept.put_back(&mut project, tables.project());
        }
        signatures::switched(&mut project, &self.options);
        kept.put_back(&mut project, tables.project());
        project.trim_scratch();
        self.settle_named(listed, project);
        self.tables = Some(tables);
        Ok(refused)
    }

    fn state_natives(&self, project: &mut Project, names: &Names) {
        if self.options.on(Pass::NativeTypes) {
            signatures::state_natives(project, names);
        }
    }

    fn name_slots(&self, names: &mut Names, project: &Project) {
        slots::derive(names, self.scripts.iter().map(|s| &s.program), project, &self.options);
    }

    fn settle_named(&mut self, mut names: Names, project: Project) {
        self.name_slots(&mut names, &project);
        self.settle(names, project, true);
    }

    fn ready(&self) -> Result<&Ready> {
        self.ready.as_ref().context("the scripts and lists changed, make the tables first")
    }

    /// The work of `library`, for `keep`.
    pub fn save(&self) -> Result<Vec<u8>> {
        let ready = self.ready()?;
        ensure!(ready.better, "there is only the quick project, which is not worth saving");
        kept::save(&ready.project, self.scripts.iter().map(|s| (s.program.program, s.bytes.as_slice())))
    }

    /// Holds on to the work of `save` for `better`. The lists must be the same as they were then.
    pub fn keep(&mut self, bytes: &[u8]) -> Result<()> {
        self.share(Arc::new(Kept::read(bytes)?));
        Ok(())
    }

    /// The same as `keep`, for work that more sessions use at the same time.
    pub fn share(&mut self, kept: Arc<Kept>) {
        self.kept = Some(kept);
    }

    /// Our own word for a type that no list has a name for: what kind of type it is, or the name of what it is based on.
    fn label(&self, hash: u64, names: &Names, project: &Project) -> Option<String> {
        if hash >> 32 == 0 {
            let name = names.type_name(hash).or_else(|| builtins::type_name(hash as u32 & 0x7FFF_FFFF))?;
            return Some(name.rsplit('.').next().unwrap_or(name).trim_end_matches(|c: char| c == '_' || c.is_ascii_digit()).to_owned());
        }
        let key = TypeKey(hash);
        let facts = project.types.get(&key)?;
        let kind = |facts: &TypeFacts| {
            Some(match facts.base.map(|b| b.0) {
                None => "interface",
                Some(ENUM) => "enum",
                Some(VALUE) => "struct",
                Some(DELEGATE | MULTICAST) => "delegate",
                _ => return None,
            })
        };
        let is = |name: &str| facts.interfaces.iter().any(|i| i.0 >> 32 == 0 && builtins::type_name(i.0 as u32 & 0x7FFF_FFFF) == Some(name));
        let made = || if is("IAsyncStateMachine") { "async" } else if is("IEnumerator") { "iterator" } else { "closure" };
        let mut word = if facts.flags & MADE != 0 { Some(made()) } else { kind(facts) }.map(str::to_owned);
        let mut at = facts;
        for _ in 0..MOST_BASES {
            let Some(base) = at.base.filter(|_| word.is_none()) else { break };
            if base.0 >> 32 == 0 {
                break;
            }
            if let Some(name) = names.type_name(base.0) {
                let short = name.split('<').next().unwrap_or(name).rsplit(['.', '+']).next().unwrap_or(name);
                word = Some(short.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect());
            }
            let Some(next) = project.types.get(&base) else { break };
            at = next;
        }
        Some(format!("{}_{hash:016X}", word.filter(|w| !w.is_empty()).unwrap_or("class".into())))
    }

    /// The short names of the types of the scripts, which the types of .NET must not be mixed up with.
    fn type_names(&self, names: &Names) -> HashSet<String> {
        let own = self.scripts.iter().flat_map(|s| &s.program.types).filter(|t| t.name >> 32 != 0);
        own.filter_map(|t| names.type_name(t.name)).filter(|n| !n.starts_with("System.")).map(|n| n.split('<').next().unwrap_or(n).rsplit(['.', '+']).next().unwrap_or(n).to_owned()).collect()
    }

    /// The hashes of the members of enums, which are not in the code itself.
    pub fn members(&self, at: usize) -> Vec<u32> {
        let types = self.scripts.get(at).into_iter().flat_map(|s| &s.program.types);
        let all: BTreeSet<u32> = types.flat_map(|t| t.constants.iter().filter_map(|c| u32::try_from(*c).ok()).chain(t.constant_names.iter().copied())).filter(|h| *h > 0xFFFF).collect();
        all.into_iter().collect()
    }

    fn header(&self, program: &Program, names: &Names, stats: &Stats) -> String {
        let name = |program: u32| names.program(program.into()).map_or(format!("0x{program:08X}"), str::to_owned);
        let failed = match stats.incomplete {
            0 => String::new(),
            n => format!(", {n} of them could not be written"),
        };
        let mut out = format!("// Script {}, program 0x{:08X}\n", name(program.program), program.program);
        out += &format!("// {} functions{failed}. Written by the C# decompiler of OpenRage, version {}\n", stats.functions, &OPENRAGE[..8]);
        let uses: Vec<String> = program.imports.iter().filter(|i| i.program != program.program).map(|i| name(i.program)).collect();
        if !uses.is_empty() {
            out += &format!("// Uses {}\n", uses.join(", "));
        }
        out
    }

    /// Every script that is there: how the code of another script writes its name, and its program.
    pub fn modules(&self) -> Result<Vec<(String, u32)>> {
        let names = &self.ready()?.names;
        Ok(self.scripts.iter().map(|s| (module(names, s.program.program), s.program.program)).collect())
    }

    /// Where the types of other scripts are that `code` names.
    fn types_in(&self, code: &str, own: usize, names: &Names) -> BTreeMap<String, u32> {
        let words: HashSet<&str> = code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| w.starts_with(|c: char| c.is_ascii_uppercase()) || w.starts_with("type_")).collect();
        let mut out = BTreeMap::new();
        let others = self.scripts.iter().enumerate().filter(|(i, _)| *i != own).map(|(_, s)| s);
        for script in std::iter::once(&self.scripts[own]).chain(others) {
            for ty in &script.program.types {
                let name = match names.type_name(ty.name) {
                    Some(name) => name.rsplit(['.', '+']).next().unwrap_or(name).to_owned(),
                    None => format!("type_{:016X}", ty.name),
                };
                if words.contains(name.as_str()) {
                    out.entry(name).or_insert(script.program.program);
                }
            }
        }
        out.retain(|_, program| *program != self.scripts[own].program.program);
        out
    }

    /// Script `at` as C#. `more` has names for hashes that the lists may not know.
    pub fn text(&self, at: usize, more: &[(u32, String)]) -> Result<Text> {
        self.tidied(self.written(at, more)?)
    }

    /// The same text in a form that is easier to read.
    pub fn tidied(&self, text: Text) -> Result<Text> {
        let Ready { names, project, .. } = self.ready()?;
        let label = |hash: u64| self.label(hash, names, project);
        let types = text.types.into_iter().map(|(name, program)| (tidy::relabel(&name, &label), program)).collect();
        Ok(Text { code: tidy::tidy(&text.code, &label, &self.type_names(names)), types, ..text })
    }

    /// The text as the decompiler of OpenRage writes it.
    pub fn written(&self, at: usize, more: &[(u32, String)]) -> Result<Text> {
        let ready = self.ready()?;
        let script = self.scripts.get(at).context("there is no such script")?;
        let program = lift::read_with(&script.bytes, &ready.index)?;
        let list = more_names(&ready.names, more);
        let named = (list.len() > TEXTS.len()).then(|| {
            let mut names = ready.names.clone();
            names.read_list("your name lists", &list).ok().map(|_| names)
        });
        let names = named.flatten();
        let names = names.as_ref().unwrap_or(&ready.names);
        let context = Context::new(names, &ready.project, self.options);
        let out = lift::functions_with(&program, &program.functions, &context, &ready.index);
        let mut files = out.files.into_iter().map(|f| f.text);
        let mut text = files.next().unwrap_or_default();
        files.for_each(|more| text += &more);
        let (about, code) = split_header(&text);
        let types = self.types_in(code, at, names);
        let code = self.header(&program, names, &out.stats) + "\n" + code.trim_start();
        Ok(Text { code, about: about.to_owned(), stats: out.stats, types })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_script_or_list_is_an_error() {
        let mut session = Session::default();
        assert!(session.add_script(0, vec![7; 4096]).is_err());
        assert!(session.add_script(0, Vec::new()).is_err());
        assert!(session.add_list(ListKind::Names, "words", &[0xFF, 0xFE]).is_err());
        assert!(session.add_list(ListKind::Natives, "natives", b"{}").is_err());
        assert!(session.add_list(ListKind::Labels, "labels", b"").is_err());
    }

    #[test]
    fn nothing_is_written_before_the_tables() {
        let mut session = Session::default();
        assert!(session.tables().is_err());
        assert!(session.library(1).is_err());
        assert!(session.text(0, &[]).is_err());
        assert!(session.modules().is_err());
        assert!(session.save().is_err());
        assert!(session.better().is_err());
        assert!(session.keep(b"{}").is_err());
    }

    #[test]
    fn only_the_first_comment_is_the_header() {
        assert_eq!(split_header("// a\n// b\n\nusing System;\n// c\n"), ("// a\n// b\n", "\nusing System;\n// c\n"));
        assert_eq!(split_header("using System;"), ("", "using System;"));
        assert_eq!(split_header("// a"), ("// a", ""));
    }

    #[test]
    fn a_name_is_only_used_for_its_own_hash() {
        let mut names = Names::default();
        names.read_list("known", &format!("{TEXTS}0x{:08X}\tknown_name\n", string_hash_str("known_name"))).unwrap();
        let more = |hash: u32, name: &str| more_names(&names, &[(hash, name.to_owned())]);
        assert_eq!(more(string_hash_str("my_name"), "my_name"), format!("{TEXTS}0x{:08X}\tmy_name\n", string_hash_str("my_name")));
        assert_eq!(more(5, "my_name"), TEXTS);
        assert_eq!(more(string_hash_str("known_name"), "known_name"), TEXTS);
        assert_eq!(more(string_hash_str("a\"b"), "a\"b"), TEXTS);
        let mut with = names.clone();
        with.read_list("more", &more(string_hash_str("my_name"), "my_name")).unwrap();
        assert_eq!(with.text(string_hash_str("my_name")), Some("my_name"));
    }

    #[test]
    fn our_own_lists_are_not_refused() {
        let (names, refused) = Session::default().names();
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(names.builtin(0, 3), Some("System.Object.GetType"));
    }
}
