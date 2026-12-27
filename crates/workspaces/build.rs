//! Puts the manifest into the program: every screen has its own scale, and Core can start it without a console window.

fn main() {
    println!("cargo:rerun-if-changed=workspaces.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("workspaces.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", file.display());
    }
}
