//! Disk space finder: which folders are using the space. A native replacement for WinDirStat/TreeSize.
//! Read-only: it never deletes or moves anything. Symlinks and junctions are not followed, so nothing is counted twice or looped.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry { pub path: PathBuf, pub bytes: u64, pub is_dir: bool }

#[derive(Default)]
pub struct Progress { pub files: AtomicU64, pub bytes: AtomicU64, pub skipped: AtomicU64, pub cancel: AtomicBool }

fn dir_size(root: &Path, p: &Progress) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if p.cancel.load(Ordering::Relaxed) { break; }
        let Ok(rd) = std::fs::read_dir(&dir) else { p.skipped.fetch_add(1, Ordering::Relaxed); continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() { continue; }
            if ft.is_dir() { stack.push(ent.path()); }
            else if let Ok(m) = ent.metadata() {
                total += m.len();
                p.files.fetch_add(1, Ordering::Relaxed);
                p.bytes.fetch_add(m.len(), Ordering::Relaxed);
            }
        }
    }
    total
}

/// Sizes of everything directly inside `root`, biggest first.
pub fn scan(root: &Path, p: &Progress) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(root).map_err(|e| format!("Couldn't open {}: {e}", root.display()))?;
    let mut out = vec![];
    for ent in rd.flatten() {
        if p.cancel.load(Ordering::Relaxed) { break; }
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_symlink() { continue; }
        let path = ent.path();
        if ft.is_dir() { let bytes = dir_size(&path, p); out.push(Entry { path, bytes, is_dir: true }); }
        else if let Ok(m) = ent.metadata() { p.files.fetch_add(1, Ordering::Relaxed); p.bytes.fetch_add(m.len(), Ordering::Relaxed); out.push(Entry { path, bytes: m.len(), is_dir: false }); }
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    Ok(out)
}

pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024f64.powi(3) { format!("{:.1} GB", b / 1024f64.powi(3)) } else if b >= 1024f64.powi(2) { format!("{:.0} MB", b / 1024f64.powi(2)) } else { format!("{:.0} KB", b / 1024.0) }
}

/// A believable result for `--demo`.
pub fn demo() -> (PathBuf, Vec<Entry>) {
    let g = |n: f64| (n * 1024.0 * 1024.0 * 1024.0) as u64;
    let e = |p: &str, gb: f64| Entry { path: PathBuf::from(p), bytes: g(gb), is_dir: true };
    (PathBuf::from(r"C:\"), vec![e(r"C:\Users", 412.0), e(r"C:\Windows", 38.5), e(r"C:\Program Files (x86)", 31.2), e(r"C:\Program Files", 22.9), e(r"C:\ProgramData", 9.8),
        Entry { path: PathBuf::from(r"C:\hiberfil.sys"), bytes: g(6.4), is_dir: false }, Entry { path: PathBuf::from(r"C:\pagefile.sys"), bytes: g(4.0), is_dir: false }])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("pitcrew-dm-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn sizes_add_up_and_sort_biggest_first() {
        let d = tmp("sizes");
        std::fs::create_dir_all(d.join("big/nested")).unwrap();
        std::fs::create_dir_all(d.join("small")).unwrap();
        std::fs::write(d.join("big/a.bin"), vec![0u8; 5000]).unwrap();
        std::fs::write(d.join("big/nested/b.bin"), vec![0u8; 3000]).unwrap();
        std::fs::write(d.join("small/c.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(d.join("loose.bin"), vec![0u8; 20]).unwrap();
        let p = Progress::default();
        let r = scan(&d, &p).unwrap();
        assert_eq!(r[0].path.file_name().unwrap(), "big");
        assert_eq!(r[0].bytes, 8000);
        assert_eq!(r.iter().map(|e| e.bytes).sum::<u64>(), 8120);
        assert_eq!(p.files.load(Ordering::Relaxed), 4);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let d = tmp("links");
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::fs::write(d.join("real/x.bin"), vec![0u8; 1000]).unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("loop")).unwrap();
        let r = scan(&d, &Progress::default()).unwrap();
        assert_eq!(r.iter().map(|e| e.bytes).sum::<u64>(), 1000, "counted once");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn cancel_stops_early_and_missing_folder_is_an_error() {
        let d = tmp("cancel");
        std::fs::write(d.join("a"), b"x").unwrap();
        let p = Progress::default(); p.cancel.store(true, Ordering::Relaxed);
        assert!(scan(&d, &p).unwrap().is_empty());
        assert!(scan(&d.join("nope"), &Progress::default()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn human_sizes() { assert_eq!(human(1536), "2 KB"); assert_eq!(human(5 * 1024 * 1024 * 1024), "5.0 GB"); }
}
