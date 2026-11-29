//! Test-only: collect every PowerShell script Pitcrew can send to Windows and, on Windows, run each one through
//! PowerShell's own parser. A script that doesn't parse fails the build instead of failing on someone's PC.
#![cfg(test)]
use crate::util::CAPTURE;

fn capture(f: impl FnOnce()) -> Vec<String> {
    CAPTURE.with(|c| *c.borrow_mut() = Some(vec![]));
    f();
    CAPTURE.with(|c| c.borrow_mut().take().unwrap_or_default())
}

pub fn all_scripts() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let mut add = |name: &str, v: Vec<String>| for (i, s) in v.into_iter().enumerate() { out.push((format!("{name}-{i}"), s)); };
    add("scan", capture(|| { let _ = crate::scan::scan(false); }));
    add("health", capture(|| { let _ = crate::health::scan(false); }));
    add("game", capture(|| { let _ = crate::game::investigate("MapleStory", false); }));
    add("counters", capture(|| { let _ = crate::deep::capture_counters("MapleStory", 5); }));
    add("admin", capture(|| { let _ = crate::install::is_admin(); }));
    add("wu", capture(|| { let _ = crate::install::pending_windows_update_drivers(); }));
    add("update", capture(|| { let _ = crate::updater::check(); }));
    add("download", capture(|| { let _ = crate::updater::download_verified("https://github.com/x", &std::env::temp_dir().join("pitcrew-lint.bin"), "00"); }));
    add("restorepoint", capture(|| { let _ = crate::tweaks::create_restore_point(); }));
    add("tweakstate", capture(|| { let _ = crate::tweaks::already_on(); let _ = crate::tweaks::applied_ids(); }));
    add("startup", capture(|| {
        let _ = crate::startup::scan(false);
        let _ = crate::startup::set_enabled("User", "x", false);
        let _ = crate::startup::set_enabled("User", "x", true);
        let _ = crate::startup::set_enabled("Folder", "x.lnk", false);
        let _ = crate::startup::set_enabled("Task", "\\x", false);
        let _ = crate::startup::remove("User", "x");
        let _ = crate::startup::restore("User", "x");
    }));
    add("latency", capture(|| { let _ = crate::monitor::check_latency(false); }));
    add("icons", capture(|| { crate::gameicons::extract(&["C:\\pslint-nonexistent.exe".to_string()]); }));
    let all = crate::catalog::all();
    add("catalog-engine", capture(|| {
        if let Some(t) = all.iter().find(|t| !t.reg.is_empty()) { let _ = crate::catalog::apply(t, "C:\\Games"); }
        let _ = crate::catalog::check_all(&all, "");
    }));
    // The engine also needs a revert with a backup on record; build its script directly.
    add("catalog-revert", capture(|| { let mut t = all[0].clone(); t.id = "pslint".into(); t.one_way = false; let _ = crate::catalog::revert(&t); }));
    for t in crate::tweaks::TWEAKS { for (k, s) in [("apply", t.apply), ("revert", t.revert), ("check", t.check)] { if !s.trim().is_empty() { out.push((format!("tweak-{}-{k}", t.id), s.to_string())); } } }
    for t in &all { for (k, s) in [("apply", &t.apply_ps), ("revert", &t.revert_ps), ("check", &t.check_ps)] { if !s.trim().is_empty() { out.push((format!("cat-{}-{k}", t.id), s.clone())); } } }
    out
}

#[test]
fn every_powershell_script_is_collected() {
    let s = all_scripts();
    assert!(s.len() >= 60, "only {} scripts collected", s.len());
    for (n, body) in &s { assert!(!body.trim().is_empty(), "{n} is empty"); }
    assert!(s.iter().any(|(n, _)| n.starts_with("startup")), "startup scripts not captured");
}

#[cfg(windows)]
#[test]
fn every_powershell_script_parses_in_windows_powershell() {
    let dir = std::env::temp_dir().join(format!("pitcrew-pslint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (n, body) in all_scripts() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice(body.as_bytes());
        std::fs::write(dir.join(format!("{}.ps1", n.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_"))), b).unwrap();
    }
    let check = format!(r#"$bad = 0
Get-ChildItem -LiteralPath '{}' -Filter *.ps1 | ForEach-Object {{
  $t = $null; $e = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($_.FullName, [ref]$t, [ref]$e)
  foreach ($x in $e) {{ $bad++; Write-Output ("{{0}} line {{1}}: {{2}}" -f $_.Name, $x.Extent.StartLineNumber, $x.Message) }}
}}
Write-Output "ERRORS=$bad""#, dir.display());
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &check]).output().expect("powershell");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(text.contains("ERRORS=0"), "PowerShell parse errors:\n{text}");
}
