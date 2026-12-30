//! These read the game: VICERPF_GAME_DIR=... OPENRAGE_LISTS=... cargo test --release -p rpfcs -- --ignored --nocapture
//! OPENRAGE_LISTS is the folder assets/gta6_script_names of OpenRage, and can be left out.
use rpfcs::kept;
use rpfcs::session::{ListKind, Session, Text};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use vicerpf_core::{exe::Exe, rpf::Archive};

const THREADS: usize = 12;
const STACK: usize = 256 << 20;

fn scripts() -> Option<Vec<(u64, Vec<u8>)>> {
    let dir = PathBuf::from(std::env::var_os("VICERPF_GAME_DIR")?);
    let exe = Exe::load(&dir.join("game_scarlett_master.exe")).unwrap();
    let mut todo = ["pack/story000/story000_script.rpf", "script.rpf"].map(|p| Archive::open(&exe, &dir.join(p)).unwrap()).into_iter().collect::<Vec<_>>();
    let mut out = Vec::new();
    while let Some(a) = todo.pop() {
        for e in &a.entries {
            if a.is_archive(e) {
                todo.push(a.nested(&exe, e, "inner.rpf").unwrap());
            } else if e.ty == Some(89) {
                out.push((e.name, a.read(&exe, e).unwrap()));
            }
        }
    }
    Some(out)
}

fn session() -> Session {
    let mut session = Session::default();
    let Some(dir) = std::env::var_os("OPENRAGE_LISTS") else { return session };
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
    files.sort();
    for file in files {
        let label = file.file_name().unwrap().to_string_lossy().into_owned();
        let kind = if label.ends_with(".json") { ListKind::Natives } else { ListKind::Names };
        if !label.contains("labels") {
            session.add_list(kind, &label, &std::fs::read(&file).unwrap()).unwrap();
        }
    }
    session
}

/// How often the places of functions, hashes and natives are in the text, outside of the lines that are left out on purpose.
fn facts(text: &str) -> BTreeMap<&str, usize> {
    let mut out = BTreeMap::new();
    for line in text.lines().filter(|l| !l.contains("throw null")) {
        let mut before = "";
        for word in line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            let native = before.ends_with('.') && word.len() > 5 && word.contains('_') && !word.contains(|c: char| c.is_ascii_lowercase());
            if native || word.starts_with("func_") || (word.len() == 10 && word.starts_with("0x")) {
                *out.entry(word).or_default() += 1;
            }
            before = &line[..(word.as_ptr() as usize - line.as_ptr() as usize + word.len() + 1).min(line.len())];
        }
    }
    out
}

fn deep<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).unwrap().join().unwrap())
}

#[test]
#[ignore = "reads the game"]
fn every_script_becomes_csharp() {
    let Some(scripts) = scripts() else { return };
    let mut session = session();
    let mut order: Vec<(usize, usize)> = scripts.into_iter().map(|(file, bytes)| (bytes.len(), session.add_script(file, bytes).unwrap())).collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    let refused = deep(|| session.tables().unwrap());
    assert!(refused.is_empty(), "{refused:?}");

    let (next, session, order) = (AtomicUsize::new(0), &session, &order);
    let (functions, failed, crashed) = (AtomicUsize::new(0), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            let work = || while let Some(&(_, at)) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                let program = session.program(at).unwrap().program;
                match std::panic::catch_unwind(|| {
                    let raw = session.written(at, &[]).unwrap();
                    let code = raw.code.clone();
                    (code, session.tidied(raw).unwrap())
                }) {
                    Ok((raw, Text { code, stats, .. })) => {
                        assert!(facts(&raw) == facts(&code), "{program:08X}");
                        assert_eq!(code.matches('{').count(), code.matches('}').count(), "{program:08X}");
                        functions.fetch_add(stats.functions, Ordering::Relaxed);
                        let why = code.lines().filter(|l| l.contains("not lifted: ")).map(|l| format!("{program:08X} {}", l.trim()));
                        failed.lock().unwrap().extend(why.take(stats.incomplete));
                    }
                    Err(_) => crashed.lock().unwrap().push(format!("{program:08X}")),
                }
            };
            std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).unwrap();
        }
    });
    let (failed, crashed) = (failed.into_inner().unwrap(), crashed.into_inner().unwrap());
    println!("{} scripts, {} functions, {} failed: {failed:#?}", order.len(), functions.load(Ordering::Relaxed), failed.len());
    assert!(crashed.is_empty(), "{crashed:?}");
    assert!(functions.load(Ordering::Relaxed) >= 573_183);
    assert!(failed.len() <= 7);
}

#[test]
#[ignore = "reads the game"]
fn saved_work_gives_the_same_text() {
    let Some(scripts) = scripts() else { return };
    let mut imports = BTreeMap::new();
    let mut by_program: HashMap<u32, &(u64, Vec<u8>)> = HashMap::new();
    for script in &scripts {
        let uses = kept::uses(&script.1).unwrap();
        imports.insert(uses.program, uses.imports);
        by_program.insert(uses.program, script);
    }
    let closure = |start: u32| {
        let (mut seen, mut todo) = (Vec::new(), vec![start]);
        while let Some(at) = todo.pop() {
            if !seen.contains(&at) && by_program.contains_key(&at) {
                seen.push(at);
                todo.extend(&imports[&at]);
            }
        }
        seen
    };
    let all = imports.keys().map(|p| closure(*p)).filter(|c| c.len() > 2);
    let smallest = all.min_by_key(|c| (c.iter().map(|p| by_program[p].1.len()).sum::<usize>(), c[0])).unwrap();
    let start = smallest[0];
    let add = |session: &mut Session, program: u32| {
        let (file, bytes) = by_program[&program];
        session.add_script(*file, bytes.clone()).unwrap();
    };
    let mut session = session();
    for program in &smallest {
        add(&mut session, *program);
    }
    // one that is not needed
    add(&mut session, *imports.keys().find(|p| !smallest.contains(p)).unwrap());
    let closure = session.closure(start).unwrap();
    assert!(closure.missing.is_empty());
    assert!((0..smallest.len()).all(|i| smallest.contains(&session.program(i).unwrap().program)) && session.program(smallest.len()).is_none());
    deep(move || {
        session.library(1).unwrap();
        let before = session.text(closure.index, &[]).unwrap();
        let saved = session.save().unwrap();
        session.tables().unwrap();
        assert!(!session.is_better());
        session.keep(&saved).unwrap();
        session.better().unwrap();
        let after = session.text(closure.index, &[]).unwrap();
        assert!(session.modules().unwrap().iter().any(|(_, program)| *program == start));
        assert!(before.types.values().all(|program| *program != start));
        assert!(before.stats.functions > before.stats.incomplete);
        assert_eq!(before.stats, after.stats);
        assert!(before.code == after.code && before.about == after.about);
    });
}

/// Shared scripts are read once, and every other script is added to that. PART=0/4 does a quarter of the scripts, SAVED
/// is a file that keeps the shared scripts for the next part, and OUT is a folder for the text.
#[test]
#[ignore = "reads the game"]
fn every_script_gets_better() {
    let Some(scripts) = scripts() else { return };
    let part = std::env::var("PART").unwrap_or("0/1".into());
    let (part, parts) = part.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    let mut calls = kept::Calls::new();
    let mut read: Vec<(u32, Vec<u32>)> = Vec::new();
    for script in &scripts {
        let uses = kept::uses(&script.1).unwrap();
        read.push((uses.program, uses.imports));
        uses.calls.into_iter().for_each(|(program, places)| calls.entry(program).or_default().extend(places));
    }
    let shared = kept::shared(&read.iter().cloned().collect());
    let place: HashMap<u32, usize> = read.iter().enumerate().map(|(i, r)| (r.0, i)).collect();
    println!("{} shared scripts", shared.len());
    let add = |session: &mut Session, program: u32| {
        let (file, bytes) = &scripts[place[&program]];
        session.add_script(*file, bytes.clone()).unwrap();
    };
    let make = || {
        let mut library = session();
        shared.iter().for_each(|p| add(&mut library, *p));
        library.set_calls(calls.clone().into_iter().filter(|(p, _)| shared.contains(p)).collect());
        deep(|| library.library(1).unwrap());
        library.save().unwrap()
    };
    let saved = match std::env::var_os("SAVED").map(PathBuf::from) {
        Some(file) if file.exists() => std::fs::read(file).unwrap(),
        Some(file) => {
            let saved = make();
            std::fs::write(file, &saved).unwrap();
            saved
        }
        None => make(),
    };
    let (next, functions, failed, crashed) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..THREADS / 2 {
            let work = || {
                let mut session = session();
                session.keep(&saved).unwrap();
                while let Some((program, _)) = read.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if place[program] % parts != part {
                        continue;
                    }
                    let mut one = || {
                        add(&mut session, *program);
                        let closure = loop {
                            let closure = session.closure(*program).unwrap();
                            let found: Vec<u32> = closure.missing.iter().copied().filter(|p| place.contains_key(p)).collect();
                            if found.is_empty() {
                                break closure;
                            }
                            found.iter().for_each(|p| add(&mut session, *p));
                        };
                        session.tables().unwrap();
                        let quick = session.text(closure.index, &[]).unwrap().stats;
                        session.better().unwrap();
                        let text = session.text(closure.index, &[]).unwrap();
                        // the shared scripts know more functions, because other scripts call them
                        assert!(quick.functions <= text.stats.functions);
                        functions.fetch_add(text.stats.functions, Ordering::Relaxed);
                        if text.stats.incomplete > quick.incomplete {
                            let why = text.code.lines().filter(|l| l.contains("not lifted: ")).map(|l| format!("{program:08X} {}", l.trim()));
                            failed.lock().unwrap().extend(why);
                        }
                        if let Some(out) = std::env::var_os("OUT") {
                            std::fs::write(PathBuf::from(out).join(format!("{program:08X}.cs")), text.code).unwrap();
                        }
                    };
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut one)).is_err() {
                        crashed.lock().unwrap().push(format!("{program:08X}"));
                    }
                }
            };
            std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).unwrap();
        }
    });
    let (failed, crashed) = (failed.into_inner().unwrap(), crashed.into_inner().unwrap());
    println!("{} functions, {} fail that did not before: {failed:#?}", functions.load(Ordering::Relaxed), failed.len());
    assert!(crashed.is_empty(), "{crashed:?}");
    assert!(failed.is_empty());
}
