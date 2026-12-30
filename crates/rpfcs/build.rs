fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        // the decompiler calls itself deeply, the default stack of 1 MB is too small
        println!("cargo:rustc-link-arg-cdylib=-zstack-size=67108864");
    }
}
