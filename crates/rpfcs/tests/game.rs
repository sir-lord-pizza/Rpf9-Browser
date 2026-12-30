//! These read the game: VICERPF_GAME_DIR=... OPENRAGE_LISTS=... cargo test --release -p rpfcs -- --ignored --nocapture
//! OPENRAGE_LISTS is the folder assets/gta6_script_names of OpenRage, and can be left out.
use rpfcs::session::{ListKind, Session, Text};
use std::collections::HashMap;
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
                match std::panic::catch_unwind(|| session.text(at, &[]).unwrap()) {
                    Ok(Text { code, stats, .. }) => {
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
    let mut every = Session::default();
    let programs: HashMap<u32, (Vec<u32>, &(u64, Vec<u8>))> = scripts
        .iter()
        .map(|s| {
            let at = every.add_script(s.0, s.1.clone()).unwrap();
            let program = every.program(at).unwrap();
            (program.program, (program.imports.iter().map(|i| i.program).collect(), s))
        })
        .collect();
    let closure = |start: u32| {
        let (mut seen, mut todo) = (Vec::new(), vec![start]);
        while let Some(at) = todo.pop() {
            if !seen.contains(&at) && programs.contains_key(&at) {
                seen.push(at);
                todo.extend(&programs[&at].0);
            }
        }
        seen
    };
    let all = programs.keys().map(|p| closure(*p)).filter(|c| c.len() > 2);
    let smallest = all.min_by_key(|c| (c.iter().map(|p| programs[p].1 .1.len()).sum::<usize>(), c[0])).unwrap();
    let mut session = session();
    for program in &smallest {
        let (file, bytes) = programs[program].1;
        session.add_script(*file, bytes.clone()).unwrap();
    }
    // one that is not needed
    let (file, bytes) = scripts.iter().find(|s| smallest.iter().all(|p| programs[p].1 != *s)).unwrap();
    session.add_script(*file, bytes.clone()).unwrap();
    let start = smallest[0];
    let closure = session.closure(start).unwrap();
    assert!(closure.missing.is_empty());
    assert!((0..smallest.len()).all(|i| smallest.contains(&session.program(i).unwrap().program)) && session.program(smallest.len()).is_none());
    deep(move || {
        session.library(1).unwrap();
        let before = session.text(closure.index, &[]).unwrap();
        let saved = session.save().unwrap();
        session.tables().unwrap();
        session.load(&saved).unwrap();
        let after = session.text(closure.index, &[]).unwrap();
        assert!(session.modules().unwrap().iter().any(|(_, program)| *program == start));
        assert!(before.types.values().all(|program| *program != start));
        assert!(before.stats.functions > before.stats.incomplete);
        assert_eq!(before.stats, after.stats);
        assert!(before.code == after.code && before.about == after.about);
    });
}
