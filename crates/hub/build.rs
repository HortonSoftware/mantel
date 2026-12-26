//! Puts the manifest into the program. Its line about consoles is the reason: one program is both the command
//! line, which needs the console it was started from, and Core, which must not open one of its own.

fn main() {
    println!("cargo:rerun-if-changed=core.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("core.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", file.display());
    }
}
