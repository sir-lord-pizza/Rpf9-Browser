use std::env::var;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.ico");
    embed_resource::compile("icon.rc", embed_resource::NONE).manifest_optional().unwrap();
    if var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        // a clean Windows has no vcruntime140.dll, so this part of it goes into the exe
        for arg in ["/NODEFAULTLIB:msvcrt.lib", "/NODEFAULTLIB:vcruntime.lib", "/NODEFAULTLIB:libucrt.lib", "/DEFAULTLIB:libcmt.lib", "/DEFAULTLIB:libvcruntime.lib", "/DEFAULTLIB:ucrt.lib"] {
            println!("cargo:rustc-link-arg-bins={arg}");
        }
    }
}
