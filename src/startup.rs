//! Startup manager: lists what runs at sign-in, says what each entry actually is, and can turn entries off
//! the same way Task Manager does (the StartupApproved flag), so nothing is deleted by a plain "disable".
//! Removing an entry backs it up first and can be restored.
use crate::scan::{items, parse_output, s};
use crate::util::run_ps_env;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// "User", "Machine" or "Machine32" (which Run key it lives in).
    pub scope: String,
    pub name: String,
    pub data: String,
    pub enabled: bool,
    /// None when the value isn't a path at all.
    pub exists: Option<bool>,
    pub publisher: String,
    pub signature: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Removed { pub scope: String, pub name: String, pub data: String }

#[derive(Debug, Clone, Default)]
pub struct Startup { pub entries: Vec<Entry>, pub removed: Vec<Removed> }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A normal program with a known publisher or a signature.
    Normal,
    /// The value holds data (an ID, a counter), not a program. Launches nothing.
    NotACommand,
    /// Points at a file that is gone: a leftover.
    Missing,
    /// Runs from a place or with a method that legitimate software rarely uses.
    Check,
}

pub struct Verdict { pub kind: Kind, pub note: String }

fn looks_like_path(data: &str) -> bool { data.contains('\\') || data.contains('/') || data.contains(':') || data.to_lowercase().contains(".exe") }

pub fn is_registry(scope: &str) -> bool { matches!(scope, "User" | "Machine" | "Machine32") }

pub fn scope_label(scope: &str) -> &'static str {
    match scope { "User" => "this user", "Machine" => "all users", "Machine32" => "all users (32-bit)", "Folder" => "Startup folder", "CommonFolder" => "Startup folder, all users", "Task" => "scheduled task", _ => "" }
}

pub fn classify(e: &Entry) -> Verdict {
    let d = e.data.trim();
    let low = d.to_lowercase();
    if !looks_like_path(d) {
        return Verdict { kind: Kind::NotACommand, note: format!(
            "This value holds data, not a program ({}). It launches nothing and costs no startup time. IDs like this are usually left by a game's or app's analytics (for example AppsFlyer's AF_ values).",
            if d.chars().count() > 40 { format!("{}...", d.chars().take(40).collect::<String>()) } else { d.to_string() }) };
    }
    let script_host = ["powershell", "pwsh", "wscript", "cscript", "mshta", "regsvr32 /s /u", "-encodedcommand", " -enc ", "-windowstyle hidden", "-w hidden"].iter().any(|m| low.contains(m));
    let temp = low.contains("\\temp\\") || low.contains("\\appdata\\local\\temp") || low.contains("\\users\\public\\") || low.contains("\\downloads\\");
    if script_host || temp {
        return Verdict { kind: Kind::Check, note: "Runs from a temp/download folder or through a script host. Legitimate software rarely starts this way. Check the file before keeping it, and scan it with Windows Security.".into() };
    }
    if e.exists == Some(false) {
        return Verdict { kind: Kind::Missing, note: "The file it points to no longer exists, so this does nothing. It's a leftover from an uninstalled program and is safe to remove.".into() };
    }
    let signed = e.signature.eq_ignore_ascii_case("Valid") && !e.publisher.is_empty();
    let note = if signed { format!("Signed by {}.", e.publisher.trim_end_matches('.')) } else if e.publisher.is_empty() { "No digital signature found. That's common for small or older programs, but check you recognise it.".into() } else { format!("Signature status: {}.", e.signature) };
    Verdict { kind: Kind::Normal, note }
}

const SCAN_PS: &str = r##"
$ErrorActionPreference='SilentlyContinue'
function Probe($data){ $r=[pscustomobject]@{exists=$null;pub='';sig=''}
  if($data -match '[\\/:]'){ $exe=ExeOf $data; $r.exists=[bool](Test-Path -LiteralPath $exe)
    if($r.exists){ $sg=Get-AuthenticodeSignature -LiteralPath $exe; $r.sig=[string]$sg.Status
      if($sg.SignerCertificate){ $r.pub=($sg.SignerCertificate.Subject -replace '.*CN=("?)([^,"]+).*','$2') } } }
  return $r }
function ApprovedOn($a,$name){ if($a){ $ap=$a.PSObject.Properties[$name]; if($ap -and $ap.Value -is [byte[]] -and $ap.Value.Length -gt 0){ return (($ap.Value[0] -band 1) -eq 0) } }; return $true }
function ExeOf($c){ $c=[Environment]::ExpandEnvironmentVariables($c.Trim()); if($c -match '^"([^"]+)"'){return $Matches[1]}; if($c -match '^(.+?\.(exe|dll|bat|cmd|com|lnk|msc))(\s|$)'){return $Matches[1]}; return $c.Split(' ')[0] }
$base='\Software\Microsoft\Windows\CurrentVersion\'
$defs=@(
 @('User','HKCU:'+$base+'Run','HKCU:'+$base+'Explorer\StartupApproved\Run'),
 @('Machine','HKLM:'+$base+'Run','HKLM:'+$base+'Explorer\StartupApproved\Run'),
 @('Machine32','HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run','HKLM:'+$base+'Explorer\StartupApproved\Run32'))
$entries=@()
foreach($d in $defs){
  $p=Get-ItemProperty -Path $d[1]; if(-not $p){continue}
  $a=Get-ItemProperty -Path $d[2]
  foreach($prop in $p.PSObject.Properties){
    if($prop.Name -like 'PS*'){continue}
    $data=[string]$prop.Value
    $pr=Probe $data
    $entries+=[pscustomobject]@{scope=$d[0];name=$prop.Name;data=$data;enabled=(ApprovedOn $a $prop.Name);exists=$pr.exists;publisher=$pr.pub;signature=$pr.sig}
  }
}
$sh=New-Object -ComObject WScript.Shell
foreach($d in @(@('Folder',[Environment]::GetFolderPath('Startup'),'HKCU:'+$base+'Explorer\StartupApproved\StartupFolder'),@('CommonFolder',[Environment]::GetFolderPath('CommonStartup'),'HKLM:'+$base+'Explorer\StartupApproved\StartupFolder'))){
  if(-not $d[1] -or -not (Test-Path -LiteralPath $d[1])){continue}
  $a=Get-ItemProperty -Path $d[2]
  foreach($f in @(Get-ChildItem -LiteralPath $d[1] -File)){
    if($f.Name -eq 'desktop.ini'){continue}
    $data=$f.FullName
    if($f.Extension -eq '.lnk'){ $l=$sh.CreateShortcut($f.FullName); if($l.TargetPath){ $data=('"'+$l.TargetPath+'" '+$l.Arguments).Trim() } }
    $pr=Probe $data
    $entries+=[pscustomobject]@{scope=$d[0];name=$f.Name;data=$data;enabled=(ApprovedOn $a $f.Name);exists=$pr.exists;publisher=$pr.pub;signature=$pr.sig} } }
foreach($t in @(Get-ScheduledTask)){
  if($t.TaskPath -like '\Microsoft\*'){continue}
  $trig=@($t.Triggers | Where-Object { $_ -and $_.CimClass.CimClassName -in @('MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger') })
  if($trig.Count -eq 0){continue}
  $act=@($t.Actions | Where-Object { $_.Execute })[0]; if(-not $act){continue}
  $data=('"'+$act.Execute.Trim('"')+'" '+$act.Arguments).Trim()
  $pr=Probe $data
  $entries+=[pscustomobject]@{scope='Task';name=($t.TaskPath+$t.TaskName);data=$data;enabled=([string]$t.State -ne 'Disabled');exists=$pr.exists;publisher=$pr.pub;signature=$pr.sig} }
$removed=@()
$bk=Get-ItemProperty -Path 'HKCU:\Software\Pitcrew\StartupBackup'
if($bk){ foreach($prop in $bk.PSObject.Properties){ if($prop.Name -like 'PS*'){continue}; $i=$prop.Name.IndexOf('|'); if($i -gt 0){ $removed+=[pscustomobject]@{scope=$prop.Name.Substring(0,$i);name=$prop.Name.Substring($i+1);data=[string]$prop.Value} } } }
[pscustomobject]@{entries=@($entries);removed=@($removed)} | ConvertTo-Json -Compress -Depth 4
"##;

pub const DEMO_JSON: &str = r#"{"entries":[
{"scope":"User","name":"Steam","data":"\"C:\\Program Files (x86)\\Steam\\steam.exe\" -silent","enabled":true,"exists":true,"publisher":"Valve Corporation","signature":"Valid"},
{"scope":"User","name":"Discord","data":"\"C:\\Users\\Michelle\\AppData\\Local\\Discord\\Update.exe\" --processStart Discord.exe","enabled":true,"exists":true,"publisher":"Discord Inc.","signature":"Valid"},
{"scope":"User","name":"AF_uuid_4126040","data":"ad61ade6-1631-4f52-8746-77bd12e7cec7","enabled":true,"exists":null,"publisher":"","signature":""},
{"scope":"User","name":"AF_counter_4126040","data":"21","enabled":true,"exists":null,"publisher":"","signature":""},
{"scope":"User","name":"Adobe Acrobat Synchronizer","data":"\"C:\\Program Files\\Adobe\\Acrobat DC\\Acrobat\\AdobeCollabSync.exe\"","enabled":true,"exists":true,"publisher":"Adobe Inc.","signature":"Valid"},
{"scope":"Machine","name":"Logi Download Assistant","data":"\"C:\\Program Files\\LogiDownloadAssistant\\bin\\logi_download_assistant.exe\" -system-restarted","enabled":false,"exists":true,"publisher":"Logitech","signature":"Valid"},
{"scope":"Task","name":"\\GoogleUpdateTaskMachineUA","data":"\"C:\\Program Files (x86)\\Google\\Update\\GoogleUpdate.exe\" /ua /installsource scheduler","enabled":true,"exists":true,"publisher":"Google LLC","signature":"Valid"},
{"scope":"Folder","name":"Spotify.lnk","data":"\"C:\\Users\\Michelle\\AppData\\Roaming\\Spotify\\Spotify.exe\" --autostart","enabled":true,"exists":true,"publisher":"Spotify AB","signature":"Valid"},
{"scope":"User","name":"OldUpdater","data":"\"C:\\Program Files\\Gone\\updater.exe\"","enabled":true,"exists":false,"publisher":"","signature":""}
],"removed":[]}"#;

pub fn from_json(text: &str) -> Result<Startup, String> {
    let v = parse_output(text, "startup list")?;
    let entries = items(&v, "entries").into_iter().map(|e| Entry {
        scope: s(e, "scope"), name: s(e, "name"), data: s(e, "data"),
        enabled: e.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
        exists: e.get("exists").and_then(|x| x.as_bool()),
        publisher: s(e, "publisher"), signature: s(e, "signature"),
    }).collect();
    let removed = items(&v, "removed").into_iter().map(|e| Removed { scope: s(e, "scope"), name: s(e, "name"), data: s(e, "data") }).collect();
    Ok(Startup { entries, removed })
}

pub fn scan(demo: bool) -> Result<Startup, String> {
    if demo { return from_json(DEMO_JSON); }
    from_json(&run_ps_env(SCAN_PS, &[])?)
}

const SCOPE_PS: &str = r##"
$base='\Software\Microsoft\Windows\CurrentVersion\'
switch($env:PC_SCOPE){
  'User'      { $run='HKCU:'+$base+'Run';  $ap='HKCU:'+$base+'Explorer\StartupApproved\Run' }
  'Machine'   { $run='HKLM:'+$base+'Run';  $ap='HKLM:'+$base+'Explorer\StartupApproved\Run' }
  'Machine32' { $run='HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run'; $ap='HKLM:'+$base+'Explorer\StartupApproved\Run32' }
  'Folder'       { $run=$null; $ap='HKCU:'+$base+'Explorer\StartupApproved\StartupFolder' }
  'CommonFolder' { $run=$null; $ap='HKLM:'+$base+'Explorer\StartupApproved\StartupFolder' }
  default     { throw 'Unknown startup location.' }
}
$name=$env:PC_NAME
"##;

fn friendly(e: String) -> String {
    let l = e.to_lowercase();
    if l.contains("not allowed") || l.contains("denied") || l.contains("unauthorized") { "Windows refused: this entry is machine-wide, so Pitcrew needs 'Run as administrator' to change it.".into() } else { e }
}

/// Turn an entry off or on the way Task Manager does. Nothing is deleted.
pub fn set_enabled(scope: &str, name: &str, enable: bool) -> Result<String, String> {
    if scope == "Task" {
        let script = r##"$ErrorActionPreference='Stop'
$n=$env:PC_NAME; $i=$n.LastIndexOf('\')
$path=$n.Substring(0,$i+1); $tn=$n.Substring($i+1)
if($env:PC_ENABLE -eq '1'){ Enable-ScheduledTask -TaskPath $path -TaskName $tn | Out-Null; "Turned on: $tn." } else { Disable-ScheduledTask -TaskPath $path -TaskName $tn | Out-Null; "Turned off: $tn. The scheduled task stays, it just won't run." }
"##;
        return run_ps_env(script, &[("PC_NAME", name), ("PC_ENABLE", if enable { "1" } else { "0" })]).map(|o| o.trim().to_string()).map_err(friendly);
    }
    let script = format!(r##"{SCOPE_PS}
$ErrorActionPreference='Stop'
if(-not (Test-Path -LiteralPath $ap)){{ New-Item -Path $ap -Force | Out-Null }}
$b=New-Object byte[] 12
if($env:PC_ENABLE -eq '0'){{ $b[0]=3; [BitConverter]::GetBytes([DateTime]::UtcNow.ToFileTimeUtc()).CopyTo($b,4) }} else {{ $b[0]=2 }}
New-ItemProperty -Path $ap -Name $name -PropertyType Binary -Value $b -Force | Out-Null
if($env:PC_ENABLE -eq '0'){{ "Turned off: $name. It will not start at sign-in." }} else {{ "Turned on: $name." }}
"##);
    run_ps_env(&script, &[("PC_SCOPE", scope), ("PC_NAME", name), ("PC_ENABLE", if enable { "1" } else { "0" })]).map(|o| o.trim().to_string()).map_err(friendly)
}

/// Delete an entry, after copying it to HKCU:\Software\Pitcrew\StartupBackup so it can be restored.
pub fn remove(scope: &str, name: &str) -> Result<String, String> {
    if !is_registry(scope) { return Err("Only registry entries can be removed here; turn this one off instead.".into()); }
    let script = format!(r##"{SCOPE_PS}
$ErrorActionPreference='Stop'
$val=Get-ItemPropertyValue -Path $run -Name $name
New-Item -Path 'HKCU:\Software\Pitcrew\StartupBackup' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\Software\Pitcrew\StartupBackup' -Name ($env:PC_SCOPE+'|'+$name) -Value ([string]$val)
Remove-ItemProperty -Path $run -Name $name -ErrorAction Stop
"Removed: $name (backed up, you can restore it from the list below)."
"##);
    run_ps_env(&script, &[("PC_SCOPE", scope), ("PC_NAME", name)]).map(|o| o.trim().to_string()).map_err(friendly)
}

pub fn restore(scope: &str, name: &str) -> Result<String, String> {
    if !is_registry(scope) { return Err("Unknown startup location.".into()); }
    let script = format!(r##"{SCOPE_PS}
$ErrorActionPreference='Stop'
$bk='HKCU:\Software\Pitcrew\StartupBackup'
$val=Get-ItemPropertyValue -Path $bk -Name ($env:PC_SCOPE+'|'+$name)
Set-ItemProperty -Path $run -Name $name -Value $val -Type String
Remove-ItemProperty -Path $bk -Name ($env:PC_SCOPE+'|'+$name) -ErrorAction SilentlyContinue
"Restored: $name."
"##);
    run_ps_env(&script, &[("PC_SCOPE", scope), ("PC_NAME", name)]).map(|o| o.trim().to_string()).map_err(friendly)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(data: &str, exists: Option<bool>, publisher: &str, sig: &str) -> Entry { Entry { data: data.into(), exists, publisher: publisher.into(), signature: sig.into(), ..Default::default() } }

    #[test]
    fn the_appsflyer_values_are_data_not_commands() {
        assert_eq!(classify(&e("ad61ade6-1631-4f52-8746-77bd12e7cec7", None, "", "")).kind, Kind::NotACommand);
        assert_eq!(classify(&e("21", None, "", "")).kind, Kind::NotACommand);
    }
    #[test]
    fn real_entries_from_the_users_pc_are_normal() {
        for d in [r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#, r#""C:\Users\Michelle\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#,
                  r#"C:\Windows\system32\rundll32.exe C:\Windows\System32\LogiLDA.dll,LogiFetch"#, r#"F:\Riot Games\Riot Client\RiotClientServices.exe --launch-background-mode"#] {
            assert_eq!(classify(&e(d, Some(true), "Vendor", "Valid")).kind, Kind::Normal, "{d}");
        }
    }
    #[test]
    fn missing_files_and_script_hosts_are_flagged() {
        assert_eq!(classify(&e(r#""C:\Program Files\Gone\x.exe""#, Some(false), "", "")).kind, Kind::Missing);
        assert_eq!(classify(&e(r#"powershell.exe -WindowStyle Hidden -enc AAAA"#, Some(true), "", "")).kind, Kind::Check);
        assert_eq!(classify(&e(r#"C:\Users\x\AppData\Local\Temp\a.exe"#, Some(true), "", "")).kind, Kind::Check);
    }
    #[test]
    fn demo_parses_with_the_disabled_and_data_entries() {
        let s = from_json(DEMO_JSON).unwrap();
        assert_eq!(s.entries.len(), 9);
        assert!(s.entries.iter().any(|x| x.scope == "Task") && s.entries.iter().any(|x| x.scope == "Folder"));
        assert!(s.entries.iter().any(|x| !x.enabled && x.name.contains("Logi")));
        assert_eq!(s.entries.iter().filter(|x| classify(x).kind == Kind::NotACommand).count(), 2);
    }
    #[test]
    fn actions_refuse_off_windows_cleanly() {
        if !cfg!(windows) { assert!(set_enabled("User", "x", false).is_err()); }
    }
}
