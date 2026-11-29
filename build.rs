// If the release build fetched PresentMon into assets/PresentMon.exe, embed it so Deep capture needs no download.
// Without the file (local builds, or a failed fetch) Pitcrew falls back to its checked download.
fn main() {
    // Embed the icon in pitcrew.exe so Explorer, shortcuts, the taskbar and Apps & features show it.
    println!("cargo:rerun-if-changed=assets/pitcrew.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/pitcrew.ico");
        res.set("ProductName", "Pitcrew");
        res.set("FileDescription", "Pitcrew - honest PC tuning");
        if let Err(e) = res.compile() { println!("cargo:warning=icon not embedded: {e}"); }
    }
    println!("cargo::rustc-check-cfg=cfg(pm_bundled)");
    println!("cargo:rerun-if-changed=assets/PresentMon.exe");
    if std::path::Path::new("assets/PresentMon.exe").exists() {
        println!("cargo::rustc-cfg=pm_bundled");
    }
}
