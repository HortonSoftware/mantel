//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/mantel.ico")
        .set_manifest_file("res/mantel.manifest")
        .set("ProductName", "Mantel")
        .set("FileDescription", "Mantel")
        .set("CompanyName", "Mantel and Smooth contributors")
        .set("OriginalFilename", "mantel.exe")
        .set("InternalName", "mantel")
        .set("LegalCopyright", "Mantel contributors, and the contributors of Smooth, from which it was made. GPL-3.0")
        .set("Comments", "Made from Smooth, https://github.com/fursonek/smooth");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
