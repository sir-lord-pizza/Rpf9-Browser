# or-io

Our C# decompiler comes from [OpenRage](https://github.com/ragetools/openrage). A decompiler turns the machine form of a script back into text that people can read. Cargo, the build tool of Rust, downloads it for us from the commit that is written in `crates/rpfcs/Cargo.toml`.

That decompiler needs a few small parts of `or-io`, which is a very large part of OpenRage. This folder is a small stand in with only those parts. The `[patch]` lines in the main `Cargo.toml` tell Cargo to use this folder in place of the real one. It has the MIT license, see `LICENSE`.

* `src/hash.rs`, `src/gta6/hash.rs` and `src/gta5/script/natives.rs` are exact copies, from commit `5f5c0d5dd4e38c6938434a289377b9694ededafc` of 2026-12-08.
* `src/lib.rs` is ours. It holds a tiny error type, and an empty `ScrProgram` that only exists because `natives.rs` names it.

## How to take a newer version of OpenRage

1. Write the new commit in `crates/rpfcs/Cargo.toml`, two times, and in `OPENRAGE` in `crates/rpfcs/src/session.rs`.
2. Copy the three files above from the same commit.
3. Run the checks of `crates/rpfcs`.
