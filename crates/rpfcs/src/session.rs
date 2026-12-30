use anyhow::{bail, ensure, Context as _, Result};
use or_gta6_script::names::{slots, Names};
use or_gta6_script::program::Program;
use or_gta6_script::project::{index, signatures, Project};
use or_gta6_script::{lift, Context, Options, Pass, Profile, Stats};
use or_io::gta5::script::natives::NativeDb;
use std::collections::BTreeSet;

use crate::builtins;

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
}

struct Ready {
    names: Names,
    project: Project,
    index: lift::Index,
}

pub struct Session {
    options: Options,
    lists: Vec<List>,
    labels: Vec<List>,
    natives: Vec<NativeDb>,
    scripts: Vec<Script>,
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

fn split_header(text: &str) -> (&str, &str) {
    let end = text.split_inclusive('\n').take_while(|line| line.starts_with("//")).map(str::len).sum();
    text.split_at(end)
}

impl Session {
    pub fn new(profile: Profile) -> Session {
        let mut session = Session { options: Options::default().profiled(profile), lists: Vec::new(), labels: Vec::new(), natives: Vec::new(), scripts: Vec::new(), ready: None };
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
        self.ready = None;
        Ok(())
    }

    /// Adds a script, or takes the place of the one with the same program hash. `file` is the hash of its file name, or 0.
    pub fn add_script(&mut self, file: u64, bytes: Vec<u8>) -> Result<usize> {
        let script = Script { program: read_script(&bytes)?, file, bytes };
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
        let (mut needed, mut missing, mut todo) = (BTreeSet::new(), BTreeSet::new(), vec![program]);
        while let Some(next) = todo.pop() {
            match self.scripts.iter().find(|s| s.program.program == next) {
                Some(script) if needed.insert(next) => todo.extend(script.program.imports.iter().map(|i| i.program)),
                Some(_) => {}
                None => {
                    missing.insert(next);
                }
            }
        }
        ensure!(!missing.contains(&program), "program {program:08X} was not added");
        if needed.len() != self.scripts.len() || !self.scripts.is_sorted_by_key(|s| s.program.program) {
            self.scripts.retain(|s| needed.contains(&s.program.program));
            self.scripts.sort_by_key(|s| s.program.program);
            self.ready = None;
        }
        let index = self.scripts.iter().position(|s| s.program.program == program).context("there is no such script")?;
        Ok(Closure { index, missing: missing.into_iter().collect() })
    }

    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    pub fn program(&self, at: usize) -> Option<&Program> {
        self.scripts.get(at).map(|s| &s.program)
    }

    fn names(&self) -> (Names, Vec<String>) {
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
        for script in &self.scripts {
            names.bind(&script.program);
            names.bind_program(script.program.program, script.file);
        }
        (names, refused)
    }

    fn settle(&mut self, names: Names, project: Project) {
        let index = lift::Index::of(&project);
        self.ready = Some(Ready { names, project, index });
    }

    fn bodies(&self) -> impl Iterator<Item = &[u8]> + Clone {
        self.scripts.iter().map(|s| s.bytes.as_slice())
    }

    /// The quick project, from the type tables of the scripts. Returns why a list was refused.
    pub fn tables(&mut self) -> Result<Vec<String>> {
        ensure!(!self.scripts.is_empty(), "there is no script yet");
        let (names, refused) = self.names();
        let project = index::tables(self.bodies()).project().clone();
        self.settle(names, project);
        Ok(refused)
    }

    /// The better project, which also reads the code of every script. Each of the `readings` after the first knows more types.
    pub fn library(&mut self, readings: usize) -> Result<Vec<String>> {
        ensure!(!self.scripts.is_empty(), "there is no script yet");
        self.ready = None;
        let (listed, refused) = self.names();
        let mut names = listed.clone();
        let tables = index::tables(self.bodies());
        let first = lift::Index::of(tables.project());
        let mut parts = Vec::new();
        for body in self.bodies() {
            let mut program = Program::read(body)?;
            parts.push(index::of_program_in_program(&mut program, &tables, &first, &names));
        }
        drop(first);
        let mut project = index::merge(parts);
        if self.options.on(Pass::NativeTypes) {
            signatures::state_natives(&mut project, &names);
        }
        self.name_slots(&mut names, &project);
        for _ in 0..readings {
            let reading = index::for_reading(&project);
            let known = lift::Index::of(&reading);
            let typed = self.bodies().map(|body| index::typed_part_with_index(body, &tables, &reading, &project, &names, &known)).collect::<Result<Vec<_>, _>>()?;
            drop(reading);
            index::refine(&mut project, typed);
        }
        signatures::switched(&mut project, &self.options);
        // from the lists alone, as `load` does, so that saved work gives the same text
        names = listed;
        self.name_slots(&mut names, &project);
        project.trim_scratch();
        self.settle(names, project);
        Ok(refused)
    }

    fn name_slots(&self, names: &mut Names, project: &Project) {
        slots::derive(names, self.scripts.iter().map(|s| &s.program), project, &self.options);
    }

    fn ready(&self) -> Result<&Ready> {
        self.ready.as_ref().context("the scripts and lists changed, make the tables first")
    }

    pub fn save(&self) -> Result<Vec<u8>> {
        Ok(index::save(&self.ready()?.project)?)
    }

    /// Takes a project of `save`. The same lists and scripts must be there again, because it holds no names.
    pub fn load(&mut self, bytes: &[u8]) -> Result<Vec<String>> {
        let project = index::load(bytes)?;
        if let Some(missing) = self.scripts.iter().find(|s| !project.programs.contains_key(&s.program.program)) {
            bail!("the saved work does not know program {:08X}", missing.program.program);
        }
        let (mut names, refused) = self.names();
        self.name_slots(&mut names, &project);
        self.settle(names, project);
        Ok(refused)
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

    pub fn text(&self, at: usize) -> Result<Text> {
        let ready = self.ready()?;
        let script = self.scripts.get(at).context("there is no such script")?;
        let program = lift::read_with(&script.bytes, &ready.index)?;
        let context = Context::new(&ready.names, &ready.project, self.options);
        let out = lift::functions_with(&program, &program.functions, &context, &ready.index);
        let mut files = out.files.into_iter().map(|f| f.text);
        let mut text = files.next().unwrap_or_default();
        files.for_each(|more| text += &more);
        let (about, code) = split_header(&text);
        let code = self.header(&program, &ready.names, &out.stats) + "\n" + code.trim_start();
        Ok(Text { code, about: about.to_owned(), stats: out.stats })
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
        assert!(session.text(0).is_err());
        assert!(session.save().is_err());
    }

    #[test]
    fn only_the_first_comment_is_the_header() {
        assert_eq!(split_header("// a\n// b\n\nusing System;\n// c\n"), ("// a\n// b\n", "\nusing System;\n// c\n"));
        assert_eq!(split_header("using System;"), ("", "using System;"));
        assert_eq!(split_header("// a"), ("// a", ""));
    }

    #[test]
    fn our_own_lists_are_not_refused() {
        let (names, refused) = Session::default().names();
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(names.builtin(0, 3), Some("System.Object.GetType"));
    }
}
