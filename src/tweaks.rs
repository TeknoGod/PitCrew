use crate::model::GUID_HIGH_PERF;
use crate::util::run_ps;

pub struct Tweak {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub reversible: bool,
    /// PowerShell expression: true when this PC is ALREADY in the state the tweak would create (empty = not checkable).
    pub check: &'static str,
    pub apply: &'static str,
    pub revert: &'static str,
}

// Every reversible tweak records its previous value under HKCU:\Software\Pitcrew so Revert can restore it exactly.
pub const TWEAKS: &[Tweak] = &[
    Tweak {
        id: "power_high", name: "Switch to High performance power plan",
        description: "Stops the CPU being capped by Power saver. Remembers your previous plan. Not recommended on laptops (more heat/noise).",
        reversible: true,
        check: r#"((powercfg /getactivescheme | Out-String) -match '(8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c|e9a42b02-d5df-448d-aa00-03f14749eb61)')"#,
        apply: r#"
$cur = ((powercfg /getactivescheme | Out-String) -replace '(?s).*?([0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}).*','$1')
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name power_prev -Value $cur
powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c
if ($LASTEXITCODE -ne 0) { throw 'This PC does not offer the High performance plan (common on modern-standby laptops).' }
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_power_high -Value 1
'Power plan set to High performance.'"#,
        revert: r#"
$p = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).power_prev
if ($p) { powercfg /setactive $p }
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_power_high -ErrorAction SilentlyContinue
'Previous power plan restored.'"#,
    },
    Tweak {
        id: "game_mode", name: "Enable Windows Game Mode",
        description: "Asks Windows to prioritise a running game and hold back background updates/driver installs while you play. Small but free.",
        reversible: true,
        check: r#"& { $v=(Get-ItemProperty 'HKCU:\Software\Microsoft\GameBar' -ErrorAction SilentlyContinue).AutoGameModeEnabled; ($null -eq $v) -or ($v -eq 1) }"#,
        apply: r#"
$k='HKCU:\Software\Microsoft\GameBar'
New-Item -Path $k -Force | Out-Null
$prev=(Get-ItemProperty $k -ErrorAction SilentlyContinue).AutoGameModeEnabled
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name gamemode_prev -Value $(if($null -eq $prev){-1}else{[int]$prev})
Set-ItemProperty $k -Name AutoGameModeEnabled -Value 1 -Type DWord
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_game_mode -Value 1
'Game Mode enabled.'"#,
        revert: r#"
$k='HKCU:\Software\Microsoft\GameBar'
$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).gamemode_prev
if ($p -eq -1 -or $null -eq $p) { Remove-ItemProperty $k -Name AutoGameModeEnabled -ErrorAction SilentlyContinue } else { Set-ItemProperty $k -Name AutoGameModeEnabled -Value $p -Type DWord }
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_game_mode -ErrorAction SilentlyContinue
'Game Mode setting restored.'"#,
    },
    Tweak {
        id: "transparency_off", name: "Turn off transparency effects",
        description: "Saves a little GPU/CPU on weak or integrated graphics. Changes the look slightly. Takes effect immediately.",
        reversible: true,
        check: r#"((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' -ErrorAction SilentlyContinue).EnableTransparency -eq 0)"#,
        apply: r#"
$k='HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$prev=(Get-ItemProperty $k -ErrorAction SilentlyContinue).EnableTransparency
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name transp_prev -Value $(if($null -eq $prev){1}else{[int]$prev})
Set-ItemProperty $k -Name EnableTransparency -Value 0 -Type DWord
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_transparency_off -Value 1
'Transparency effects off.'"#,
        revert: r#"
$k='HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).transp_prev
Set-ItemProperty $k -Name EnableTransparency -Value $(if($null -eq $p){1}else{$p}) -Type DWord
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_transparency_off -ErrorAction SilentlyContinue
'Transparency effects restored.'"#,
    },
    Tweak {
        id: "mpo_off", name: "Disable Multiplane Overlay (MPO)",
        description: "Community/NVIDIA workaround for flickering, alt-tab stutter and driver crashes on RTX 20-50, GTX 16 and Radeon RX 5000-9000 cards. Sets the Dwm 'OverlayTestMode' value. Needs 'Run as administrator' and a reboot. Only apply if you have those symptoms.",
        reversible: true,
        check: r#"((Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\Dwm' -ErrorAction SilentlyContinue).OverlayTestMode -eq 5)"#,
        apply: r#"
$k='HKLM:\SOFTWARE\Microsoft\Windows\Dwm'
New-ItemProperty -Path $k -Name OverlayTestMode -Value 5 -PropertyType DWord -Force -ErrorAction Stop | Out-Null
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_mpo_off -Value 1
'MPO disabled. Reboot for it to take effect.'"#,
        revert: r#"
Remove-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\Dwm' -Name OverlayTestMode -ErrorAction Stop
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_mpo_off -ErrorAction SilentlyContinue
'MPO restored to default. Reboot for it to take effect.'"#,
    },
    Tweak {
        id: "game_dvr_off", name: "Turn off background game recording (Game DVR)",
        description: "Stops Windows recording gameplay in the background, which costs a little GPU and disk time. Skip it if you use Xbox Game Bar clips. Takes effect next time a game starts.",
        reversible: true,
        check: r#"((Get-ItemProperty 'HKCU:\System\GameConfigStore' -ErrorAction SilentlyContinue).GameDVR_Enabled -eq 0)"#,
        apply: r#"
$k='HKCU:\System\GameConfigStore'
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
$prev=(Get-ItemProperty $k -ErrorAction SilentlyContinue).GameDVR_Enabled
$prev2=(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' -ErrorAction SilentlyContinue).AppCaptureEnabled
Set-ItemProperty HKCU:\Software\Pitcrew -Name dvr_prev -Value $(if($null -eq $prev){-1}else{[int]$prev})
Set-ItemProperty HKCU:\Software\Pitcrew -Name dvr_prev2 -Value $(if($null -eq $prev2){-1}else{[int]$prev2})
New-Item -Path $k -Force | Out-Null
Set-ItemProperty $k -Name GameDVR_Enabled -Value 0 -Type DWord
New-Item -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' -Force | Out-Null
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR' -Name AppCaptureEnabled -Value 0 -Type DWord
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_game_dvr_off -Value 1
'Background game recording off.'"#,
        revert: r#"
$k='HKCU:\System\GameConfigStore'; $k2='HKCU:\Software\Microsoft\Windows\CurrentVersion\GameDVR'
$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue)
if ($p.dvr_prev -eq -1 -or $null -eq $p.dvr_prev) { Remove-ItemProperty $k -Name GameDVR_Enabled -ErrorAction SilentlyContinue } else { Set-ItemProperty $k -Name GameDVR_Enabled -Value $p.dvr_prev -Type DWord }
if ($p.dvr_prev2 -eq -1 -or $null -eq $p.dvr_prev2) { Remove-ItemProperty $k2 -Name AppCaptureEnabled -ErrorAction SilentlyContinue } else { Set-ItemProperty $k2 -Name AppCaptureEnabled -Value $p.dvr_prev2 -Type DWord }
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_game_dvr_off -ErrorAction SilentlyContinue
'Background game recording restored.'"#,
    },
    Tweak {
        id: "mouse_accel_off", name: "Turn off mouse acceleration (Enhance pointer precision)",
        description: "Makes mouse movement 1:1 so aim and cursor feel consistent. This is about feel, not frame rate. Takes effect after you sign out and back in.",
        reversible: true,
        check: r#"((Get-ItemProperty 'HKCU:\Control Panel\Mouse' -ErrorAction SilentlyContinue).MouseSpeed -eq '0')"#,
        apply: r#"
$k='HKCU:\Control Panel\Mouse'
$c=Get-ItemProperty $k
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name mouse_prev -Value ('{0}|{1}|{2}' -f $c.MouseSpeed,$c.MouseThreshold1,$c.MouseThreshold2)
Set-ItemProperty $k -Name MouseSpeed -Value '0'
Set-ItemProperty $k -Name MouseThreshold1 -Value '0'
Set-ItemProperty $k -Name MouseThreshold2 -Value '0'
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_mouse_accel_off -Value 1
'Mouse acceleration off. Sign out and back in to apply.'"#,
        revert: r#"
$k='HKCU:\Control Panel\Mouse'
$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).mouse_prev
if ($p) { $a=$p -split '\|'; Set-ItemProperty $k -Name MouseSpeed -Value $a[0]; Set-ItemProperty $k -Name MouseThreshold1 -Value $a[1]; Set-ItemProperty $k -Name MouseThreshold2 -Value $a[2] }
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_mouse_accel_off -ErrorAction SilentlyContinue
'Mouse settings restored. Sign out and back in to apply.'"#,
    },
    Tweak {
        id: "temp_clean", name: "Delete temp files older than 7 days",
        description: "Clears your user temp folder of files not touched for a week. Files in use are skipped. This CANNOT be undone (the files are deleted, not moved).",
        reversible: false,
        check: r#""#,
        apply: r#"
$before=(Get-ChildItem $env:TEMP -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
Get-ChildItem $env:TEMP -Recurse -Force -ErrorAction SilentlyContinue | Where-Object { -not $_.PSIsContainer -and $_.LastWriteTime -lt (Get-Date).AddDays(-7) } | Remove-Item -Force -ErrorAction SilentlyContinue
$after=(Get-ChildItem $env:TEMP -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
'Freed {0:N0} MB.' -f (($before-$after)/1MB)"#,
        revert: "",
    },
    Tweak {
        id: "fast_startup_off", name: "Turn off Fast Startup",
        description: "Not an FPS tweak. Fast Startup makes 'Shut down' save a hibernation image, so drivers and the kernel never fully reset. Turning it off gives real clean boots, which helps with stuck drivers, devices that vanish and 'a restart fixed it' problems. Cost: a slightly slower cold boot, mostly on hard drives. Needs 'Run as administrator'.",
        reversible: true,
        check: r#"((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' -ErrorAction SilentlyContinue).HiberbootEnabled -eq 0)"#,
        apply: r#"
$k='HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power'
$prev=(Get-ItemProperty $k -ErrorAction SilentlyContinue).HiberbootEnabled
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name faststart_prev -Value $(if($null -eq $prev){1}else{[int]$prev})
Set-ItemProperty -Path $k -Name HiberbootEnabled -Value 0 -Type DWord -ErrorAction Stop
Set-ItemProperty HKCU:\Software\Pitcrew -Name applied_fast_startup_off -Value 1
'Fast Startup off. It takes effect the next time you shut down.'"#,
        revert: r#"
$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).faststart_prev
Set-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' -Name HiberbootEnabled -Value $(if($null -eq $p){1}else{$p}) -Type DWord -ErrorAction Stop
Remove-ItemProperty HKCU:\Software\Pitcrew -Name applied_fast_startup_off -ErrorAction SilentlyContinue
'Fast Startup restored.'"#,
    },
];

/// Ids of tweaks whose end state is already true on this PC, whoever set it (you, Windows or another tool).
pub fn already_on() -> Vec<String> {
    let mut script = String::from("$ErrorActionPreference='SilentlyContinue'\n$r=@{}\n");
    for t in TWEAKS.iter().filter(|t| !t.check.is_empty()) {
        script.push_str(&format!("try {{ $r['{}'] = [bool]({}) }} catch {{ $r['{}'] = $false }}\n", t.id, t.check, t.id));
    }
    script.push_str("$r | ConvertTo-Json -Compress\n");
    parse_state(&run_ps(&script).unwrap_or_default())
}

pub fn parse_state(json: &str) -> Vec<String> {
    serde_json::from_str::<serde_json::Value>(json.trim()).ok()
        .and_then(|v| v.as_object().map(|o| o.iter().filter(|(_, v)| v.as_bool() == Some(true)).map(|(k, _)| k.clone()).collect()))
        .unwrap_or_default()
}

pub fn find(id: &str) -> Option<&'static Tweak> { TWEAKS.iter().find(|t| t.id == id) }

pub fn create_restore_point() -> Result<String, String> {
    run_ps(r#"
Checkpoint-Computer -Description 'Pitcrew before tweak' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop
'Restore point created.'"#)
    .map_err(|e| restore_point_error(&e))
}

/// Windows' own error is a wall of PowerShell text; say what it means and what to do. Nothing has been changed when this is shown.
pub fn restore_point_error(raw: &str) -> String {
    let l = raw.to_lowercase();
    if l.contains("servicedisabled") || l.contains("enabled devices") || l.contains("disabled") {
        "System Protection is turned off on this PC, so Windows can't make a restore point. Nothing was changed. Either turn it on (Guides > Turn on System Protection) or untick 'Create a System Restore point' and apply again; Pitcrew tweaks can be reverted from the Safe tweaks tab either way.".into()
    } else if l.contains("access") || l.contains("denied") || l.contains("administrator") {
        "Windows refused to make a restore point: start Pitcrew with 'Run as administrator'. Nothing was changed.".into()
    } else {
        format!("Couldn't create a restore point, so nothing was changed. Windows said: {}", raw.lines().map(|x| x.trim()).find(|x| !x.is_empty()).unwrap_or("(no details)"))
    }
}

pub fn apply(t: &Tweak, restore_point: bool) -> Result<String, String> {
    let mut msg = String::new();
    if restore_point {
        msg.push_str(&create_restore_point()?);
        msg.push(' ');
    }
    msg.push_str(&run_ps(t.apply)?);
    Ok(msg)
}

pub fn revert(t: &Tweak) -> Result<String, String> {
    if !t.reversible { return Err("This tweak can't be undone.".into()); }
    run_ps(t.revert)
}

/// IDs of tweaks this tool has applied (and not yet reverted) on this PC.
pub fn applied_ids() -> Vec<String> {
    run_ps(r#"(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).PSObject.Properties | Where-Object { $_.Name -like 'applied_*' } | ForEach-Object { $_.Name.Substring(8) }"#)
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

#[allow(dead_code)]
pub const _HIGH_PERF: &str = GUID_HIGH_PERF;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_parsing() {
        let mut on = parse_state(r#"{"power_high":true,"game_mode":false,"mpo_off":true}"#);
        on.sort();
        assert_eq!(on, vec!["mpo_off", "power_high"]);
        assert!(parse_state("").is_empty() && parse_state("garbage").is_empty());
    }
    #[test]
    fn every_checkable_tweak_has_a_check() {
        for t in TWEAKS { if t.reversible { assert!(!t.check.is_empty(), "{} needs a check", t.id); } }
    }

    #[test]
    fn system_protection_off_gets_a_plain_explanation() {
        let raw = "Checkpoint-Computer : ... the service cannot be started because it is disabled or does not have enabled devices associated with it.\nFullyQualifiedErrorId : ServiceDisabled";
        let m = restore_point_error(raw);
        assert!(m.contains("System Protection is turned off") && m.contains("Nothing was changed") && !m.contains("Checkpoint-Computer"));
    }
}
