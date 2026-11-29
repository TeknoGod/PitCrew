use std::process::{Command, Stdio};

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn today_days() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    secs / 86400
}

/// "YYYY-MM-DD" for a unix timestamp (UTC).
pub fn date_from_unix(secs: i64) -> String {
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parse "YYYY-MM-DD" into days since epoch.
pub fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.trim().split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.get(..2).unwrap_or("1").parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1990 {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// PowerShell helper: HDD or SSD for a physical disk, even when Windows reports MediaType as "Unspecified".
pub const MEDIA_FN: &str = r##"
function MediaOf($pd){
  if(-not $pd){ return '' }
  $m=[string]$pd.MediaType
  if($m -eq 'HDD' -or $m -eq 'SSD' -or $m -eq 'SCM'){ return $m }
  if([string]$pd.BusType -eq 'NVMe'){ return 'SSD' }
  if($null -ne $pd.SpindleSpeed){
    $sp=[uint64]$pd.SpindleSpeed
    if($sp -eq 0){ return 'SSD' }
    if($sp -lt 4294967295){ return 'HDD' }
  }
  return ''
}
"##;

/// Run a PowerShell script. Windows only.
pub fn run_ps(script: &str) -> Result<String, String> { run_ps_env(script, &[]) }

/// Same, but values reach the script as environment variables ($env:NAME), never pasted into the script text.
/// The script goes through a temporary .ps1 file (UTF-8 with BOM), which behaves the same on every Windows setup,
/// unlike feeding PowerShell line by line through stdin.
#[cfg(test)]
thread_local! {
    /// When set (tests only), scripts are collected instead of run, so the test suite can parse every one of them.
    pub static CAPTURE: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

pub fn run_ps_env(script: &str, env: &[(&str, &str)]) -> Result<String, String> {
    #[cfg(test)]
    {
        let captured = CAPTURE.with(|c| c.borrow_mut().as_mut().map(|v| v.push(script.to_string())).is_some());
        if captured { return Err("captured for parse check".into()); }
    }
    if !cfg!(windows) {
        return Err("This action only works on Windows.".into());
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let file = std::env::temp_dir().join(format!("pitcrew-{}-{}.ps1", std::process::id(), nanos));
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend_from_slice(script.as_bytes());
    std::fs::write(&file, body).map_err(|e| format!("could not write a temporary script: {e}"))?;
    let result = run_file(&file, env);
    let _ = std::fs::remove_file(&file);
    result
}

fn run_file(file: &std::path::Path, env: &[(&str, &str)]) -> Result<String, String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env { cmd.env(k, v); }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("could not start PowerShell: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim_start_matches('\u{feff}').trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stdout.is_empty() && out.status.success() {
        Ok(stdout) // warnings on stderr must not be glued onto the data
    } else if out.status.success() {
        if stderr.is_empty() { Ok(stdout) } else { Err(stderr) }
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

/// Open a URL (or ms-settings: link) with the OS default handler.
pub fn open_target(target: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("cmd").args(["/C", "start", "", target]).creation_flags(0x0800_0000).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(parse_date("2000-03-01").unwrap() - parse_date("2000-02-28").unwrap(), 2);
        assert!(parse_date("garbage").is_none());
        assert_eq!(date_from_unix(0), "1970-01-01");
        assert_eq!(date_from_unix(1_764_374_400), "2025-11-29");
        let d = parse_date("2026-02-28").unwrap();
        assert_eq!(date_from_unix(d * 86400 + 5), "2026-02-28");
    }
}

/// Start a new elevated copy of Pitcrew (Windows asks for permission) and close this one.
pub fn relaunch_as_admin() {
    #[cfg(windows)]
    {
        if let Ok(exe) = std::env::current_exe() {
            let ok = run_ps_env("Start-Process -FilePath $env:PC_EXE -Verb RunAs", &[("PC_EXE", &exe.to_string_lossy())]).is_ok();
            if ok { std::process::exit(0); }
        }
    }
}

/// Restart Windows in 10 seconds (the user confirmed in the app).
pub fn restart_pc() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("shutdown").args(["/r", "/t", "10", "/c", "Pitcrew: restarting to finish your tweaks"]).creation_flags(0x0800_0000).spawn();
    }
}
