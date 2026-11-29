//! Real icons for games, pulled from their .exe once and cached as PNGs, so games can be picked by their icon.
use std::path::PathBuf;

pub fn dir() -> PathBuf { crate::watch::data_dir().join("icons") }

/// Stable file name for an exe path (FNV-1a hash).
pub fn icon_file(exe: &str) -> PathBuf {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in exe.to_lowercase().bytes() { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    dir().join(format!("{h:016x}.png"))
}

const EXTRACT_PS: &str = r##"
Add-Type -AssemblyName System.Drawing
$list = $env:PC_ICONS | ConvertFrom-Json
foreach ($i in @($list)) {
  try {
    $ic = [System.Drawing.Icon]::ExtractAssociatedIcon($i.exe)
    if ($ic) { $b = $ic.ToBitmap(); $b.Save($i.out, [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose(); $ic.Dispose() }
  } catch { }
}
'ok'
"##;

/// Extract icons that aren't cached yet. One PowerShell run for all of them; meant for a background thread.
pub fn extract(exes: &[String]) {
    let missing: Vec<serde_json::Value> = exes.iter().filter(|e| !e.is_empty() && !icon_file(e).exists())
        .map(|e| serde_json::json!({"exe": e, "out": icon_file(e).to_string_lossy()})).collect();
    if missing.is_empty() { return; }
    let _ = std::fs::create_dir_all(dir());
    let _ = crate::util::run_ps_env(EXTRACT_PS, &[("PC_ICONS", &serde_json::Value::Array(missing).to_string())]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_names_are_stable_and_case_insensitive() {
        assert_eq!(icon_file(r"C:\Games\Maple\MapleStory.exe"), icon_file(r"c:\games\maple\maplestory.exe"));
        assert_ne!(icon_file("a.exe"), icon_file("b.exe"));
    }
}
