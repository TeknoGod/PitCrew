//! Self-update from this project's GitHub Releases. One request to GitHub to check; nothing is sent about your PC.
//! An update is only installed if the download is from this repo's releases AND matches the SHA-256 GitHub published for it.
use crate::util::run_ps_env;
use serde_json::Value;

pub const REPO: &str = "TeknoGod/PitCrew";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ASSET: &str = "pitcrew.exe";

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub url: String,
    pub sha256: Option<String>,
}

pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next().unwrap_or("0").parse().ok()?;
    let c = it.next().unwrap_or("0").parse().ok()?;
    Some((a, b, c))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn allowed_url(url: &str) -> bool {
    let prefix = format!("https://github.com/{REPO}/releases/download/").to_lowercase();
    url.to_lowercase().starts_with(&prefix) && !url.contains("..")
}

/// Parse GitHub's "latest release" JSON. Returns None when it isn't newer than `current` or has no usable asset.
pub fn from_release_json(text: &str, current: &str) -> Result<Option<Update>, String> {
    let v: Value = serde_json::from_str(text.trim()).map_err(|e| format!("could not read release info: {e}"))?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("");
    if !is_newer(tag, current) { return Ok(None); }
    let assets = match v.get("assets") {
        Some(Value::Array(a)) => a.clone(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => vec![],
    };
    let asset = assets.iter().find(|a| a.get("name").and_then(|n| n.as_str()).map_or(false, |n| n.eq_ignore_ascii_case(ASSET)));
    let Some(asset) = asset else { return Ok(None) };
    let url = asset.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
    if !allowed_url(&url) { return Err("The release's download link isn't from this project's GitHub releases, so it was ignored.".into()); }
    let sha256 = asset.get("digest").and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_lowercase());
    Ok(Some(Update {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: v.get("body").and_then(|b| b.as_str()).unwrap_or("").trim().chars().take(1500).collect(),
        page: v.get("html_url").and_then(|u| u.as_str()).unwrap_or("").to_string(),
        url, sha256,
    }))
}

const PS_HEADERS: &str = "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12\n";

pub fn check() -> Result<Option<Update>, String> {
    if !cfg!(windows) { return Ok(None); }
    let api = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let script = format!("{PS_HEADERS}Invoke-RestMethod -Uri $env:PITCREW_URL -Headers @{{'User-Agent'='Pitcrew'}} | ConvertTo-Json -Depth 6 -Compress");
    match run_ps_env(&script, &[("PITCREW_URL", &api)]) {
        Ok(json) => from_release_json(&json, VERSION),
        Err(e) if e.contains("404") || e.to_lowercase().contains("not found") => Ok(None), // no releases published yet
        Err(e) => Err(format!("Couldn't check for updates: {e}")),
    }
}

/// Download `url` to `out` and check its SHA-256 against `expected_sha` (lowercase hex). On a mismatch the file is deleted.
pub fn download_verified(url: &str, out: &std::path::Path, expected_sha: &str) -> Result<(), String> {
    if let Some(dir) = out.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let _ = std::fs::remove_file(out);
    let script = format!("{PS_HEADERS}Invoke-WebRequest -Uri $env:PITCREW_URL -OutFile $env:PITCREW_OUT -UseBasicParsing -Headers @{{'User-Agent'='Pitcrew'}}\n(Get-FileHash -Algorithm SHA256 -LiteralPath $env:PITCREW_OUT).Hash");
    let got = run_ps_env(&script, &[("PITCREW_URL", url), ("PITCREW_OUT", &out.to_string_lossy())])?;
    if !got.trim().eq_ignore_ascii_case(expected_sha.trim()) {
        let _ = std::fs::remove_file(out);
        return Err("The download doesn't match the publisher's checksum, so it was thrown away.".into());
    }
    Ok(())
}

/// Download, verify and swap in the new exe. The caller should then start the new copy and exit.
pub fn apply(u: &Update) -> Result<std::path::PathBuf, String> {
    if !cfg!(windows) { return Err("Updating only works on Windows.".into()); }
    if !allowed_url(&u.url) { return Err("Refusing to download from an unexpected address.".into()); }
    let Some(expected) = &u.sha256 else {
        return Err("This release has no checksum, so I won't install it automatically. Download it from the release page instead.".into());
    };
    let dir = std::env::temp_dir().join("pitcrew-update");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let new = dir.join("pitcrew-new.exe");
    let _ = std::fs::remove_file(&new);
    let script = format!("{PS_HEADERS}Invoke-WebRequest -Uri $env:PITCREW_URL -OutFile $env:PITCREW_OUT -UseBasicParsing -Headers @{{'User-Agent'='Pitcrew'}}\n(Get-FileHash -Algorithm SHA256 -LiteralPath $env:PITCREW_OUT).Hash");
    let got = run_ps_env(&script, &[("PITCREW_URL", &u.url), ("PITCREW_OUT", &new.to_string_lossy())])?;
    if !got.trim().eq_ignore_ascii_case(expected) {
        let _ = std::fs::remove_file(&new);
        return Err("The download doesn't match GitHub's checksum, so it was thrown away and nothing was changed.".into());
    }
    let bytes = std::fs::read(&new).map_err(|e| e.to_string())?;
    if bytes.len() < 100_000 || &bytes[..2] != b"MZ" {
        let _ = std::fs::remove_file(&new);
        return Err("The downloaded file isn't a Windows program, so nothing was changed.".into());
    }
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = cur.with_file_name("pitcrew.old.exe");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&cur, &old).map_err(|e| format!("Couldn't replace the running program (if Pitcrew is installed in Program Files, start it with 'Run as administrator' once to update): {e}"))?;
    if let Err(e) = std::fs::write(&cur, &bytes) {
        let _ = std::fs::rename(&old, &cur); // put the old one back
        return Err(format!("Couldn't write the new version, the old one was restored: {e}"));
    }
    let _ = std::fs::remove_file(&new);
    Ok(cur)
}

/// Remove the previous version left behind by the last update.
pub fn cleanup_old() {
    if let Ok(cur) = std::env::current_exe() { let _ = std::fs::remove_file(cur.with_file_name("pitcrew.old.exe")); }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REL: &str = r#"{"tag_name":"v0.3.0","html_url":"https://github.com/TeknoGod/PitCrew/releases/tag/v0.3.0","body":"Notes",
      "assets":[{"name":"pitcrew.exe","browser_download_url":"https://github.com/TeknoGod/PitCrew/releases/download/v0.3.0/pitcrew.exe","digest":"sha256:ABCDEF"}]}"#;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10"), Some((0, 10, 0)));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }
    #[test]
    fn parses_newer_release() {
        let u = from_release_json(REL, "0.2.0").unwrap().unwrap();
        assert_eq!(u.version, "0.3.0");
        assert_eq!(u.sha256.as_deref(), Some("abcdef"));
    }
    #[test]
    fn ignores_same_or_older() {
        assert!(from_release_json(REL, "0.3.0").unwrap().is_none());
        assert!(from_release_json(REL, "1.0.0").unwrap().is_none());
    }
    #[test]
    fn rejects_foreign_download_url() {
        let evil = REL.replace("TeknoGod/PitCrew/releases/download", "evil.example/x");
        assert!(from_release_json(&evil, "0.1.0").is_err());
        let evil2 = REL.replace("https://github.com/TeknoGod/PitCrew/releases/download", "https://github.com.evil.com/TeknoGod/PitCrew/releases/download");
        assert!(from_release_json(&evil2, "0.1.0").is_err());
    }
    #[test]
    fn missing_asset_means_no_update() {
        let none = REL.replace("pitcrew.exe\",\"browser", "other.zip\",\"browser");
        assert!(from_release_json(&none, "0.1.0").unwrap().is_none());
    }
}
