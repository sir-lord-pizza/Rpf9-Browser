use anyhow::{bail, ensure, Context as _, Result};
use or_gta6_script::names::{slots, Names};
use or_gta6_script::program::Program;
use or_gta6_script::project::{index, signatures, Project};
use or_gta6_script::{lift, Context, Options, Pass, Profile, Stats};
use or_io::gta5::script::natives::NativeDb;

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

    pub fn text(&self, at: usize) -> Result<(String, Stats)> {
        let ready = self.ready()?;
        let script = self.scripts.get(at).context("there is no such script")?;
        let program = lift::read_with(&script.bytes, &ready.index)?;
        let context = Context::new(&ready.names, &ready.project, self.options);
        let out = lift::functions_with(&program, &program.functions, &context, &ready.index);
        let mut files = out.files.into_iter().map(|f| f.text);
        let mut text = files.next().unwrap_or_default();
        files.for_each(|more| text += &more);
        Ok((text, out.stats))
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
    fn our_own_lists_are_not_refused() {
        let (names, refused) = Session::default().names();
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(names.builtin(0, 3), Some("System.Object.GetType"));
    }
}
