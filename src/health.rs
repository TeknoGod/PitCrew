//! Deep checks that go beyond "what hardware do you have": the Windows event log (what has actually been going wrong),
//! drive health, what is eating CPU/RAM, and a timeline of what changed recently.
use crate::model::SystemInfo;
use crate::rules::{rec, Confidence, Rec, Severity};
use crate::scan::{f, items, s};
use crate::util::run_ps;
use serde_json::Value;

pub const WINDOW_DAYS: u32 = 30;

#[derive(Debug, Clone, Default)]
pub struct DiskHealth { pub name: String, pub media: String, pub health: String, pub wear_pct: Option<f64>, pub temp_c: Option<f64>, pub read_errors: Option<f64>, pub hours: Option<f64> }
#[derive(Debug, Clone, Default)]
pub struct Proc { pub name: String, pub ram_mb: f64, pub cpu_cores: f64 }
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change { pub date: String, pub kind: String, pub what: String }
#[derive(Debug, Clone, Default)]
pub struct Crash { pub app: String, pub count: u32 }

#[derive(Debug, Clone, Default)]
pub struct Health {
    pub gpu_resets: u32,
    pub whea: u32,
    pub disk_errors: u32,
    pub unexpected_shutdowns: u32,
    pub bugchecks: u32,
    pub crashes: Vec<Crash>,
    pub disks: Vec<DiskHealth>,
    pub top_ram: Vec<Proc>,
    pub top_cpu: Vec<Proc>,
    pub changes: Vec<Change>,
    pub trim_disabled: bool,
    pub uptime_days: f64,
    pub pending_reboot: bool,
    pub ram_free_mb: f64,
}

const HEALTH_PS: &str = r##"
$ErrorActionPreference='SilentlyContinue'
try { [Console]::OutputEncoding=[Text.Encoding]::UTF8 } catch {}
$since=(Get-Date).AddDays(-30)
function Cnt($flt){ try { @(Get-WinEvent -FilterHashtable $flt -ErrorAction Stop).Count } catch { 0 } }
$gpu =Cnt @{LogName='System';ProviderName='Display';Id=4101;StartTime=$since}
$whea=Cnt @{LogName='System';ProviderName='Microsoft-Windows-WHEA-Logger';StartTime=$since}
$dsk =Cnt @{LogName='System';ProviderName='disk','Ntfs';Id=7,11,51,55;StartTime=$since}
$ks  =Cnt @{LogName='System';ProviderName='Microsoft-Windows-Kernel-Power';Id=41;StartTime=$since}
$bc  =Cnt @{LogName='System';ProviderName='Microsoft-Windows-WER-SystemErrorReporting';Id=1001;StartTime=$since}
$crash=@()
try { $ev=Get-WinEvent -FilterHashtable @{LogName='Application';ProviderName='Application Error','Application Hang';StartTime=$since} -MaxEvents 500 -ErrorAction Stop
  $crash=@($ev | ForEach-Object { $_.Properties[0].Value } | Group-Object | Sort-Object Count -Descending | Select-Object -First 8 | ForEach-Object { [pscustomobject]@{app=$_.Name;count=$_.Count} }) } catch {}
$disks=@(Get-PhysicalDisk | ForEach-Object { $d=$_; $r=$d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
  [pscustomobject]@{name=$d.FriendlyName;media=(MediaOf $d);health=[string]$d.HealthStatus;wear=$r.Wear;temp=$r.Temperature;read_errors=$r.ReadErrorsTotal;hours=$r.PowerOnHours} })
$ram=@(Get-Process | Group-Object ProcessName | ForEach-Object { [pscustomobject]@{name=$_.Name;ram_mb=[math]::Round((($_.Group | Measure-Object WorkingSet64 -Sum).Sum)/1MB)} } | Sort-Object ram_mb -Descending | Select-Object -First 8)
$cpu=@(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $_.Name -ne '_Total' -and $_.Name -ne 'Idle' } | Group-Object { $_.Name -replace '#\d+$','' } |
  ForEach-Object { [pscustomobject]@{name=$_.Name;cpu_cores=[math]::Round((($_.Group | Measure-Object PercentProcessorTime -Sum).Sum)/100,2)} } | Sort-Object cpu_cores -Descending | Select-Object -First 8)
$changes=@()
$cut45=(Get-Date).AddDays(-45)
$changes+=@(Get-HotFix | Where-Object { $_.InstalledOn -and $_.InstalledOn -gt $cut45 } | ForEach-Object { [pscustomobject]@{date=$_.InstalledOn.ToString('yyyy-MM-dd');kind='Windows update';what=$_.HotFixID} })
try { $drv=Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='Microsoft-Windows-UserPnp';Id=20001;StartTime=$cut45} -MaxEvents 60 -ErrorAction Stop
  $changes+=@($drv | ForEach-Object { [pscustomobject]@{date=$_.TimeCreated.ToString('yyyy-MM-dd');kind='Driver installed';what=(($_.Message -split "`n")[0]).Trim()} }) } catch {}
$keys='HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
$cut=$cut45.ToString('yyyyMMdd')
$changes+=@(Get-ItemProperty $keys | Where-Object { $_.DisplayName -and ([string]$_.InstallDate) -match '^\d{8}$' -and ([string]$_.InstallDate) -ge $cut } |
  ForEach-Object { $d=[string]$_.InstallDate; [pscustomobject]@{date=($d.Substring(0,4)+'-'+$d.Substring(4,2)+'-'+$d.Substring(6,2));kind='Program installed/updated';what=$_.DisplayName} })
$trim=((fsutil behavior query DisableDeleteNotify 2>$null | Out-String) -match 'NTFS DisableDeleteNotify\s*=\s*1')
$os=Get-CimInstance Win32_OperatingSystem
$up=[math]::Round(((Get-Date)-$os.LastBootUpTime).TotalDays,1)
$pend=((Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') -or (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired'))
$ErrorActionPreference='Continue'
[pscustomobject]@{
 gpu_resets=$gpu; whea=$whea; disk_errors=$dsk; unexpected_shutdowns=$ks; bugchecks=$bc; crashes=$crash; disks=$disks;
 top_ram=$ram; top_cpu=$cpu; changes=@($changes | Where-Object { $_ } | Sort-Object date -Descending);
 trim_disabled=$trim; uptime_days=$up; pending_reboot=$pend; ram_free_mb=[math]::Round($os.FreePhysicalMemory/1024)
} | ConvertTo-Json -Depth 5 -Compress
"##;

/// Sample data for `--demo` and non-Windows systems: a PC with a few things actually wrong.
pub const DEMO_HEALTH: &str = r#"{
 "gpu_resets":4,"whea":0,"disk_errors":3,"unexpected_shutdowns":2,"bugchecks":1,
 "crashes":[{"app":"MapleStory.exe","count":3},{"app":"chrome.exe","count":1}],
 "disks":[{"name":"ST1000DM010-2EP102","media":"HDD","health":"Healthy","wear":null,"temp":41,"read_errors":12,"hours":31000}],
 "top_ram":[{"name":"chrome","ram_mb":2900},{"name":"MapleStory","ram_mb":1400},{"name":"Discord","ram_mb":480}],
 "top_cpu":[{"name":"MsMpEng","cpu_cores":0.9},{"name":"MapleStory","cpu_cores":1.0},{"name":"chrome","cpu_cores":0.3}],
 "changes":[{"date":"2026-11-24","kind":"Driver installed","what":"NVIDIA GeForce Game Ready Driver 576.88"},
            {"date":"2026-11-20","kind":"Windows update","what":"KB5068861"},
            {"date":"2026-11-12","kind":"Program installed/updated","what":"Overwolf"}],
 "trim_disabled":false,"uptime_days":19.4,"pending_reboot":true,"ram_free_mb":900
}"#;

fn fo(v: &Value, k: &str) -> Option<f64> {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(x)) => x.trim().parse().ok(),
        _ => None,
    }
}

pub fn from_json(text: &str) -> Result<Health, String> {
    let v: Value = crate::scan::parse_output(text, "health check")?;
    let b = |k: &str| matches!(v.get(k), Some(Value::Bool(true)));
    Ok(Health {
        gpu_resets: f(&v, "gpu_resets") as u32,
        whea: f(&v, "whea") as u32,
        disk_errors: f(&v, "disk_errors") as u32,
        unexpected_shutdowns: f(&v, "unexpected_shutdowns") as u32,
        bugchecks: f(&v, "bugchecks") as u32,
        crashes: items(&v, "crashes").into_iter().map(|c| Crash { app: s(c, "app"), count: f(c, "count") as u32 }).collect(),
        disks: items(&v, "disks").into_iter().map(|d| DiskHealth {
            name: s(d, "name"), media: s(d, "media"), health: s(d, "health"),
            wear_pct: fo(d, "wear"), temp_c: fo(d, "temp"), read_errors: fo(d, "read_errors"), hours: fo(d, "hours") }).collect(),
        top_ram: items(&v, "top_ram").into_iter().map(|p| Proc { name: s(p, "name"), ram_mb: f(p, "ram_mb"), cpu_cores: 0.0 }).collect(),
        top_cpu: items(&v, "top_cpu").into_iter().map(|p| Proc { name: s(p, "name"), ram_mb: 0.0, cpu_cores: f(p, "cpu_cores") }).collect(),
        changes: items(&v, "changes").into_iter().map(|c| Change { date: s(c, "date"), kind: s(c, "kind"), what: s(c, "what") }).collect(),
        trim_disabled: b("trim_disabled"),
        uptime_days: f(&v, "uptime_days"),
        pending_reboot: b("pending_reboot"),
        ram_free_mb: f(&v, "ram_free_mb"),
    })
}

pub fn scan(demo: bool) -> Result<Health, String> {
    if demo || !cfg!(windows) { return from_json(DEMO_HEALTH); }
    from_json(&run_ps(&format!("{}{}", crate::util::MEDIA_FN, HEALTH_PS))?)
}

/// Turn raw counts into plain-language findings. Event counts are facts; the causes listed are possibilities, and the text says so.
pub fn findings(h: &Health, si: &SystemInfo) -> Vec<Rec> {
    use Confidence::*;
    use Severity::*;
    let mut out = vec![];
    let days = WINDOW_DAYS;

    if h.gpu_resets > 0 {
        let sev = if h.gpu_resets >= 5 { Important } else { Warn };
        let mut r = rec("gpu_resets", sev, High, &format!("Your graphics driver crashed and recovered {} time(s) in {days} days", h.gpu_resets),
            "Windows logged 'Display driver stopped responding and has successfully recovered'. That is the stutter-then-black-flash you sometimes see in games. Common causes: a driver that doesn't suit your card/game, an unstable GPU overclock, overheating, or a weak power supply. Try in this order: clean driver install, then the MPO fix, then check temperatures.".into());
        r.guide = Some("clean_gpu");
        r.tweak = Some("mpo_off");
        out.push(r);
    }
    if h.whea > 0 {
        let mut r = rec("whea", Important, High, &format!("Windows logged {} hardware error report(s) in {days} days", h.whea),
            "These come from the CPU, memory or PCIe bus reporting a fault (WHEA). A few corrected errors can be harmless, but recurring ones usually mean an unstable overclock/XMP profile, failing RAM or a failing component. Turn XMP/EXPO and any overclock off to see if they stop, and test your RAM.".into());
        r.guide = Some("memtest");
        out.push(r);
    }
    if h.disk_errors > 0 {
        let mut r = rec("disk_errors", Important, High, &format!("{} disk error(s) logged in {days} days", h.disk_errors),
            "Windows reported bad blocks, controller errors, paging errors or file-system corruption. A failing drive or a loose/faulty cable can cause this, and it makes games load slowly and freeze. Back up first.".into());
        r.guide = Some("disk_health");
        out.push(r);
    }
    if h.unexpected_shutdowns >= 2 {
        out.push(rec("kernel_power", Warn, Medium, &format!("The PC shut down unexpectedly {} times in {days} days", h.unexpected_shutdowns),
            "Windows logged Kernel-Power 41: the PC lost power or crashed without a clean shutdown. Typical causes are overheating, a failing power supply, an unstable overclock, or a driver crash. Check temperatures and power cables.".into()));
    }
    if h.bugchecks > 0 {
        out.push(rec("bsod", Warn, High, &format!("Windows blue-screened {} time(s) in {days} days", h.bugchecks),
            "Open Event Viewer > Windows Logs > System and look at the 'BugCheck' entry for the stop code. A search for that code usually names the faulty driver.".into()));
    }
    for c in h.crashes.iter().filter(|c| c.count >= 3).take(3) {
        out.push(rec("app_crashes", Warn, High, &format!("{} crashed or hung {} times in {days} days", c.app, c.count),
            "Repeated crashes of the same program point at that program (a bad update, a mod or overlay, corrupt files) or at a driver it relies on. Try the Game Doctor tab for it.".into()));
    }
    for d in &h.disks {
        let h_ok = d.health.is_empty() || d.health.eq_ignore_ascii_case("Healthy");
        if !h_ok {
            let mut r = rec("disk_unhealthy", Important, High, &format!("Windows says drive '{}' is {}", d.name, d.health),
                "Windows' own health status for this drive is not 'Healthy'. Back up what matters and plan to replace it.".into());
            r.guide = Some("disk_health");
            out.push(r);
        }
        if let Some(w) = d.wear_pct {
            if w >= 80.0 {
                out.push(rec("ssd_wear", Warn, Medium, &format!("SSD '{}' reports {:.0}% of its life used", d.name, w),
                    "Drives usually keep working past 100% but become less reliable. Keep backups and consider replacing it.".into()));
            }
        }
        if let Some(t) = d.temp_c {
            if t >= 70.0 {
                out.push(rec("disk_hot", Warn, Medium, &format!("Drive '{}' is running at {:.0} C", d.name, t),
                    "That is hot for a drive. Sustained heat shortens its life and can cause throttling. Check airflow, and for NVMe drives the heatsink.".into()));
            }
        }
        if d.read_errors.map_or(false, |e| e > 0.0) && d.media.eq_ignore_ascii_case("HDD") {
            let mut r = rec("read_errors", Warn, Low, &format!("Drive '{}' has recorded read errors", d.name),
                "The drive's own counter shows read errors since it was made. Old drives collect a few, so this only matters if the number is growing. Compare it in CrystalDiskInfo over a few weeks.".into());
            r.guide = Some("disk_health");
            out.push(r);
        }
    }
    let has_ssd = si.disks.iter().any(|d| d.media.to_lowercase().contains("ssd")) || si.sys_drive_media.to_lowercase().contains("ssd");
    if h.trim_disabled && has_ssd {
        out.push(rec("trim_off", Tip, High, "TRIM is turned off, which can slow an SSD over time",
            "Run 'fsutil behavior set DisableDeleteNotify 0' in an administrator command prompt to turn it back on. Some third-party disk tools switch it off.".into()));
    }
    if h.uptime_days >= 14.0 {
        let mut r = rec("long_uptime", Tip, Medium, &format!("Windows hasn't fully restarted in {:.0} days", h.uptime_days),
            "'Shut down' with Fast Startup does not fully reset Windows, so memory leaks, stuck drivers and half-finished updates survive. A real Restart fixes a surprising number of 'it got slower' complaints.".into());
        r.guide = Some("restart_clean");
        out.push(r);
    }
    if h.pending_reboot {
        out.push(rec("pending_reboot", Tip, High, "A restart is waiting to finish an update or install",
            "Windows has changes it can only complete on restart. Until then, drivers and updates may be half-applied, which can cause odd lag.".into()));
    }
    if let Some(p) = h.top_ram.first() {
        let share = if si.ram_gb > 0.0 { p.ram_mb / (si.ram_gb * 1024.0) } else { 0.0 };
        if share >= 0.30 && p.ram_mb >= 2000.0 {
            out.push(rec("ram_hog", Tip, Medium, &format!("{} is using {:.1} GB, {:.0}% of your RAM", p.name, p.ram_mb / 1024.0, share * 100.0),
                "When RAM runs short, Windows swaps to disk and everything stutters. If that program isn't what you're using right now, closing it frees real performance.".into()));
        }
    }
    if h.ram_free_mb > 0.0 && h.ram_free_mb < 1024.0 {
        out.push(rec("ram_pressure", Warn, Medium, &format!("Only {:.0} MB of RAM is free right now", h.ram_free_mb),
            "Very little free memory at the moment of the scan. If this is while idle, something is leaking or you need more RAM.".into()));
    }
    out
}

/// Changes dated from `window` days before the problem started up to the day after it. Dates are days since 1970.
pub fn suspects(changes: &[Change], started_day: i64, window: i64) -> Vec<&Change> {
    changes.iter().filter(|c| {
        crate::util::parse_date(&c.date).map_or(false, |d| d >= started_day - window && d <= started_day + 1)
    }).collect()
}

/// Everything that changed on or after `day` (days since 1970).
pub fn changes_since(changes: &[Change], day: i64) -> Vec<&Change> {
    changes.iter().filter(|c| crate::util::parse_date(&c.date).map_or(false, |d| d >= day)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{from_json as si_from_json, DEMO_JSON};

    #[test]
    fn demo_parses() {
        let h = from_json(DEMO_HEALTH).unwrap();
        assert_eq!(h.gpu_resets, 4);
        assert_eq!(h.crashes[0].app, "MapleStory.exe");
        assert_eq!(h.disks[0].wear_pct, None);
        assert_eq!(h.disks[0].read_errors, Some(12.0));
        assert_eq!(h.changes.len(), 3);
        assert!(h.pending_reboot);
    }
    #[test]
    fn findings_flag_real_problems_only() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let ids: Vec<_> = findings(&from_json(DEMO_HEALTH).unwrap(), &si).iter().map(|r| r.id).collect();
        for want in ["gpu_resets", "disk_errors", "app_crashes", "long_uptime", "pending_reboot", "read_errors"] {
            assert!(ids.contains(&want), "missing {want}: {ids:?}");
        }
        assert!(!ids.contains(&"whea"));
    }
    #[test]
    fn every_guide_and_tweak_reference_resolves() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let mut all = findings(&from_json(DEMO_HEALTH).unwrap(), &si);
        all.extend(crate::game::findings(&crate::game::from_json("MapleStory", crate::game::DEMO_GAME).unwrap(), &si));
        for r in all {
            if let Some(g) = r.guide { assert!(crate::guides::find(g).is_some(), "{} -> guide {g}", r.id); }
            if let Some(t) = r.tweak { assert!(crate::tweaks::find(t).is_some(), "{} -> tweak {t}", r.id); }
        }
    }
    #[test]
    fn clean_pc_has_no_findings() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let h = from_json(r#"{"disks":[{"name":"x","media":"SSD","health":"Healthy"}],"uptime_days":1,"ram_free_mb":9000}"#).unwrap();
        assert!(findings(&h, &si).is_empty());
    }
    #[test]
    fn suspect_window() {
        let ch = vec![
            Change { date: "2026-11-24".into(), kind: "Driver installed".into(), what: "x".into() },
            Change { date: "2026-11-01".into(), kind: "Windows update".into(), what: "y".into() }];
        let start = crate::util::parse_date("2026-11-25").unwrap();
        let s = suspects(&ch, start, 7);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].what, "x");
    }
}
