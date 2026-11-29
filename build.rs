// If the release build fetched PresentMon into assets/PresentMon.exe, embed it so Deep capture needs no download.
// Without the file (local builds, or a failed fetch) Pitcrew falls back to its checked download.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(pm_bundled)");
    println!("cargo:rerun-if-changed=assets/PresentMon.exe");
    if std::path::Path::new("assets/PresentMon.exe").exists() {
        println!("cargo::rustc-cfg=pm_bundled");
    }
}
