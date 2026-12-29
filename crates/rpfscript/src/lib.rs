pub mod decompile;
pub mod script;

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use vicerpf_core::exe::Exe;
    use vicerpf_core::rpf::Archive;

    /// The programs of the story package, from the game folder VICERPF_GAME_DIR names. None when it is not set.
    pub(crate) fn story() -> Option<Vec<(String, Vec<u8>)>> {
        let dir = PathBuf::from(std::env::var_os("VICERPF_GAME_DIR")?);
        let exe = Exe::load(&dir.join("game_scarlett_master.exe")).unwrap();
        let top = Archive::open(&exe, &dir.join("pack/story000/story000_script.rpf")).unwrap();
        let mut out = Vec::new();
        let mut todo = vec![top];
        while let Some(a) = todo.pop() {
            for e in &a.entries {
                if a.is_archive(e) {
                    todo.push(a.nested(&exe, e, "inner.rpf").unwrap());
                } else if e.ty == Some(89) {
                    out.push((format!("{:016x}.zscript", e.name), a.read(&exe, e).unwrap()));
                }
            }
        }
        Some(out)
    }
}
