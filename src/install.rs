//! One-click driver installs. Deliberately only two routes, both verified by someone other than us:
//!   1. Windows Update (Microsoft-signed drivers, through the Windows Update Agent API)
//!   2. winget, restricted to a fixed allowlist of official vendor packages (winget checks installer hashes)
//! Nothing is ever downloaded from a URL we construct ourselves. Both routes need administrator rights.
use crate::tweaks::create_restore_point;
use crate::util::run_ps;

/// (winget package id, label). Checked against the live winget catalogue before every install.
pub const ALLOWED_WINGET: &[(&str, &str)] = &[
    ("Nvidia.NvidiaApp", "NVIDIA App"),
    ("Intel.IntelDriverAndSupportAssistant", "Intel Driver & Support Assistant"),
    ("CrystalDewWorld.CrystalDiskInfo", "CrystalDiskInfo"),
    ("REALiX.HWiNFO", "HWiNFO"),
    ("Guru3D.Afterburner", "MSI Afterburner"),
];

/// Official-app package for a GPU vendor, if we offer one. AMD has none here on purpose: use Windows Update or AMD's page.
pub fn winget_for_vendor(vendor: &str) -> Option<(&'static str, &'static str)> {
    match vendor {
        "NVIDIA" => Some(ALLOWED_WINGET[0]),
        "Intel" => Some(ALLOWED_WINGET[1]),
        _ => None,
    }
}

pub fn is_admin() -> bool {
    run_ps(r#"([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)"#)
        .map(|s| s.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn need_admin() -> Result<(), String> {
    if is_admin() { Ok(()) } else { Err("Installing needs 'Run as administrator'. Close Pitcrew, right-click it and choose Run as administrator.".into()) }
}

/// Titles of driver updates Windows Update has waiting but not installed.
pub fn pending_windows_update_drivers() -> Result<Vec<String>, String> {
    let out = run_ps(r#"
$s = New-Object -ComObject Microsoft.Update.Session
$r = $s.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver' and IsHidden=0")
foreach ($u in $r.Updates) { $u.Title }"#)?;
    Ok(out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

pub fn install_windows_update_drivers(restore_point: bool) -> Result<String, String> {
    need_admin()?;
    let mut msg = String::new();
    if restore_point { msg.push_str(&create_restore_point()?); msg.push(' '); }
    msg.push_str(&run_ps(r#"
$s = New-Object -ComObject Microsoft.Update.Session
$r = $s.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver' and IsHidden=0")
if ($r.Updates.Count -eq 0) { 'No driver updates are waiting.' } else {
  $c = New-Object -ComObject Microsoft.Update.UpdateColl
  foreach ($u in $r.Updates) { if (-not $u.EulaAccepted) { $u.AcceptEula() }; [void]$c.Add($u) }
  $d = $s.CreateUpdateDownloader(); $d.Updates = $c; [void]$d.Download()
  $i = $s.CreateUpdateInstaller(); $i.Updates = $c; $ir = $i.Install()
  'Installed {0} driver update(s). Result code {1} (2 = success). Restart needed: {2}.' -f $c.Count, $ir.ResultCode, $ir.RebootRequired
}"#)?);
    Ok(msg)
}

pub fn winget_install(id: &str, restore_point: bool) -> Result<String, String> {
    if !ALLOWED_WINGET.iter().any(|(a, _)| *a == id) {
        return Err(format!("'{id}' is not on the approved list."));
    }
    need_admin()?;
    let mut msg = String::new();
    if restore_point { msg.push_str(&create_restore_point()?); msg.push(' '); }
    // id is from the allowlist above, so interpolating it is safe. Verify it still exists before installing.
    msg.push_str(&run_ps(&format!(r#"
$id = '{id}'
winget show --id $id --exact --source winget --accept-source-agreements | Out-Null
if ($LASTEXITCODE -ne 0) {{ throw "winget no longer lists $id, so nothing was installed. Use the vendor link instead." }}
winget install --id $id --exact --source winget --silent --accept-package-agreements --accept-source-agreements | Out-String
if ($LASTEXITCODE -ne 0) {{ throw "winget exited with code $LASTEXITCODE." }}
'Installed.'"#))?);
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vendors() {
        assert!(winget_for_vendor("NVIDIA").is_some());
        assert!(winget_for_vendor("AMD").is_none());
        assert!(winget_for_vendor("Microsoft").is_none());
    }
    #[test]
    fn rejects_unlisted_package() {
        assert!(winget_install("Evil.Package; calc", false).unwrap_err().contains("approved"));
    }
    #[test]
    fn allowlist_ids_are_plain() {
        for (id, _) in ALLOWED_WINGET { assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')); }
    }
}
