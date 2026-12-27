//! Puts the manifest into the program: every screen has its own scale, and it never asks for an administrator.

fn main() {
    println!("cargo:rerun-if-changed=setup.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("setup.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", file.display());
    }
}
