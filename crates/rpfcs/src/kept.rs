use anyhow::{Context, Result};
use or_gta6_script::ir::Kind;
use or_gta6_script::program::Program;
use or_gta6_script::project::{index, signatures, FieldFacts, Project};
use std::collections::{BTreeMap, BTreeSet};

/// The finished work on the scripts that many others use.
pub struct Kept {
    pub project: Project,
    /// The hash of the bytes of each script in it.
    scripts: BTreeMap<u32, u64>,
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3))
}

/// One line that says which scripts these are, and then the project.
pub fn save<'a>(project: &Project, scripts: impl Iterator<Item = (u32, &'a [u8])>) -> Result<Vec<u8>> {
    let scripts: BTreeMap<u32, u64> = scripts.map(|(program, bytes)| (program, hash(bytes))).collect();
    let mut out = serde_json::to_vec(&scripts)?;
    out.push(b'\n');
    out.append(&mut index::save(project)?);
    Ok(out)
}

/// The programs that at least a quarter of the scripts use, and the programs that those use.
pub fn shared(imports: &BTreeMap<u32, Vec<u32>>) -> Vec<u32> {
    let mut uses: BTreeMap<u32, usize> = BTreeMap::new();
    for (program, used) in imports {
        for other in used.iter().filter(|other| *other != program) {
            *uses.entry(*other).or_default() += 1;
        }
    }
    let enough = (imports.len() / 4).max(2);
    let mut todo: Vec<u32> = uses.into_iter().filter(|(_, n)| *n >= enough).map(|(program, _)| program).collect();
    let mut out = BTreeSet::new();
    while let Some(program) = todo.pop() {
        if let Some(used) = imports.get(&program) {
            if out.insert(program) {
                todo.extend(used);
            }
        }
    }
    out.into_iter().collect()
}

/// What one script says of the others.
pub struct Uses {
    pub program: u32,
    pub imports: Vec<u32>,
    /// The places of the functions that it calls, by their program.
    pub calls: Calls,
}

pub type Calls = BTreeMap<u32, BTreeSet<u32>>;

pub fn uses(bytes: &[u8]) -> Result<Uses> {
    let program = Program::read(bytes)?;
    let mut calls = Calls::new();
    for (other, at) in program.called_elsewhere() {
        calls.entry(other).or_default().insert(at);
    }
    Ok(Uses { program: program.program, imports: program.imports.iter().map(|i| i.program).collect(), calls })
}

/// Makes the project say that code which is not there calls the functions of `calls`, and may name every type of these programs.
pub fn open_to_others(project: &mut Project, calls: &Calls) {
    let outside = &mut project.outside;
    for (program, places) in calls {
        let known = outside.reached.entry(*program).or_default();
        known.extend(places);
        known.sort_unstable();
        known.dedup();
    }
    outside.unnamed.clear();
    outside.asyncs = Default::default();
}

impl Kept {
    pub fn read(bytes: &[u8]) -> Result<Kept> {
        let end = bytes.iter().position(|b| *b == b'\n').context("this is no saved work")?;
        Ok(Kept { scripts: serde_json::from_slice(&bytes[..end])?, project: index::load(&bytes[end + 1..])? })
    }

    /// `None` when the script is not in this work, or whether it has the same bytes.
    pub fn has(&self, program: u32, bytes: &[u8]) -> Option<bool> {
        self.scripts.get(&program).map(|known| *known == hash(bytes))
    }

    /// This work as one more script to merge. Its code is not there, so it says that anything can be called from it.
    pub fn as_part(&self) -> Project {
        let mut part = self.project.clone();
        for program in self.scripts.keys() {
            signatures::unseen(&mut part, *program, &[], None);
        }
        part
    }

    /// Merging one more script settles every fact again, but with too little left of the code of the shared scripts. So
    /// what was known of them goes back, and the new script only adds to it. `tables` are those of all scripts.
    pub fn put_back(&self, project: &mut Project, tables: &Project) {
        let kept = &self.project;
        macro_rules! put {
            ($($($table:ident).+),*) => { $(project.$($table).+.extend(kept.$($table).+.iter().map(|(k, v)| (*k, v.clone())));)* };
        }
        put!(programs, types, signatures, members, slot_results, slot_widths, result_widths, slot_params, widened, widened_by_calls, reach, handed, likely, stated.cells, stated.fields);
        project.returned.extend(&kept.returned);
        project.slots_typed.extend(&kept.slots_typed);
        project.stated.results.extend(&kept.stated.results);
        project.stated.slots.extend(&kept.stated.slots);
        for (ty, rows) in &kept.fields {
            put_fields(project.fields.entry(*ty).or_default(), rows);
        }
        // a function of a shared script that only the new script calls
        for (function, signature) in &tables.signatures {
            project.signatures.entry(*function).or_insert_with(|| signature.clone());
        }
    }
}

fn put_fields(held: &mut Vec<FieldFacts>, kept: &[FieldFacts]) {
    let said = std::mem::replace(held, kept.to_vec());
    for field in held.iter_mut().filter(|f| matches!(f.kind, Kind::Unknown | Kind::Pointer)) {
        if let Some(more) = said.iter().find(|s| s.offset == field.offset && s.bytes == field.bytes && s.kind != Kind::Unknown) {
            field.kind = more.kind.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_are_the_programs_that_many_use_and_what_those_use() {
        let mut imports: BTreeMap<u32, Vec<u32>> = (10..18).map(|p| (p, vec![p, 1])).collect();
        imports.insert(1, vec![2]);
        imports.insert(2, vec![2]);
        imports.insert(3, vec![1]);
        imports.get_mut(&10).unwrap().push(3);
        assert_eq!(shared(&imports), [1, 2]);
        // one that is not there can not be read
        imports.values_mut().for_each(|used| used.push(99));
        assert_eq!(shared(&imports), [1, 2]);
        assert!(shared(&BTreeMap::new()).is_empty());
    }

    #[test]
    fn what_other_scripts_call_is_not_private() {
        let mut project = Project::default();
        project.outside.closed = vec![7];
        project.outside.reached.insert(7, vec![4, 16]);
        let reached = |project: &Project, at| project.outside.function_reached(or_gta6_script::ir::FunctionKey::new(7, at));
        assert!(!reached(&project, 8));
        open_to_others(&mut project, &Calls::from([(7, BTreeSet::from([8, 16]))]));
        assert!(reached(&project, 4) && reached(&project, 8) && reached(&project, 16) && !reached(&project, 12));
    }

    #[test]
    fn saved_work_knows_its_scripts() {
        let saved = save(&Project::default(), [(7, b"abc".as_slice())].into_iter()).unwrap();
        let kept = Kept::read(&saved).unwrap();
        assert_eq!((kept.has(7, b"abc"), kept.has(7, b"abd"), kept.has(8, b"abc")), (Some(true), Some(false), None));
        assert!(Kept::read(b"").is_err() && Kept::read(b"{}\n{}").is_err() && Kept::read(&saved[..saved.len() - 1]).is_err());
    }

    #[test]
    fn only_a_field_without_a_known_type_takes_a_new_one() {
        let field = |offset, kind| FieldFacts { offset, bytes: 8, kind };
        let mut held = vec![field(8, Kind::String), field(16, Kind::String), field(24, Kind::Unknown), field(32, Kind::String)];
        put_fields(&mut held, &[field(8, Kind::Pointer), field(16, Kind::I64), field(24, Kind::Pointer)]);
        assert_eq!(held, [field(8, Kind::String), field(16, Kind::I64), field(24, Kind::Pointer)]);
    }
}
