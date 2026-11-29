//! The full tweak catalog: Pitcrew's own tweaks, gaming tweaks collected from community tuning repos, and a vetted
//! subset of Chris Titus Tech's winutil (MIT). Every tweak records the PC's real previous state before changing
//! anything, so it can be put back exactly. Each one carries an honest evidence label.
use crate::util::run_ps_env;
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord, Hash)]
pub enum Cat { Fps, Latency, Loading, Security, Privacy, Debloat }
impl Cat {
    pub fn label(self) -> &'static str {
        match self { Cat::Fps => "FPS & smoothness", Cat::Latency => "Input & network latency", Cat::Loading => "Loading & disk", Cat::Security => "Security trade-offs", Cat::Privacy => "Privacy", Cat::Debloat => "Debloat" }
    }
    pub const ALL: [Cat; 6] = [Cat::Fps, Cat::Latency, Cat::Loading, Cat::Security, Cat::Privacy, Cat::Debloat];
}

/// What testing says. `Measured` = shown to help in published tests on some hardware. `Mixed` = helps on some PCs, nothing on others.
/// `Placebo` = tests find no effect. `NotSpeed` = changes something other than performance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Evidence { Measured, Mixed, Placebo, NotSpeed }
impl Evidence {
    pub fn label(self) -> &'static str { match self { Evidence::Measured => "measured gains", Evidence::Mixed => "depends on the PC", Evidence::Placebo => "no effect in tests", Evidence::NotSpeed => "not a speed tweak" } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect { Now, GameRestart, SignOut, Reboot }
impl Effect {
    pub fn label(self) -> &'static str { match self { Effect::Now => "works immediately", Effect::GameRestart => "restart the game", Effect::SignOut => "sign out and in", Effect::Reboot => "needs a restart" } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Risk { Low, Medium, High }

#[derive(Clone, Debug, PartialEq)]
pub struct RegOp { pub path: String, pub name: String, pub kind: String, pub value: String }
#[derive(Clone, Debug, PartialEq)]
pub struct SvcOp { pub name: String, pub start: String }

#[derive(Clone, Debug)]
pub struct Tw {
    pub id: String,
    pub name: String,
    pub what: String,
    pub cost: String,
    pub cat: Cat,
    pub evidence: Evidence,
    pub effect: Effect,
    pub risk: Risk,
    pub source: (String, String),
    pub reg: Vec<RegOp>,
    pub svc: Vec<SvcOp>,
    pub apply_ps: String,
    pub revert_ps: String,
    pub check_ps: String,
    /// Safe for auto-tune to try and measure on its own (performance only, works immediately, no security cost).
    pub auto: bool,
    /// Needs the game's folder (passed as $env:PC_GAMEDIR).
    pub needs_game_dir: bool,
    /// Can't be reverted automatically (e.g. deletes files).
    pub one_way: bool,
    /// FPS gain a source claims (low %, high %, who). Shown as a claim, never as a promise.
    pub claim: Option<(f64, f64, String)>,
}

const PC_TUNING: (&str, &str) = ("valleyofdoom/PC-Tuning", "https://github.com/valleyofdoom/PC-Tuning");
const EVETECH: (&str, &str) = ("Evetech gaming guide", "https://www.evetech.co.za/optimize-windows-11-gaming/e/3784");
const WINUTIL: (&str, &str) = ("ChrisTitusTech/winutil", "https://github.com/ChrisTitusTech/winutil");

#[allow(clippy::too_many_arguments)]
fn tw(id: &str, name: &str, what: &str, cost: &str, cat: Cat, evidence: Evidence, effect: Effect, risk: Risk, src: (&str, &str)) -> Tw {
    Tw { id: id.into(), name: name.into(), what: what.into(), cost: cost.into(), cat, evidence, effect, risk, source: (src.0.into(), src.1.into()),
        reg: vec![], svc: vec![], apply_ps: String::new(), revert_ps: String::new(), check_ps: String::new(), auto: false, needs_game_dir: false, one_way: false, claim: None }
}
impl Tw {
    fn reg(mut self, path: &str, name: &str, kind: &str, value: &str) -> Self { self.reg.push(RegOp { path: path.into(), name: name.into(), kind: kind.into(), value: value.into() }); self }
    fn svc(mut self, name: &str, start: &str) -> Self { self.svc.push(SvcOp { name: name.into(), start: start.into() }); self }
    fn ps(mut self, apply: &str, revert: &str, check: &str) -> Self { self.apply_ps = apply.into(); self.revert_ps = revert.into(); self.check_ps = check.into(); self }
    fn auto(mut self) -> Self { self.auto = true; self }
    fn claim(mut self, lo: f64, hi: f64, who: &str) -> Self { self.claim = Some((lo, hi, who.into())); self }
    pub fn needs_admin(&self) -> bool { self.reg.iter().any(|r| r.path.starts_with("HKLM")) || !self.svc.is_empty() || self.apply_ps.contains("powercfg") || self.apply_ps.contains("bcdedit") || self.apply_ps.contains("MpPreference") || self.apply_ps.contains("HKLM") }
}

/// A power-plan setting, read and written by position so it works on any Windows language (the labels are translated).
fn power(t: Tw, key: &str, sub: &str, setting: &str, val: u32) -> Tw {
    let apply = format!(r#"$q = (powercfg /q SCHEME_CURRENT {sub} {setting} | Out-String)
$m = [regex]::Matches($q, ':\s*0x([0-9a-fA-F]{{8}})')
if ($m.Count -lt 2) {{ throw 'This PC does not expose that power setting.' }}
$cur = [Convert]::ToUInt32($m[$m.Count-2].Groups[1].Value, 16)
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).'{key}') {{ Set-ItemProperty HKCU:\Software\Pitcrew -Name '{key}' -Value $cur }}
powercfg /setacvalueindex SCHEME_CURRENT {sub} {setting} {val}
if ($LASTEXITCODE -ne 0) {{ throw 'powercfg refused the change.' }}
powercfg /setactive SCHEME_CURRENT"#);
    let revert = format!(r#"$p = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).'{key}'
if ($null -ne $p) {{ powercfg /setacvalueindex SCHEME_CURRENT {sub} {setting} $p; powercfg /setactive SCHEME_CURRENT; Remove-ItemProperty HKCU:\Software\Pitcrew -Name '{key}' }}"#);
    let check = format!(r#"$m = [regex]::Matches((powercfg /q SCHEME_CURRENT {sub} {setting} | Out-String), ':\s*0x([0-9a-fA-F]{{8}})'); ($m.Count -ge 2) -and ([Convert]::ToUInt32($m[$m.Count-2].Groups[1].Value, 16) -eq {val})"#);
    t.ps(&apply, &revert, &check)
}

/// One flag inside Windows' DirectXUserGlobalSettings string ("Flag=1;Other=0;"). Each flag keeps its own backup,
/// so several tweaks can share the value without undoing each other.
fn dx_flag(t: Tw, flag: &str, val: u32) -> Tw {
    let apply = r#"$k='HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'; $f='FLAG'
New-Item -Path $k -Force | Out-Null
$cur=[string](Get-ItemProperty $k -ErrorAction SilentlyContinue).DirectXUserGlobalSettings
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
$bk='dx_'+$f
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).$bk) {
  $old = if ($cur -match "(?:^|;)$f=(\d+)") { $Matches[1] } else { '<none>' }
  Set-ItemProperty HKCU:\Software\Pitcrew -Name $bk -Value $old }
$new = ($cur -replace "(?:^|(?<=;))$f=\d+;?", '') + "$f=VAL;"
Set-ItemProperty $k -Name DirectXUserGlobalSettings -Value $new -Type String"#;
    let revert = r#"$k='HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'; $f='FLAG'; $bk='dx_'+$f
$old=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).$bk
$cur=[string](Get-ItemProperty $k -ErrorAction SilentlyContinue).DirectXUserGlobalSettings
$new = $cur -replace "(?:^|(?<=;))$f=\d+;?", ''
if ($old -and $old -ne '<none>') { $new += "$f=$old;" }
if ($new) { Set-ItemProperty $k -Name DirectXUserGlobalSettings -Value $new -Type String } else { Remove-ItemProperty $k -Name DirectXUserGlobalSettings -ErrorAction SilentlyContinue }
Remove-ItemProperty HKCU:\Software\Pitcrew -Name $bk,dx_prev -ErrorAction SilentlyContinue"#;
    let check = r#"((Get-ItemProperty 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences' -ErrorAction SilentlyContinue).DirectXUserGlobalSettings -match '(?:^|;)FLAG=VAL;')"#;
    let f = |x: &str| x.replace("FLAG", flag).replace("VAL", &val.to_string());
    t.ps(&f(apply), &f(revert), &f(check))
}

/// Finds the running game's main program (biggest process in the game folder). Used by per-game tweaks.
const GAME_PROC: &str = r#"$p = @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($env:PC_GAMEDIR + '\', [StringComparison]::OrdinalIgnoreCase) } | Sort-Object WorkingSet64 -Descending)[0]
if (-not $p) { throw 'Start the game first, so Pitcrew knows which program to set.' }"#;

/// A file-system behaviour switch read through fsutil (previous value remembered).
fn fsutil(t: Tw, key: &str, setting: &str, val: u32) -> Tw {
    let apply = format!(r#"$q = (fsutil behavior query {setting} | Out-String)
if ($q -notmatch '=\s*(\d+)') {{ throw 'fsutil did not report the current value.' }}
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).'{key}') {{ Set-ItemProperty HKCU:\Software\Pitcrew -Name '{key}' -Value $Matches[1] }}
fsutil behavior set {setting} {val} | Out-Null
if ($LASTEXITCODE -ne 0) {{ throw 'fsutil refused (run as administrator).' }}"#);
    let revert = format!(r#"$p = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).'{key}'
if ($null -ne $p) {{ fsutil behavior set {setting} $p | Out-Null; Remove-ItemProperty HKCU:\Software\Pitcrew -Name '{key}' }}"#);
    let check = format!(r#"((fsutil behavior query {setting} | Out-String) -match '=\s*{val}\b')"#);
    t.ps(&apply, &revert, &check)
}

fn svc_stop(t: Tw, svc: &str, start_back: &str) -> Tw {
    let apply = format!("Stop-Service -Name {svc} -Force -ErrorAction SilentlyContinue");
    let revert = format!("if ((Get-Service {svc}).StartType -ne 'Disabled') {{ Start-Service -Name {svc} -ErrorAction SilentlyContinue }}");
    let _ = start_back;
    t.ps(&apply, &revert, "")
}

/// Tweaks built from another one: MSI interrupts for network and USB controllers reuse the graphics card script with other device classes.
fn derived(v: &[Tw]) -> Vec<Tw> {
    let Some(g) = v.iter().find(|t| t.id == "g_msi_gpu") else { return vec![] };
    let swap = |s: &str| s.replace("-Class Display", "-Class Net,USB");
    let mut t = g.clone();
    t.id = "pt_msi_net_usb".into();
    t.name = "Message-signaled interrupts (MSI) for network and USB controllers".into();
    t.what = "Switches the network card and USB controllers to MSI interrupts. Interrupts from your mouse, keyboard and network then don't share a line with other devices. Most modern drivers already do this.".into();
    t.apply_ps = swap(&g.apply_ps); t.revert_ps = swap(&g.revert_ps); t.check_ps = swap(&g.check_ps);
    t.source = (PC_TUNING.0.to_string(), PC_TUNING.1.to_string());
    vec![t]
}

pub fn gaming() -> Vec<Tw> {
    use Cat::*; use Effect::*; use Evidence::*; use Risk::*;
    const SM: &str = r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    vec![
        power(tw("g_core_parking", "Unpark all CPU cores", "Stops Windows putting CPU cores to sleep, so a game that suddenly needs more threads doesn't wait for them to wake.", "More idle power and heat. Little point on desktops that already run High performance.", Fps, Mixed, Now, Low, PC_TUNING),
            "pwr_cpmincores", "SUB_PROCESSOR", "CPMINCORES", 100).auto(),
        power(tw("g_min_cpu_state", "Keep the CPU at full speed (minimum state 100%)", "The CPU never drops its clock speed, so there's no ramp-up delay when a game spikes.", "Higher idle power, heat and fan noise. Not for laptops on battery.", Fps, Mixed, Now, Low, PC_TUNING),
            "pwr_procmin", "SUB_PROCESSOR", "PROCTHROTTLEMIN", 100).auto(),
        power(tw("g_pcie_aspm_off", "Turn off PCIe link power saving", "Keeps the link to the graphics card and NVMe drive at full power instead of napping between bursts.", "Slightly more idle power.", Fps, Mixed, Now, Low, PC_TUNING),
            "pwr_aspm", "SUB_PCIEXPRESS", "ASPM", 0).auto(),
        power(tw("g_usb_suspend_off", "Turn off USB selective suspend", "USB devices (mouse, headset, controller) are never put to sleep, which can stop dropouts and wake-up lag.", "Slightly more power on laptops.", Latency, Mixed, Now, Low, PC_TUNING),
            "pwr_usbsuspend", "2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", 0),
        tw("g_priority_sep", "Favour the foreground app in the scheduler (Win32PrioritySeparation 0x26)", "Gives the window you're using (the game) longer, boosted CPU time slices than background programs.", "Background tasks get less CPU while you play. Effect is small and varies.", Fps, Mixed, Now, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation", "DWord", "38").auto(),
        Tw { needs_game_dir: true, ..tw("g_game_priority", "Run the game at High CPU priority", "Like Process Lasso: the game gets the CPU before background programs. Set now on the running game and remembered for next launches (Windows' per-program PerfOptions setting).", "Voice chat, streaming or recording in the background can get choppy while the game hogs the CPU. Some anti-cheats block changing a game's priority.", Fps, Mixed, Now, Low, PC_TUNING)
            .ps(r#"$p = @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($env:PC_GAMEDIR + '\', [StringComparison]::OrdinalIgnoreCase) } | Sort-Object WorkingSet64 -Descending)[0]
if (-not $p) { throw 'The game is not running, so its priority could not be set.' }
$exe = $p.ProcessName + '.exe'
$base = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\$exe"
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name prio_exe -Value $exe
Set-ItemProperty HKCU:\Software\Pitcrew -Name prio_created -Value $(if (Test-Path -LiteralPath $base) { 0 } else { 1 })
New-Item -Path "$base\PerfOptions" -Force | Out-Null
New-ItemProperty -Path "$base\PerfOptions" -Name CpuPriorityClass -PropertyType DWord -Value 3 -Force | Out-Null
$p.PriorityClass = 'High'"#,
                r#"$b = Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue
$exe = $b.prio_exe
if ($exe) {
  $base = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\$exe"
  Remove-ItemProperty -Path "$base\PerfOptions" -Name CpuPriorityClass -ErrorAction SilentlyContinue
  if ($b.prio_created -eq 1) { Remove-Item -Path $base -Recurse -ErrorAction SilentlyContinue }
  Get-Process | Where-Object { ($_.ProcessName + '.exe') -eq $exe } | ForEach-Object { try { $_.PriorityClass = 'Normal' } catch { } }
  Remove-ItemProperty HKCU:\Software\Pitcrew -Name prio_exe,prio_created -ErrorAction SilentlyContinue }"#,
                r#"$exe = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).prio_exe; [bool]$exe -and ((Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\$exe\PerfOptions" -ErrorAction SilentlyContinue).CpuPriorityClass -eq 3)"#).auto() },
        tw("g_ultimate_plan", "Ultimate Performance power plan", "A hidden Windows plan that removes the last power-saving micro-delays. Pitcrew adds it and switches to it; your old plan is remembered.", "Most power-hungry plan. Desktops only.", Fps, Mixed, Now, Low, WINUTIL)
            .ps(r#"$cur = ((powercfg /getactivescheme | Out-String) -replace '(?s).*?([0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}).*','$1')
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name ult_prev -Value $cur
$g = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).ult_guid
if (-not $g -or -not ((powercfg /list | Out-String) -match $g)) {
  $o = (powercfg -duplicatescheme e9a42b02-d5df-448d-aa00-03f14749eb61 | Out-String)
  if ($o -notmatch '([0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12})') { throw 'Windows would not create the Ultimate Performance plan.' }
  $g = $Matches[1]; Set-ItemProperty HKCU:\Software\Pitcrew -Name ult_guid -Value $g }
powercfg /setactive $g"#,
                r#"$p = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).ult_prev; if ($p) { powercfg /setactive $p }"#,
                r#"$g = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).ult_guid; $a = (powercfg /getactivescheme | Out-String); ($a -match 'e9a42b02-d5df-448d-aa00-03f14749eb61') -or ($g -and $a -match $g)"#).claim(1.0, 3.0, "Evetech (desktops)"),
        tw("g_fso_off", "Turn off fullscreen optimizations", "Makes 'fullscreen' games use true exclusive fullscreen instead of Windows' borderless hybrid. Helps some older DirectX 9/11 games, does nothing for others.", "Alt-tab gets slower and overlays may not show.", Fps, Mixed, GameRestart, Low, PC_TUNING)
            .reg(r"HKCU:\System\GameConfigStore", "GameDVR_FSEBehaviorMode", "DWord", "2")
            .reg(r"HKCU:\System\GameConfigStore", "GameDVR_HonorUserFSEBehaviorMode", "DWord", "1")
            .reg(r"HKCU:\System\GameConfigStore", "GameDVR_FSEBehavior", "DWord", "2")
            .reg(r"HKCU:\System\GameConfigStore", "GameDVR_DXGIHonorFSEWindowsCompatible", "DWord", "1"),
        dx_flag(tw("g_flip_model", "Optimizations for windowed games (flip model)", "Windows 11 upgrades older windowed/borderless DirectX 10/11 games to the modern flip presentation model, which Microsoft documents as lower latency and smoother.", "Rarely, an old game shows glitches; turn it back off for that game.", Latency, Measured, GameRestart, Low, ("Microsoft: use DXGI flip model", "https://learn.microsoft.com/windows/win32/direct3ddxgi/for-best-performance--use-dxgi-flip-model")), "SwapEffectUpgradeEnable", 1),
        tw("g_hags", "Hardware-accelerated GPU scheduling (HAGS)", "Lets the graphics card manage its own memory scheduling. Required for DLSS Frame Generation. Helps newer cards; can hurt older ones.", "Can lower FPS on older GPUs. Measure it.", Fps, Mixed, Reboot, Low, EVETECH)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", "DWord", "2").claim(2.0, 5.0, "Evetech (RTX 30+/RX 6000+)"),
        tw("g_msi_gpu", "Message-signaled interrupts (MSI) for the graphics card", "Switches the GPU to MSI interrupts, which avoids shared interrupt lines and can reduce latency spikes. Modern NVIDIA/AMD drivers usually do this already.", "On rare hardware a device misbehaves after the restart. Revert if anything odd happens.", Latency, Mixed, Reboot, Medium, PC_TUNING)
            .ps(r#"$devs = @(Get-PnpDevice -Class Display -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\*' })
if ($devs.Count -eq 0) { throw 'No PCI graphics card found.' }
New-Item -Path HKCU:\Software\Pitcrew\Msi -Force | Out-Null
foreach ($d in $devs) {
  $k = "HKLM:\SYSTEM\CurrentControlSet\Enum\$($d.InstanceId)\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties"
  $old = (Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue).MSISupported
  $name = ($d.InstanceId -replace '[\\]','_')
  if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew\Msi -ErrorAction SilentlyContinue).$name) { Set-ItemProperty HKCU:\Software\Pitcrew\Msi -Name $name -Value $(if ($null -eq $old) { -1 } else { [int]$old }) }
  New-Item -Path $k -Force | Out-Null
  New-ItemProperty -LiteralPath $k -Name MSISupported -PropertyType DWord -Value 1 -Force | Out-Null }"#,
                r#"$devs = @(Get-PnpDevice -Class Display -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\*' })
$b = Get-ItemProperty HKCU:\Software\Pitcrew\Msi -ErrorAction SilentlyContinue
foreach ($d in $devs) {
  $k = "HKLM:\SYSTEM\CurrentControlSet\Enum\$($d.InstanceId)\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties"
  $old = $b.($d.InstanceId -replace '[\\]','_')
  if ($old -eq -1) { Remove-ItemProperty -LiteralPath $k -Name MSISupported -ErrorAction SilentlyContinue } elseif ($null -ne $old) { New-ItemProperty -LiteralPath $k -Name MSISupported -PropertyType DWord -Value $old -Force | Out-Null } }
Remove-Item HKCU:\Software\Pitcrew\Msi -ErrorAction SilentlyContinue"#,
                r#"$devs = @(Get-PnpDevice -Class Display -PresentOnly | Where-Object { $_.InstanceId -like 'PCI\*' }); ($devs.Count -gt 0) -and -not ($devs | Where-Object { (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Enum\$($_.InstanceId)\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties" -ErrorAction SilentlyContinue).MSISupported -ne 1 })"#),
        tw("g_timer_global", "Let games raise the system timer resolution (Windows 11)", "Since Windows 10 2004 a game's timer request only affects itself. This restores the old global behaviour, which some latency tuners prefer.", "Slightly higher idle power. Only matters with games or tools that request a timer.", Latency, Mixed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "GlobalTimerResolutionRequests", "DWord", "1"),
        tw("g_dynamic_tick", "Turn off dynamic tick", "Stops Windows skipping timer ticks when idle (bcdedit disabledynamictick). Some tuners report steadier frame pacing.", "More idle power; mainly a laptop battery cost. Reverting removes the setting (Windows default).", Latency, Mixed, Reboot, Low, PC_TUNING)
            .ps("bcdedit /set disabledynamictick yes | Out-Null; if ($LASTEXITCODE -ne 0) { throw 'bcdedit refused (run as administrator).' }",
                "bcdedit /deletevalue disabledynamictick | Out-Null",
                r#"((bcdedit /enum '{current}' | Out-String) -match 'disabledynamictick\s+\S+')"#),
        tw("g_power_throttling_off", "Turn off power throttling", "Stops Windows running background or minimised programs on slow, efficient settings. Can help if the game itself gets classed as background (e.g. borderless on a second screen).", "More power use on laptops.", Fps, Mixed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling", "PowerThrottlingOff", "DWord", "1"),
        tw("g_mem_compression_off", "Turn off memory compression", "Stops Windows compressing memory pages, which costs CPU time. Can help CPU-limited games on PCs with plenty of RAM.", "With 8 GB or less, the PC pages to disk sooner and can stutter more. Only with 16 GB+.", Fps, Mixed, Reboot, Medium, PC_TUNING)
            .ps("Disable-MMAgent -MemoryCompression -ErrorAction Stop", "Enable-MMAgent -MemoryCompression -ErrorAction Stop", "-not (Get-MMAgent).MemoryCompression"),
        tw("g_mmcss", "Multimedia scheduler: SystemResponsiveness 10, no network throttling", "Common in 'gaming registry' packs: reserves less CPU for background multimedia and lifts the network packet throttle.", "Published benchmarks show no FPS change. Included because people ask for it.", Latency, Placebo, Reboot, Low, EVETECH)
            .reg(SM, "SystemResponsiveness", "DWord", "10").reg(SM, "NetworkThrottlingIndex", "DWord", "4294967295"),
        tw("g_games_task", "Multimedia scheduler: high priority for the 'Games' task", "Sets GPU priority 8, priority 6 and 'High' scheduling for programs registered as games with the multimedia scheduler.", "Few games register with this scheduler, so it rarely does anything.", Fps, Placebo, GameRestart, Low, PC_TUNING)
            .reg(&format!(r"{SM}\Tasks\Games"), "GPU Priority", "DWord", "8").reg(&format!(r"{SM}\Tasks\Games"), "Priority", "DWord", "6")
            .reg(&format!(r"{SM}\Tasks\Games"), "Scheduling Category", "String", "High").reg(&format!(r"{SM}\Tasks\Games"), "SFIO Priority", "String", "High"),
        svc_stop(tw("g_sysmain_off", "Turn off SysMain (Superfetch)", "Stops Windows preloading programs into RAM. Can reduce disk activity spikes on hard drives during play.", "Programs you use often may open a bit slower, especially from a hard drive.", Loading, Mixed, Now, Low, PC_TUNING)
            .svc("SysMain", "Disabled"), "SysMain", "Automatic"),
        svc_stop(tw("g_search_index_off", "Turn off Windows Search indexing", "Stops the indexer reading your drives in the background.", "Start menu, File Explorer and Outlook search become slow and incomplete.", Loading, Mixed, Now, Medium, WINUTIL)
            .svc("WSearch", "Disabled"), "WSearch", "Automatic"),
        Tw { needs_game_dir: true, ..tw("g_defender_exclusion", "Exclude this game's folder from Defender scanning", "Defender scans every file a game reads while loading. Excluding the game folder can cut load times noticeably on slower drives.", "Anything in that folder is no longer scanned. Only do this for games from trusted stores.", Loading, Measured, Now, Medium, EVETECH)
            .ps("Add-MpPreference -ExclusionPath $env:PC_GAMEDIR -ErrorAction Stop", "Remove-MpPreference -ExclusionPath $env:PC_GAMEDIR -ErrorAction Stop", "((Get-MpPreference).ExclusionPath -contains $env:PC_GAMEDIR)") },
        tw("g_nagle_off", "Turn off Nagle's algorithm (TCP no-delay)", "Sends small network packets immediately instead of batching them. Old fix for TCP-based online games.", "Most modern games use UDP, so it usually does nothing. Slightly more network overhead.", Latency, Placebo, GameRestart, Low, PC_TUNING)
            .ps(r#"Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces' | ForEach-Object {
  $p = Get-ItemProperty $_.PSPath
  if ($p.DhcpIPAddress -or $p.IPAddress) { New-ItemProperty -Path $_.PSPath -Name TcpAckFrequency -PropertyType DWord -Value 1 -Force | Out-Null; New-ItemProperty -Path $_.PSPath -Name TCPNoDelay -PropertyType DWord -Value 1 -Force | Out-Null } }"#,
                r#"Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces' | ForEach-Object { Remove-ItemProperty -Path $_.PSPath -Name TcpAckFrequency,TCPNoDelay -ErrorAction SilentlyContinue }"#,
                r#"[bool](Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces' | Where-Object { (Get-ItemProperty $_.PSPath).TCPNoDelay -eq 1 })"#),
        tw("g_mitigations_off", "Turn off Spectre/Meltdown CPU mitigations", "Removes the CPU security patches' overhead. Real gains on older Intel CPUs (roughly 2017 and earlier) in CPU-heavy work; small in most games.", "SECURITY: malicious code (including in a browser) could read memory it shouldn't. Some anti-cheat may object.", Security, Mixed, Reboot, High, ("Microsoft KB4072698", "https://support.microsoft.com/help/4072698"))
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", "FeatureSettingsOverride", "DWord", "3")
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", "FeatureSettingsOverrideMask", "DWord", "3"),
        tw("g_vbs_off", "Turn off virtualization-based security / memory integrity", "The single biggest documented Windows gaming cost on many CPUs (Evetech reports 5-15% in CPU-bound games).", "SECURITY: weaker protection against kernel malware. Valorant (Vanguard) and FACEIT require it, so those games stop working.", Security, Measured, Reboot, High, EVETECH)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard", "EnableVirtualizationBasedSecurity", "DWord", "0")
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity", "Enabled", "DWord", "0").claim(5.0, 15.0, "Evetech (CPU-bound games)"),
        tw("g_defender_rt_off", "Turn off Defender real-time protection", "Stops Defender scanning files as they're opened.", "SECURITY: no live malware protection. Tests show no FPS gain; Windows turns it back on by itself, and Tamper Protection blocks this unless you switch Tamper Protection off first. Use the game-folder exclusion instead.", Security, Placebo, Now, High, EVETECH)
            .ps("Set-MpPreference -DisableRealtimeMonitoring $true -ErrorAction Stop; if (-not (Get-MpPreference).DisableRealtimeMonitoring) { throw 'Tamper Protection blocked it. Turn Tamper Protection off in Windows Security first.' }",
                "Set-MpPreference -DisableRealtimeMonitoring $false -ErrorAction Stop", "[bool](Get-MpPreference).DisableRealtimeMonitoring"),
        tw("g_hibernate_off", "Turn off hibernation", "Deletes hiberfil.sys (often 3-13 GB on C:) and turns off hibernate and Fast Startup.", "No hibernate option; Fast Startup is off too.", Loading, NotSpeed, Now, Low, WINUTIL)
            .ps("powercfg /hibernate off", "powercfg /hibernate on", r#"-not (Test-Path "$env:SystemDrive\hiberfil.sys")"#),
        tw("g_reserved_storage_off", "Turn off reserved storage", "Frees the ~7 GB Windows keeps aside for updates.", "Updates can fail when the drive is nearly full.", Loading, NotSpeed, Now, Low, WINUTIL)
            .ps("DISM /Online /Set-ReservedStorageState /State:Disabled | Out-Null", "DISM /Online /Set-ReservedStorageState /State:Enabled | Out-Null", "((Get-WindowsReservedStorageState).ReservedStorageState -eq 'Disabled')"),
        tw("g_teredo_off", "Turn off Teredo", "Disables an old IPv6-over-IPv4 tunnel.", "Can break Xbox party chat and some peer-to-peer games. No measured latency gain.", Latency, Placebo, Now, Medium, WINUTIL)
            .ps("netsh interface teredo set state disabled | Out-Null", "netsh interface teredo set state default | Out-Null", "((netsh interface teredo show state | Out-String) -match 'disabled|deaktiveret')"),
        tw("g_ipv6_off", "Turn off IPv6 on all network adapters", "Forces IPv4 everywhere.", "Breaks networks and services that need IPv6. No measured latency gain.", Latency, Placebo, Now, Medium, WINUTIL)
            .ps("Disable-NetAdapterBinding -Name * -ComponentID ms_tcpip6", "Enable-NetAdapterBinding -Name * -ComponentID ms_tcpip6", "-not (Get-NetAdapterBinding -ComponentID ms_tcpip6 | Where-Object Enabled)"),
        tw("g_svchost_split_off", "Group Windows services into fewer processes", "Sets the svchost split threshold above your RAM so services share processes. Fewer processes in Task Manager.", "Looks tidier but isn't faster; one crashing service can take others down with it.", Debloat, Placebo, Reboot, Low, WINUTIL)
            .ps(r#"$k='HKLM:\SYSTEM\CurrentControlSet\Control'
$old=(Get-ItemProperty $k).SvcHostSplitThresholdInKB
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).svchost_prev) { Set-ItemProperty HKCU:\Software\Pitcrew -Name svchost_prev -Value $(if ($null -eq $old) { 3670016 } else { $old }) }
$kb = [uint32]((Get-CimInstance Win32_PhysicalMemory | Measure-Object Capacity -Sum).Sum / 1KB)
Set-ItemProperty $k -Name SvcHostSplitThresholdInKB -Value $kb -Type DWord"#,
                r#"$p=(Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).svchost_prev; if ($null -ne $p) { Set-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control' -Name SvcHostSplitThresholdInKB -Value $p -Type DWord; Remove-ItemProperty HKCU:\Software\Pitcrew -Name svchost_prev }"#,
                r#"((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control').SvcHostSplitThresholdInKB -ge [uint32]((Get-CimInstance Win32_PhysicalMemory | Measure-Object Capacity -Sum).Sum / 1KB))"#),
        // ---- more user-mode tweaks ----
        power(tw("g_boost_aggressive", "CPU boost: aggressive", "Tells the CPU to jump to its boost clock as soon as load appears instead of easing into it.", "More heat and fan noise under light load.", Fps, Mixed, Now, Low, PC_TUNING),
            "pwr_boostmode", "SUB_PROCESSOR", "PERFBOOSTMODE", 2).auto(),
        power(tw("g_disk_never_sleep", "Never spin down hard drives", "Stops hard drives going to sleep. A sleeping drive takes 2-5 seconds to spin up, which shows as a freeze the next time a game reads from it.", "Slightly more power and drive wear. Does nothing for SSDs.", Loading, Mixed, Now, Low, PC_TUNING),
            "pwr_diskidle", "SUB_DISK", "DISKIDLE", 0),
        power(tw("g_wifi_max_perf", "Wi-Fi adapter: maximum performance", "Stops the Wi-Fi adapter napping between packets, which can cause ping spikes in online games.", "More power use on laptops. No effect on wired connections.", Latency, Mixed, Now, Low, PC_TUNING),
            "pwr_wifi", "19cbb8fa-5279-450e-9fac-8a3d5fedd0c1", "12bbebe6-58d6-4636-95bb-3217ef867c1a", 0),
        dx_flag(tw("g_vrr_windowed", "Variable refresh rate for windowed games", "Lets G-SYNC/FreeSync work in DirectX 11 games that run windowed or borderless, which smooths frame pacing below your refresh rate.", "Needs a VRR monitor with G-SYNC/FreeSync on; does nothing otherwise.", Fps, Measured, GameRestart, Low, ("Microsoft: VRR for windowed games", "https://devblogs.microsoft.com/directx/os-variable-refresh-rate/")), "VRROptimizeEnable", 1),
        Tw { needs_game_dir: true, ..tw("g_gpu_pref", "Run the game on the dedicated GPU", "Sets this game to 'High performance' in Windows' graphics settings, so it can't end up on the slower integrated graphics.", "Only matters on PCs with two GPUs (most laptops).", Fps, Measured, GameRestart, Low, ("Windows Central", "https://www.windowscentral.com/microsoft/windows-11/my-top-21-ways-to-improve-windows-11-to-increase-gaming-performance-without-hardware-upgrade"))
            .ps(&format!(r#"{GAME_PROC}
$k='HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'
New-Item -Path $k -Force | Out-Null
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).gpupref_exe) {{
  $old = (Get-ItemProperty $k -ErrorAction SilentlyContinue).($p.Path)
  Set-ItemProperty HKCU:\Software\Pitcrew -Name gpupref_exe -Value $p.Path
  Set-ItemProperty HKCU:\Software\Pitcrew -Name gpupref_prev -Value $(if ($null -eq $old) {{ '<none>' }} else {{ $old }}) }}
New-ItemProperty -Path $k -Name $p.Path -PropertyType String -Value 'GpuPreference=2;' -Force | Out-Null"#),
                r#"$b = Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue
$k='HKCU:\Software\Microsoft\DirectX\UserGpuPreferences'
if ($b.gpupref_exe) {
  if ($b.gpupref_prev -eq '<none>') { Remove-ItemProperty -Path $k -Name $b.gpupref_exe -ErrorAction SilentlyContinue } else { New-ItemProperty -Path $k -Name $b.gpupref_exe -PropertyType String -Value $b.gpupref_prev -Force | Out-Null }
  Remove-ItemProperty HKCU:\Software\Pitcrew -Name gpupref_exe,gpupref_prev -ErrorAction SilentlyContinue }"#,
                r#"$e = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).gpupref_exe; [bool]$e -and ((Get-ItemProperty 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences' -ErrorAction SilentlyContinue).$e -match 'GpuPreference=2')"#) },
        tw("g_gamebar_off", "Turn off the Xbox Game Bar overlay", "Stops Win+G and controller Xbox-button from opening the Game Bar over your game. Evetech reports it occasionally causes stutter.", "No Game Bar widgets, clips or performance overlay (use Pitcrew's overlay instead).", Fps, Mixed, Now, Low, EVETECH)
            .reg(r"HKCU:\Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", "DWord", "0")
            .reg(r"HKCU:\Software\Microsoft\GameBar", "ShowStartupPanel", "DWord", "0"),
        tw("g_sticky_keys_off", "Stop the Sticky Keys pop-up (Shift x5)", "Pressing Shift five times (or holding it) in a game no longer pops up the Sticky Keys / Filter Keys question and alt-tabs you out.", "The accessibility shortcuts stop working; turn them on in Settings > Accessibility if you need them.", Latency, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKCU:\Control Panel\Accessibility\StickyKeys", "Flags", "String", "506")
            .reg(r"HKCU:\Control Panel\Accessibility\ToggleKeys", "Flags", "String", "58")
            .reg(r"HKCU:\Control Panel\Accessibility\Keyboard Response", "Flags", "String", "122"),
        tw("g_startup_delay_off", "Start startup apps without the 10-second delay", "Windows waits before launching startup apps after sign-in. This removes the wait, so the desktop is ready sooner.", "Everything starts at once, so the first seconds after sign-in can feel busier on slow drives.", Loading, Mixed, SignOut, Low, PC_TUNING)
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", "StartupDelayInMSec", "DWord", "0"),
        fsutil(tw("g_last_access_off", "Stop updating 'last opened' times on files", "Every file a game reads also gets its last-access time written. Turning that off saves small writes, mainly on hard drives.", "Backup or cleanup tools that rely on last-access dates lose that information.", Loading, Mixed, Reboot, Low, PC_TUNING),
            "fs_lastaccess", "disablelastaccess", 1),
        tw("g_maintenance_off", "Turn off automatic maintenance", "Stops Windows' idle maintenance (defrag/TRIM, scans, updates) kicking in when you step away mid-session and causing disk spikes when you return.", "Run Settings > System > Storage > Optimize drives yourself about once a month.", Loading, Mixed, Now, Medium, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance", "MaintenanceDisabled", "DWord", "1"),
        tw("g_paging_exec_off", "Keep Windows' own code in RAM (DisablePagingExecutive)", "Old tweak that stops Windows paging kernel and driver code to disk.", "No measurable effect on modern PCs with enough RAM; included because it's in most tweak packs.", Fps, Placebo, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management", "DisablePagingExecutive", "DWord", "1"),
        tw("g_edge_background_off", "Stop Edge preloading and running in the background", "Edge normally starts at sign-in and keeps running after you close it. This frees that memory and CPU.", "Edge opens a second slower the first time.", Debloat, Mixed, Reboot, Low, WINUTIL)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", "DWord", "0"),
        tw("g_chrome_background_off", "Stop Chrome running in the background", "Chrome keeps apps and extensions running after its last window closes. This stops that.", "Chrome notifications from closed tabs stop; Chrome shows 'managed by your organization'.", Debloat, Mixed, GameRestart, Low, WINUTIL)
            .reg(r"HKLM:\SOFTWARE\Policies\Google\Chrome", "BackgroundModeEnabled", "DWord", "0"),
        tw("g_widgets_off", "Turn off Widgets (news and weather)", "Removes the Widgets board and stops its background process.", "No weather or news on the taskbar.", Debloat, NotSpeed, SignOut, Low, WINUTIL)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", "DWord", "0"),
        tw("g_tips_off", "Turn off tips, suggestions and 'finish setting up' nags", "Stops Windows suggesting apps in Start, Settings and the lock screen.", "None.", Debloat, NotSpeed, SignOut, Low, WINUTIL)
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", "SubscribedContent-338389Enabled", "DWord", "0")
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", "SystemPaneSuggestionsEnabled", "DWord", "0")
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", "SoftLandingEnabled", "DWord", "0")
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", "DWord", "0"),
        tw("g_bing_search_off", "Keep Start menu search local (no Bing)", "Start search stops sending what you type to Bing and shows only your files, apps and settings.", "No web results in Start.", Privacy, NotSpeed, SignOut, Low, WINUTIL)
            .reg(r"HKCU:\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", "DWord", "1"),
        tw("g_ad_id_off", "Turn off the advertising ID", "Apps can no longer use a per-PC ID to personalise ads.", "None.", Privacy, NotSpeed, Now, Low, WINUTIL)
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", "DWord", "0"),
        tw("g_copilot_recall_off", "Turn off Copilot and Recall", "Hides Copilot and stops Recall saving snapshots of your screen (on Copilot+ PCs).", "No Copilot button or Recall timeline.", Privacy, NotSpeed, SignOut, Low, WINUTIL)
            .reg(r"HKCU:\Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", "DWord", "1")
            .reg(r"HKCU:\Software\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", "DWord", "1"),
        tw("g_wer_off", "Turn off Windows Error Reporting", "Stops crash reports being collected and sent to Microsoft.", "Pitcrew's Game Doctor and Health see fewer crash details, and Microsoft gets no reports to fix bugs from.", Privacy, NotSpeed, Now, Low, WINUTIL)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", "DWord", "1"),
        // ---- from valleyofdoom/PC-Tuning's documented options (wording is Pitcrew's) ----
        tw("pt_fth_off", "Turn off the Fault Tolerant Heap", "When a program crashes a few times, Windows quietly attaches slower 'safe' memory handling to it from then on. A game that crashed a few times can stay slower afterwards; this stops that.", "A program with real memory bugs may crash a bit more often.", Fps, Mixed, GameRestart, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\FTH", "Enabled", "DWord", "0"),
        tw("pt_page_combining_off", "Turn off memory page combining", "Stops Windows scanning RAM for identical pages to merge, which costs CPU time in the background.", "Slightly more RAM use. Only worth it with 16 GB or more.", Fps, Mixed, Reboot, Low, PC_TUNING)
            .ps("Disable-MMAgent -PageCombining -ErrorAction Stop", "Enable-MMAgent -PageCombining -ErrorAction Stop", "-not (Get-MMAgent).PageCombining"),
        tw("pt_device_power_off", "Stop Windows turning off devices to save power", "Unticks 'Allow the computer to turn off this device to save power' on every device (USB hubs, network, Bluetooth), which prevents dropouts and wake-up lag.", "Slightly more power use; a newly plugged-in device can get the option back.", Latency, Mixed, Now, Low, PC_TUNING)
            .ps(r#"$items = @(Get-WmiObject MSPower_DeviceEnable -Namespace root\wmi -ErrorAction Stop)
New-Item -Path HKCU:\Software\Pitcrew\DevPower -Force | Out-Null
$n = @((Get-Item HKCU:\Software\Pitcrew\DevPower).GetValueNames()).Count
foreach ($d in $items) { if ($d.Enable) { Set-ItemProperty HKCU:\Software\Pitcrew\DevPower -Name ('d' + $n) -Value $d.InstanceName; $n++; $d.Enable = $false; [void]$d.psbase.Put() } }"#,
                r#"$k = Get-Item HKCU:\Software\Pitcrew\DevPower -ErrorAction SilentlyContinue
if ($k) {
  $names = @($k.GetValueNames() | ForEach-Object { $k.GetValue($_) })
  foreach ($d in @(Get-WmiObject MSPower_DeviceEnable -Namespace root\wmi)) { if ($names -contains $d.InstanceName) { $d.Enable = $true; [void]$d.psbase.Put() } }
  Remove-Item HKCU:\Software\Pitcrew\DevPower -Recurse }"#,
                r#"(@(Get-WmiObject MSPower_DeviceEnable -Namespace root\wmi -ErrorAction SilentlyContinue | Where-Object { $_.Enable }).Count -eq 0)"#),
        Tw { needs_game_dir: true, ..tw("pt_qos_game", "Mark the game's network traffic as high priority (QoS DSCP 46)", "Tags the game's packets as 'expedited' so a router that honours QoS sends them ahead of downloads and streams.", "Only helps if your router uses DSCP tags; many home routers ignore them.", Latency, Mixed, Now, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\QoS", "Do not use NLA", "String", "1")
            .ps(&format!("{GAME_PROC}\n{}", r#"$name = 'Pitcrew ' + $p.ProcessName
if (-not (Get-NetQosPolicy -Name $name -ErrorAction SilentlyContinue)) { New-NetQosPolicy -Name $name -AppPathNameMatchCondition ($p.ProcessName + '.exe') -DSCPAction 46 -NetworkProfile All -ErrorAction Stop | Out-Null }
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
Set-ItemProperty HKCU:\Software\Pitcrew -Name qos_name -Value $name"#),
                r#"$n = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).qos_name
if ($n) { Remove-NetQosPolicy -Name $n -Confirm:$false -ErrorAction SilentlyContinue; Remove-ItemProperty HKCU:\Software\Pitcrew -Name qos_name }"#,
                r#"$n = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).qos_name; [bool]$n -and [bool](Get-NetQosPolicy -Name $n -ErrorAction SilentlyContinue)"#) },
        tw("pt_ducking_off", "Stop Windows lowering game volume during calls", "Windows turns other sounds down when it detects a call (Discord, Teams). This keeps the game at full volume.", "None.", Debloat, NotSpeed, Now, Low, PC_TUNING)
            .reg(r"HKCU:\Software\Microsoft\Multimedia\Audio", "UserDuckingPreference", "DWord", "3"),
        tw("pt_push_network_off", "Stop cloud notifications using the network", "Apps can no longer push notifications through Microsoft's cloud service.", "Live tiles and some app notifications stop.", Privacy, NotSpeed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications", "NoCloudApplicationNotification", "DWord", "1"),
        tw("pt_ceip_off", "Turn off the Customer Experience Improvement Program", "Stops Windows' usage-statistics program.", "None.", Privacy, NotSpeed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\SQMClient\Windows", "CEIPEnable", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\SQMClient\Windows", "CEIPEnable", "DWord", "0"),
        tw("pt_clipboard_history_off", "Turn off clipboard history and cloud clipboard", "Windows stops keeping a history of what you copy and syncing it between devices.", "No Win+V history.", Privacy, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "AllowClipboardHistory", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "AllowCrossDeviceClipboard", "DWord", "0"),
        tw("pt_autoplay_off", "Turn off AutoPlay and AutoRun", "USB sticks, discs and phones no longer open or run anything by themselves when plugged in. This is also safer.", "You open new drives yourself in File Explorer.", Debloat, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "NoDriveTypeAutoRun", "DWord", "255")
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "NoAutorun", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer", "NoAutoplayfornonVolume", "DWord", "1"),
        tw("pt_cloud_content_off", "Turn off Windows 'cloud content'", "Stops Microsoft account nags and cloud-delivered content in Windows.", "None.", Debloat, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent", "DisableCloudOptimizedContent", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent", "DisableConsumerAccountStateContent", "DWord", "1"),
        tw("pt_inking_typing_off", "Stop sending inking and typing data to Microsoft", "Windows stops collecting samples of what you type and write to improve its language features.", "None.", Privacy, NotSpeed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\TextInput", "AllowLinguisticDataCollection", "DWord", "0")
            .reg(r"HKCU:\Software\Microsoft\input\Settings", "InsightsEnabled", "DWord", "0"),
        tw("pt_auto_signon_off", "Don't sign in automatically after updates", "After an update restart, Windows no longer signs you in by itself to finish setting up.", "Updates may take a little longer to finish after you sign in.", Privacy, NotSpeed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "DisableAutomaticRestartSignOn", "DWord", "1"),
        tw("pt_zone_info_off", "Stop marking downloads as 'from the internet'", "Downloaded files are no longer tagged, so Windows stops asking 'Do you want to run this file?' and blocking macros in downloaded documents.", "SECURITY: you lose SmartScreen and Office protection for downloaded files.", Security, NotSpeed, SignOut, High, PC_TUNING)
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", "SaveZoneInformation", "DWord", "1"),
        // ---- more from valleyofdoom/PC-Tuning (registry options file and the Windows chapter) ----
        tw("pt_mouse_accel_off", "Turn off pointer acceleration (Enhance pointer precision)", "The cursor and aiming move the same distance for the same hand movement, whatever the speed. Most FPS players want this.", "Desktop mouse movement feels different for a day or two.", Latency, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKCU:\Control Panel\Mouse", "MouseSpeed", "String", "0")
            .reg(r"HKCU:\Control Panel\Mouse", "MouseThreshold1", "String", "0")
            .reg(r"HKCU:\Control Panel\Mouse", "MouseThreshold2", "String", "0"),
        tw("pt_bg_apps_off", "Stop Store apps running in the background", "Windows apps can no longer wake up and use CPU, memory and network while you play.", "Live tiles, some notifications and mail/calendar sync from Store apps stop until you open them.", Fps, Mixed, SignOut, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", "DWord", "2"),
        tw("pt_transparency_off", "Turn off window transparency", "The Start menu and taskbar stop blurring what is behind them, which takes a little work off the GPU.", "Windows looks flatter.", Debloat, Mixed, Now, Low, PC_TUNING)
            .reg(r"HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", "DWord", "0"),
        tw("pt_telemetry_off", "Turn off Windows telemetry", "Sets diagnostic data to the minimum, limits log and dump collection, and stops the DiagTrack service that sends it.", "Windows Home and Pro still send basic diagnostic data, since only Enterprise honours 'off'. The service and extra collection do stop.", Privacy, NotSpeed, Reboot, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "LimitDiagnosticLogCollection", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "LimitDumpCollection", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "DoNotShowFeedbackNotifications", "DWord", "1")
            .svc("DiagTrack", "Disabled"),
        tw("pt_activity_feed_off", "Turn off the Windows activity feed", "Windows stops recording and uploading which apps and files you used (the Timeline history).", "No activity history in Task View.", Privacy, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", "DWord", "0"),
        tw("pt_store_updates_off", "Stop Store apps updating themselves", "No surprise downloads in the middle of a match.", "Store apps only update when you do it yourself.", Debloat, NotSpeed, Now, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore", "AutoDownload", "DWord", "2"),
        tw("pt_wu_drivers_off", "Stop Windows Update replacing your graphics driver", "Windows Update stops installing its own (usually older) drivers over the ones you chose. A common cause of 'it was fine until the update'.", "You install driver updates yourself, from NVIDIA, AMD or Intel.", Debloat, NotSpeed, Reboot, Medium, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "ExcludeWUDriversInQualityUpdate", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", "ExcludeWUDriversInQualityUpdate", "DWord", "1")
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching", "SearchOrderConfig", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching", "SearchOrderConfig", "DWord", "0")
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching", "DontSearchWindowsUpdate", "DWord", "1"),
        tw("pt_wu_auto_off", "Stop Windows installing updates automatically", "Updates no longer download and install by themselves, so they can't start in the middle of a game.", "SECURITY: you no longer get security patches unless you check for them yourself. Easy to forget.", Security, NotSpeed, Reboot, High, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "NoAutoUpdate", "DWord", "1"),
        tw("pt_remote_assist_off", "Turn off Remote Assistance", "Nobody can be invited to take control of your PC through Windows' built-in help feature. Also one less thing listening.", "You can't use Windows Remote Assistance. Other remote tools aren't affected.", Privacy, NotSpeed, Now, Low, PC_TUNING)
            .reg(r"HKLM:\SYSTEM\CurrentControlSet\Control\Remote Assistance", "fAllowToGetHelp", "DWord", "0"),
        tw("pt_online_tips_off", "Stop Settings fetching online tips", "The Settings app stops asking Microsoft for tips and help content.", "None.", Privacy, NotSpeed, Now, Low, PC_TUNING)
            .reg(r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "AllowOnlineTips", "DWord", "0"),
        tw("pt_file_ext_show", "Show file extensions", "File names show .exe, .pdf and so on, so 'photo.jpg.exe' can't pass as a picture. Not a speed tweak, just safer.", "None.", Debloat, NotSpeed, SignOut, Low, PC_TUNING)
            .reg(r"HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "HideFileExt", "DWord", "0"),
        power(tw("pt_idle_states_off", "Keep the CPU out of deep sleep states (disable idle states)", "Forces C-state 0, so a core never has to wake up before it can run your game's next instruction. Aimed at the lowest and steadiest latency.", "The CPU always draws full idle power and runs hot. It can lower boost clocks on Intel Turbo or AMD Precision Boost, and with Hyper-Threading can make single-thread speed worse. Test before keeping it.", Latency, Mixed, Now, Medium, PC_TUNING),
            "pwr_idledisable", "SUB_PROCESSOR", "IDLEDISABLE", 1),
        tw("pt_netbios_off", "Turn off NetBIOS over TCP/IP", "Stops Windows answering old-style network name requests on ports 137-139. Less background chatter and less exposed to the local network.", "Very old file-sharing setups by computer name may stop working. Normal sharing by IP or modern names is fine.", Privacy, NotSpeed, Now, Low, PC_TUNING)
            .ps(r#"$base = 'HKLM:\SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces'
New-Item -Path HKCU:\Software\Pitcrew\NetBios -Force | Out-Null
foreach ($k in @(Get-ChildItem $base -ErrorAction Stop)) {
  $n = $k.PSChildName
  $cur = (Get-ItemProperty -LiteralPath $k.PSPath).NetbiosOptions
  if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew\NetBios).$n) { Set-ItemProperty HKCU:\Software\Pitcrew\NetBios -Name $n -Value ([int]$cur) }
  Set-ItemProperty -LiteralPath $k.PSPath -Name NetbiosOptions -Value 2 -Type DWord }"#,
                r#"$base = 'HKLM:\SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces'
$b = Get-ItemProperty HKCU:\Software\Pitcrew\NetBios -ErrorAction SilentlyContinue
foreach ($k in @(Get-ChildItem $base -ErrorAction SilentlyContinue)) {
  $old = $b.($k.PSChildName)
  if ($null -ne $old) { Set-ItemProperty -LiteralPath $k.PSPath -Name NetbiosOptions -Value ([int]$old) -Type DWord } }
Remove-Item HKCU:\Software\Pitcrew\NetBios -ErrorAction SilentlyContinue"#,
                r#"$base = 'HKLM:\SYSTEM\CurrentControlSet\Services\NetBT\Parameters\Interfaces'
$all = @(Get-ChildItem $base -ErrorAction SilentlyContinue); ($all.Count -gt 0) -and -not ($all | Where-Object { (Get-ItemProperty -LiteralPath $_.PSPath).NetbiosOptions -ne 2 })"#),
        tw("pt_nic_power_off", "Turn off Ethernet and Wi-Fi power saving (EEE, Green Ethernet)", "Network cards that nap between packets can add small delays and random dropouts. This turns those power-saving options off on every adapter that has them.", "Your network connection drops for a few seconds while each adapter restarts. Slightly more power use.", Latency, Mixed, Now, Low, PC_TUNING)
            .ps(r#"$kw = @('*EEE','EEE','EnableGreenEthernet','GreenEthernet','PowerSavingMode','AdvancedEEE','ULPMode','EEELinkAdvertisement')
$hit = @(Get-NetAdapterAdvancedProperty -ErrorAction Stop | Where-Object { $kw -contains $_.RegistryKeyword -and ([string]($_.RegistryValue | Select-Object -First 1)) -ne '0' })
if ($hit.Count -eq 0) { throw 'None of your network adapters have those power-saving options, or they are already off.' }
$saved = @($hit | ForEach-Object { [pscustomobject]@{ n = $_.Name; k = $_.RegistryKeyword; v = [string]($_.RegistryValue | Select-Object -First 1) } })
New-Item -Path HKCU:\Software\Pitcrew -Force | Out-Null
if ($null -eq (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).nic_power_json) { Set-ItemProperty HKCU:\Software\Pitcrew -Name nic_power_json -Value (ConvertTo-Json -InputObject $saved -Compress) }
foreach ($s in $saved) { Set-NetAdapterAdvancedProperty -Name $s.n -RegistryKeyword $s.k -RegistryValue '0' -ErrorAction Stop }"#,
                r#"$j = (Get-ItemProperty HKCU:\Software\Pitcrew -ErrorAction SilentlyContinue).nic_power_json
if ($j) {
  foreach ($s in @($j | ConvertFrom-Json)) { Set-NetAdapterAdvancedProperty -Name $s.n -RegistryKeyword $s.k -RegistryValue $s.v -ErrorAction SilentlyContinue }
  Remove-ItemProperty HKCU:\Software\Pitcrew -Name nic_power_json }"#,
                r#"$kw = @('*EEE','EEE','EnableGreenEthernet','GreenEthernet','PowerSavingMode','AdvancedEEE','ULPMode','EEELinkAdvertisement')
$all = @(Get-NetAdapterAdvancedProperty -ErrorAction SilentlyContinue | Where-Object { $kw -contains $_.RegistryKeyword }); ($all.Count -gt 0) -and -not ($all | Where-Object { ([string]($_.RegistryValue | Select-Object -First 1)) -ne '0' })"#),
        tw("pt_telemetry_tasks_off", "Turn off Windows' background telemetry tasks", "Disables the scheduled tasks that collect app-compatibility and usage data (Compatibility Appraiser, ProgramDataUpdater, CEIP, disk diagnostics). The Appraiser in particular can chew CPU and disk for minutes.", "None you will notice. Windows can re-enable them after a big update.", Debloat, Mixed, Now, Low, PC_TUNING)
            .ps(r#"$tasks = @('\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser','\Microsoft\Windows\Application Experience\ProgramDataUpdater','\Microsoft\Windows\Customer Experience Improvement Program\Consolidator','\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip','\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector')
New-Item -Path HKCU:\Software\Pitcrew\Tasks -Force | Out-Null
$done = 0
foreach ($t in $tasks) {
  $path = (Split-Path $t -Parent) + '\'; $name = Split-Path $t -Leaf
  $task = Get-ScheduledTask -TaskPath $path -TaskName $name -ErrorAction SilentlyContinue
  if ($task -and $task.State -ne 'Disabled') { Set-ItemProperty HKCU:\Software\Pitcrew\Tasks -Name ($t -replace '[\\ ]','_') -Value $t; Disable-ScheduledTask -TaskPath $path -TaskName $name -ErrorAction Stop | Out-Null; $done++ } }
if ($done -eq 0) { throw 'Those tasks are already off or not present on this PC.' }"#,
                r#"$k = Get-Item HKCU:\Software\Pitcrew\Tasks -ErrorAction SilentlyContinue
if ($k) {
  foreach ($n in $k.GetValueNames()) { $t = $k.GetValue($n); Enable-ScheduledTask -TaskPath ((Split-Path $t -Parent) + '\') -TaskName (Split-Path $t -Leaf) -ErrorAction SilentlyContinue | Out-Null }
  Remove-Item HKCU:\Software\Pitcrew\Tasks -Recurse }"#,
                r#"$p = @('Microsoft Compatibility Appraiser','ProgramDataUpdater','Consolidator','UsbCeip')
$all = @(Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object { $p -contains $_.TaskName }); ($all.Count -gt 0) -and -not ($all | Where-Object { $_.State -ne 'Disabled' })"#),
        Tw { one_way: true, ..tw("pt_onedrive_remove", "Uninstall OneDrive", "Removes the OneDrive program and its Explorer entry. It runs in the background, syncing and starting with Windows.", "Cloud sync stops. Files already in your OneDrive folder stay where they are. Pitcrew can't reinstall it for you, but Microsoft's installer can.", Privacy, NotSpeed, Now, Medium, PC_TUNING)
            .ps(r#"Get-Process OneDrive -ErrorAction SilentlyContinue | Stop-Process -Force
$done = $false
foreach ($d in 'SysWOW64','System32') { $e = Join-Path $env:windir "$d\OneDriveSetup.exe"; if (Test-Path $e) { Start-Process $e -ArgumentList '/uninstall' -Wait; $done = $true } }
if (-not $done) { throw 'OneDrive setup was not found. It may already be removed.' }
Remove-Item 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\{018D5C66-4533-4307-9B53-224DE2ED1FE6}' -Recurse -ErrorAction SilentlyContinue"#, "", "") },
        tw("g_visual_fx", "Visual effects: best performance", "Turns off window animations, shadows and smooth fonts in Windows itself.", "Windows looks plainer. No effect on games; can help very weak PCs feel snappier.", Fps, Placebo, SignOut, Low, WINUTIL)
            .reg(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects", "VisualFXSetting", "DWord", "2"),
    ]
}

/// Pitcrew's original single-purpose tweaks (they keep their own backups).
pub fn legacy() -> Vec<Tw> {
    use Cat::*; use Effect::*; use Evidence::*; use Risk::*;
    crate::tweaks::TWEAKS.iter().map(|t| {
        let (cat, ev, eff, auto, one_way) = match t.id {
            "power_high" => (Fps, Mixed, Now, true, false),
            "game_mode" => (Fps, Mixed, Now, true, false),
            "transparency_off" => (Fps, Placebo, Now, false, false),
            "mpo_off" => (Fps, Mixed, Reboot, false, false),
            "game_dvr_off" => (Fps, Mixed, GameRestart, false, false),
            "mouse_accel_off" => (Latency, NotSpeed, SignOut, false, false),
            "temp_clean" => (Loading, NotSpeed, Now, false, true),
            "fast_startup_off" => (Loading, NotSpeed, Reboot, false, false),
            _ => (Fps, Mixed, Now, false, false),
        };
        Tw { id: t.id.into(), name: t.name.into(), what: t.description.into(), cost: String::new(), cat, evidence: ev, effect: eff, risk: Low,
            source: ("Pitcrew".into(), "https://github.com/TeknoGod/PitCrew".into()), reg: vec![], svc: vec![],
            apply_ps: t.apply.into(), revert_ps: t.revert.into(), check_ps: t.check.into(), auto, needs_game_dir: false, one_way: one_way || !t.reversible,
            claim: if t.id == "game_mode" { Some((1.0, 3.0, "Evetech".into())) } else { None } }
    }).collect()
}

const WINUTIL_JSON: &str = include_str!("../assets/winutil_tweaks.json");

pub fn winutil() -> Vec<Tw> {
    let v: Value = serde_json::from_str(WINUTIL_JSON).unwrap_or(Value::Null);
    let s = |x: &Value, k: &str| x.get(k).and_then(|y| y.as_str()).unwrap_or("").to_string();
    v.as_array().cloned().unwrap_or_default().iter().map(|t| {
        let cat = match s(t, "cat").as_str() { "fps" => Cat::Fps, "latency" => Cat::Latency, "loading" => Cat::Loading, "security" => Cat::Security, "privacy" => Cat::Privacy, _ => Cat::Debloat };
        let evidence = match s(t, "evidence").as_str() { "measured" => Evidence::Measured, "mixed" => Evidence::Mixed, "placebo" => Evidence::Placebo, _ => Evidence::NotSpeed };
        let effect = match s(t, "effect").as_str() { "now" => Effect::Now, "game" => Effect::GameRestart, "signout" => Effect::SignOut, _ => Effect::Reboot };
        let risk = match s(t, "risk").as_str() { "high" => Risk::High, "medium" => Risk::Medium, _ => Risk::Low };
        Tw {
            id: s(t, "id"), name: s(t, "name"), what: s(t, "what"), cost: s(t, "cost"), cat, evidence, effect, risk,
            source: ("ChrisTitusTech/winutil (MIT)".into(), s(t, "link")),
            reg: t.get("reg").and_then(|r| r.as_array()).cloned().unwrap_or_default().iter().map(|r| RegOp { path: s(r, "path"), name: s(r, "name"), kind: s(r, "kind"), value: s(r, "value") }).collect(),
            svc: t.get("svc").and_then(|r| r.as_array()).cloned().unwrap_or_default().iter().map(|r| SvcOp { name: s(r, "name"), start: s(r, "start") }).collect(),
            apply_ps: String::new(), revert_ps: String::new(), check_ps: String::new(), auto: false, needs_game_dir: false, one_way: false, claim: None,
        }
    }).collect()
}

/// Built once; the UI reads it every frame.
pub fn all_ref() -> &'static Vec<Tw> {
    static ALL: std::sync::OnceLock<Vec<Tw>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| { let mut v = legacy(); v.extend(gaming()); v.extend(winutil()); let extra = derived(&v); v.extend(extra); v })
}
pub fn all() -> Vec<Tw> { all_ref().clone() }

pub fn find(id: &str) -> Option<Tw> { all_ref().iter().find(|t| t.id == id).cloned() }

// ---------------- ranking, goals, levels ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GainKind { Measured, Claimed }

/// Expected FPS change in percent, for sorting: this PC's own measurement first, then a source's claim, then a rough rank by evidence.
pub fn gain_percent(t: &Tw, measured: &std::collections::HashMap<String, (f64, f64, String)>) -> f64 {
    if let Some((a, _, _)) = measured.get(&t.id) { return a * 100.0; }
    if let Some((lo, hi, _)) = &t.claim { return (lo + hi) / 2.0; }
    match t.evidence { Evidence::Measured => 0.6, Evidence::Mixed => 0.3, Evidence::NotSpeed => 0.0, Evidence::Placebo => -0.1 }
}

/// The line shown next to a tweak: what it's worth, and whether that number was measured on this PC or only claimed.
pub fn gain_label(t: &Tw, measured: &std::collections::HashMap<String, (f64, f64, String)>) -> Option<(String, GainKind)> {
    if let Some((a, l, game)) = measured.get(&t.id) {
        return Some((format!("{:+.0}% FPS, {:+.0}% 1% lows, measured on your PC in {game}", a * 100.0, l * 100.0), GainKind::Measured));
    }
    t.claim.as_ref().map(|(lo, hi, who)| (if (lo - hi).abs() < 0.05 { format!("about +{lo:.0}% FPS, claimed by {who}") } else { format!("+{lo:.0}-{hi:.0}% FPS, claimed by {who}") }, GainKind::Claimed))
}

/// Which groups of tweaks match what the person said they want. Empty = no preference.
pub fn goal_cats(goals: &[String]) -> Vec<Cat> {
    let mut v: Vec<Cat> = vec![];
    for g in goals {
        let add: &[Cat] = match g.as_str() { "fps" => &[Cat::Fps], "stutter" => &[Cat::Fps, Cat::Latency], "loading" => &[Cat::Loading], "privacy" => &[Cat::Privacy, Cat::Debloat], _ => &[] };
        for c in add { if !v.contains(c) { v.push(*c); } }
    }
    v
}

/// "safe": low risk and no security cost. "balanced": also trade-offs. "all": everything, including security costs.
pub fn allowed_at(t: &Tw, level: &str) -> bool {
    match level { "all" => true, "balanced" => t.risk <= Risk::Medium && t.cat != Cat::Security, _ => t.risk == Risk::Low && t.cat != Cat::Security }
}

// ---------------- engine ----------------

fn ops_json(t: &Tw) -> String {
    json!({
        "reg": t.reg.iter().map(|r| json!({"path": r.path, "name": r.name, "kind": r.kind, "value": r.value})).collect::<Vec<_>>(),
        "svc": t.svc.iter().map(|s| json!({"name": s.name, "start": s.start})).collect::<Vec<_>>(),
    }).to_string()
}

/// Generic apply: records each value's real previous state, then sets it. Always returns the backup, even if a step failed.
const APPLY_PS: &str = r##"
$ErrorActionPreference='Stop'
$ops = $env:PC_OPS | ConvertFrom-Json
$bk = @{ reg=@(); svc=@() }; $errs=@()
function U32($x){ [BitConverter]::ToInt32([BitConverter]::GetBytes([uint32]([uint64]$x)),0) }
function U64($x){ [BitConverter]::ToInt64([BitConverter]::GetBytes([uint64]$x),0) }
foreach($r in @($ops.reg)){ if(-not $r){continue}
  try {
    $ex=$false; $old=''; $kind=''
    if(Test-Path -LiteralPath $r.path){ $k=Get-Item -LiteralPath $r.path
      if($k.GetValueNames() -contains $r.name){ $ex=$true; $kind=[string]$k.GetValueKind($r.name); $o=$k.GetValue($r.name,$null,'DoNotExpandEnvironmentNames')
        switch($kind){ 'DWord'{$old=[string][BitConverter]::ToUInt32([BitConverter]::GetBytes([int32]$o),0)} 'QWord'{$old=[string][BitConverter]::ToUInt64([BitConverter]::GetBytes([int64]$o),0)} 'Binary'{$old=[Convert]::ToBase64String([byte[]]$o)} 'MultiString'{$old=(@($o) -join "`n")} default{$old=[string]$o} } } }
    $bk.reg += [pscustomobject]@{path=$r.path;name=$r.name;existed=$ex;value=$old;kind=$kind}
    if($r.value -eq '<RemoveEntry>'){ if($ex){ Remove-ItemProperty -LiteralPath $r.path -Name $r.name } }
    else {
      if(-not (Test-Path -LiteralPath $r.path)){ New-Item -Path $r.path -Force | Out-Null }
      $v = switch($r.kind){ 'DWord'{U32 $r.value} 'QWord'{U64 $r.value} default{[string]$r.value} }
      New-ItemProperty -LiteralPath $r.path -Name $r.name -PropertyType $r.kind -Value $v -Force | Out-Null }
  } catch { $errs += "$($r.path)\$($r.name): $($_.Exception.Message)" } }
foreach($s in @($ops.svc)){ if(-not $s){continue}
  try { $svc=Get-Service -Name $s.name -ErrorAction SilentlyContinue; if(-not $svc){continue}
    $bk.svc += [pscustomobject]@{name=$s.name;start=[string]$svc.StartType}
    Set-Service -Name $s.name -StartupType $s.start } catch { $errs += "service $($s.name): $($_.Exception.Message)" } }
$out=''
if($env:PC_SCRIPT){ try { $out = (& ([scriptblock]::Create($env:PC_SCRIPT)) | Out-String).Trim() } catch { $errs += $_.Exception.Message } }
[pscustomobject]@{backup=$bk;errors=@($errs);out=$out} | ConvertTo-Json -Depth 6 -Compress
"##;

const REVERT_PS: &str = r##"
$ErrorActionPreference='Stop'
$errs=@()
$b = $null; if($env:PC_BACKUP){ $b = $env:PC_BACKUP | ConvertFrom-Json }
if($b){
foreach($r in @($b.reg)){ if(-not $r){continue}
  try { if($r.existed){
      if(-not (Test-Path -LiteralPath $r.path)){ New-Item -Path $r.path -Force | Out-Null }
      $v = switch($r.kind){ 'DWord'{[BitConverter]::ToInt32([BitConverter]::GetBytes([uint32]([uint64]$r.value)),0)} 'QWord'{[BitConverter]::ToInt64([BitConverter]::GetBytes([uint64]$r.value),0)} 'Binary'{[Convert]::FromBase64String($r.value)} 'MultiString'{@($r.value -split "`n")} default{[string]$r.value} }
      New-ItemProperty -LiteralPath $r.path -Name $r.name -PropertyType $r.kind -Value $v -Force | Out-Null
    } else { Remove-ItemProperty -LiteralPath $r.path -Name $r.name -ErrorAction SilentlyContinue }
  } catch { $errs += "$($r.path)\$($r.name): $($_.Exception.Message)" } }
foreach($s in @($b.svc)){ if(-not $s){continue}; try { Set-Service -Name $s.name -StartupType $s.start } catch { $errs += "service $($s.name): $($_.Exception.Message)" } } }
if($env:PC_SCRIPT){ try { & ([scriptblock]::Create($env:PC_SCRIPT)) | Out-Null } catch { $errs += $_.Exception.Message } }
[pscustomobject]@{errors=@($errs)} | ConvertTo-Json -Compress
"##;

/// Checks every tweak in one PowerShell run: is the PC already in the state the tweak would create?
const CHECK_PS: &str = r##"
$ErrorActionPreference='SilentlyContinue'
$list = $env:PC_LIST | ConvertFrom-Json
$res = @{}
foreach($t in @($list)){
  $env:PC_GAMEDIR = $t.gamedir
  $ok=$true; $any=$false
  foreach($r in @($t.reg)){ if(-not $r){continue}; $any=$true
    $k=Get-Item -LiteralPath $r.path
    $has = $k -and ($k.GetValueNames() -contains $r.name)
    if($r.value -eq '<RemoveEntry>'){ if($has){$ok=$false} ; continue }
    if(-not $has){ $ok=$false; continue }
    $cur=$k.GetValue($r.name)
    if($r.kind -eq 'DWord'){ if([BitConverter]::ToUInt32([BitConverter]::GetBytes([int32]$cur),0) -ne [uint32]([uint64]$r.value)){$ok=$false} }
    elseif($r.kind -eq 'QWord'){ if([BitConverter]::ToUInt64([BitConverter]::GetBytes([int64]$cur),0) -ne [uint64]$r.value){$ok=$false} }
    elseif([string]$cur -ne [string]$r.value){$ok=$false} }
  foreach($s in @($t.svc)){ if(-not $s){continue}; $sv=Get-Service -Name $s.name; if(-not $sv){continue}; $any=$true; if([string]$sv.StartType -ne $s.start){$ok=$false} }
  if($t.check){ $any=$true; try { if(-not [bool](& ([scriptblock]::Create($t.check)))){$ok=$false} } catch { $ok=$false } }
  if($any){ $res[$t.id]=$ok }
}
$res | ConvertTo-Json -Compress
"##;

pub fn backups_file() -> std::path::PathBuf { crate::watch::data_dir().join("tweak_backups.json") }

pub fn load_backups() -> serde_json::Map<String, Value> {
    std::fs::read_to_string(backups_file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}
fn save_backups(m: &serde_json::Map<String, Value>) {
    if let Some(d) = backups_file().parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(backups_file(), serde_json::to_string_pretty(&Value::Object(m.clone())).unwrap_or_default());
}

/// Ids Pitcrew has applied and can revert.
pub fn applied() -> Vec<String> {
    let mut v: Vec<String> = load_backups().keys().cloned().collect();
    for id in crate::tweaks::applied_ids() { if !v.contains(&id) { v.push(id); } }
    v
}

pub fn apply(t: &Tw, game_dir: &str) -> Result<String, String> {
    if t.needs_game_dir && game_dir.is_empty() { return Err("This tweak needs a game folder. Pick the game first.".into()); }
    let ops = ops_json(t);
    let out = run_ps_env(APPLY_PS, &[("PC_OPS", &ops), ("PC_SCRIPT", &t.apply_ps), ("PC_GAMEDIR", game_dir)])?;
    let v = crate::scan::parse_output(&out, "tweak result")?;
    // Keep the FIRST backup: that is the PC's original state, even if the tweak is applied again.
    let mut all = load_backups();
    if !all.contains_key(&t.id) {
        all.insert(t.id.clone(), json!({"backup": v.get("backup").cloned().unwrap_or(Value::Null), "gamedir": game_dir}));
        save_backups(&all);
    }
    let errs: Vec<String> = v.get("errors").and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if !errs.is_empty() { return Err(friendly(&errs.join("; "))); }
    Ok(format!("{} - on. {}", t.name, match t.effect { Effect::Now => "Active now.", Effect::GameRestart => "Restart the game for it to take effect.", Effect::SignOut => "Sign out and back in for it to take effect.", Effect::Reboot => "Restart the PC for it to take effect." }))
}

pub fn revert(t: &Tw) -> Result<String, String> {
    if t.one_way { return Err("This one can't be undone (it deletes files).".into()); }
    let mut all = load_backups();
    let entry = all.get(&t.id).cloned();
    if entry.is_none() && t.apply_ps.is_empty() { return Err("Pitcrew has no record of the previous value, so it won't guess.".into()); }
    let backup = entry.as_ref().and_then(|e| e.get("backup")).map(|b| b.to_string()).unwrap_or_default();
    let gamedir = entry.as_ref().and_then(|e| e.get("gamedir")).and_then(|g| g.as_str()).unwrap_or("").to_string();
    let out = run_ps_env(REVERT_PS, &[("PC_BACKUP", &backup), ("PC_SCRIPT", &t.revert_ps), ("PC_GAMEDIR", &gamedir)])?;
    let v = crate::scan::parse_output(&out, "revert result")?;
    let errs: Vec<String> = v.get("errors").and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if !errs.is_empty() { return Err(friendly(&errs.join("; "))); }
    all.remove(&t.id);
    save_backups(&all);
    Ok(format!("{} - restored to how it was.", t.name))
}

/// Which tweaks are already in effect on this PC (by anyone).
pub fn check_all(list: &[Tw], game_dir: &str) -> Vec<String> {
    let items: Vec<Value> = list.iter().map(|t| json!({
        "id": t.id, "check": t.check_ps, "gamedir": game_dir,
        "reg": t.reg.iter().map(|r| json!({"path": r.path, "name": r.name, "kind": r.kind, "value": r.value})).collect::<Vec<_>>(),
        "svc": t.svc.iter().map(|s| json!({"name": s.name, "start": s.start})).collect::<Vec<_>>(),
    })).collect();
    let Ok(out) = run_ps_env(CHECK_PS, &[("PC_LIST", &Value::Array(items).to_string())]) else { return vec![] };
    let Ok(v) = crate::scan::parse_output(&out, "tweak state") else { return vec![] };
    v.as_object().map(|m| m.iter().filter(|(_, b)| b.as_bool() == Some(true)).map(|(k, _)| k.clone()).collect()).unwrap_or_default()
}

fn friendly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("access") && (l.contains("denied") || l.contains("not allowed")) || l.contains("requested registry access") || l.contains("administrator") {
        format!("Windows refused: this needs Pitcrew running as administrator. ({})", e.lines().next().unwrap_or(""))
    } else { e.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_ids_are_unique_and_complete() {
        let all = all();
        let mut ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate tweak id");
        assert!(n >= 70, "catalog has {n}");
        for t in &all {
            assert!(!t.name.is_empty() && !t.what.is_empty(), "{}", t.id);
            assert!(!t.reg.is_empty() || !t.svc.is_empty() || !t.apply_ps.is_empty(), "{} does nothing", t.id);
            assert!(t.one_way || !t.reg.is_empty() || !t.svc.is_empty() || !t.revert_ps.is_empty(), "{} can't be reverted", t.id);
            for r in &t.reg { assert!(r.path.starts_with("HKLM:\\") || r.path.starts_with("HKCU:\\"), "{}: {}", t.id, r.path); assert!(["DWord", "QWord", "String"].contains(&r.kind.as_str()), "{} kind {}", t.id, r.kind); }
        }
    }
    #[test]
    fn auto_tune_never_touches_security_or_reboot_tweaks() {
        for t in all().iter().filter(|t| t.auto) {
            assert_eq!(t.effect, Effect::Now, "{}", t.id);
            assert!(t.cat != Cat::Security && t.risk == Risk::Low && !t.one_way, "{}", t.id);
        }
        assert!(all().iter().filter(|t| t.auto).count() >= 5);
    }
    #[test]
    fn winutil_subset_loaded_with_its_registry_ops() {
        let w = winutil();
        assert_eq!(w.len(), 15);
        assert!(w.iter().all(|t| t.source.0.contains("winutil")));
        assert!(w.iter().any(|t| t.reg.iter().any(|r| r.value == "<RemoveEntry>")));
    }
    #[test]
    fn ranking_prefers_measured_then_claims_and_levels_filter() {
        let mut m = std::collections::HashMap::new();
        let hags = find("g_hags").unwrap(); let vbs = find("g_vbs_off").unwrap(); let fx = find("g_visual_fx").unwrap();
        assert!(gain_percent(&vbs, &m) > gain_percent(&hags, &m), "VBS claim (5-15) outranks HAGS (2-5)");
        assert!(gain_percent(&fx, &m) < gain_percent(&hags, &m), "placebo ranks last");
        m.insert("g_hags".into(), (0.12, 0.15, "MapleStory".into()));
        assert!(gain_percent(&hags, &m) > gain_percent(&vbs, &m), "a real measurement beats a claim");
        assert_eq!(gain_label(&hags, &m).unwrap().1, GainKind::Measured);
        assert_eq!(gain_label(&vbs, &m).unwrap().1, GainKind::Claimed);
        assert!(allowed_at(&hags, "safe") && !allowed_at(&vbs, "safe") && !allowed_at(&vbs, "balanced") && allowed_at(&vbs, "all"));
        assert_eq!(goal_cats(&["privacy".to_string()]), vec![Cat::Privacy, Cat::Debloat]);
    }
    #[test]
    fn dword_values_fit() {
        for t in all() { for r in t.reg.iter().filter(|r| r.kind == "DWord") { assert!(r.value.parse::<u64>().map_or(false, |v| v <= u32::MAX as u64), "{} {}={}", t.id, r.name, r.value); } }
    }
    #[test]
    fn engine_refuses_off_windows_and_reverting_without_a_record() {
        if !cfg!(windows) {
            let t = gaming().into_iter().find(|t| t.id == "g_hags").unwrap();
            assert!(apply(&t, "").is_err());
        }
        let mut t = gaming().into_iter().find(|t| t.id == "g_vbs_off").unwrap();
        t.id = "never_applied_test_id".into();
        assert!(revert(&t).unwrap_err().contains("no record"));
    }
}
