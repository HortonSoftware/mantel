//! Puts the icon and the manifest into the program: every screen has its own scale, and Core can start it without a console window.

fn main() {
    println!("cargo:rerun-if-changed=files.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("files.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", file.display());
    }
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/files.ico").set("ProductName", "Mantel").set("FileDescription", "Files");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
