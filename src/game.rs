//! Game Doctor: investigate ONE program that "used to run fine and now lags". It looks at the facts that actually
//! explain that (where the game lives, whether Defender is scanning it, what Windows logged about it, and what the
//! PC is doing while it runs), and the Health tab's change timeline shows what changed around when it started.
use crate::model::SystemInfo;
use crate::rules::{rec, Confidence, Rec, Severity};
use crate::scan::{f, s};
use crate::util::run_ps_env;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub seconds: u32,
    pub game_cores: f64,   // 1.0 = one full CPU core
    pub game_ram_mb: f64,
    pub game_read_mbs: f64,
    pub game_write_mbs: f64,
    pub disk_busy_pct: f64,
    pub defender_cores: f64,
    pub ram_free_mb: f64,
}

#[derive(Debug, Clone, Default)]
pub struct GameReport {
    pub query: String,
    pub running: bool,
    pub path: String,
    pub drive: String,
    pub drive_media: String,
    pub drive_free_gb: f64,
    pub drive_size_gb: f64,
    pub crash_count: u32,
    pub crash_dates: Vec<String>,
    pub defender_on: Option<bool>,
    pub defender_excluded: Option<bool>, // None = couldn't read (needs administrator)
    pub sample: Option<Sample>,
}

/// Only letters, digits, space . _ - are allowed, so the name can never be treated as code or a wildcard.
pub fn clean_query(input: &str) -> Option<String> {
    let t = input.trim();
    let t = t.strip_suffix(".exe").or_else(|| t.strip_suffix(".EXE")).unwrap_or(t).trim();
    if t.len() < 2 || t.len() > 60 { return None; }
    if !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')) { return None; }
    Some(t.to_string())
}

const GAME_PS: &str = r##"
$ErrorActionPreference='SilentlyContinue'
try { [Console]::OutputEncoding=[Text.Encoding]::UTF8 } catch {}
$q=$env:PITCREW_APP
$p=@(Get-Process | Where-Object { $_.ProcessName -like "*$q*" })
$path=''
if($p.Count -gt 0){ $path=[string](($p | Where-Object { $_.Path } | Select-Object -First 1).Path) }
if(-not $path){
  $keys='HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
  $hit=Get-ItemProperty $keys | Where-Object { $_.DisplayName -like "*$q*" -and $_.InstallLocation } | Select-Object -First 1
  if($hit){ $path=[string]$hit.InstallLocation }
}
$dl=''; if($path -match '^([A-Za-z]):'){ $dl=$Matches[1].ToUpper() }
$media=''; $free=0; $size=0
if($dl){
  try { $media=MediaOf (Get-Partition -DriveLetter $dl | Get-Disk | Get-PhysicalDisk | Select-Object -First 1) } catch {}
  $v=Get-PSDrive -Name $dl; if($v){ $free=[math]::Round($v.Free/1GB,1); $size=[math]::Round(($v.Used+$v.Free)/1GB,1) }
}
$crashDates=@(); $crashCount=0
try { $ev=@(Get-WinEvent -FilterHashtable @{LogName='Application';Id=1000,1002;StartTime=(Get-Date).AddDays(-60)} -MaxEvents 1000 -ErrorAction Stop | Where-Object { $_.Message -like "*$q*" })
  $crashCount=$ev.Count; $crashDates=@($ev | ForEach-Object { $_.TimeCreated.ToString('yyyy-MM-dd') } | Select-Object -Unique | Select-Object -First 5) } catch {}
$defOn=$null; $excl=$null
$mp=Get-MpComputerStatus; if($mp){ $defOn=[bool]$mp.RealTimeProtectionEnabled }
$pref=Get-MpPreference
if($pref -and -not (([string]$pref.ExclusionPath) -match 'administrator')){
  $excl=$false
  foreach($e in @($pref.ExclusionPath)){ if($e -and $path -and $path.StartsWith($e,[StringComparison]::OrdinalIgnoreCase)){ $excl=$true } }
  foreach($e in @($pref.ExclusionProcess)){ if($e -and $e -like "*$q*"){ $excl=$true } }
}
$sample=$null
if($p.Count -gt 0){
  $ids=@($p | ForEach-Object { $_.Id }); $n=4
  $a=@{cpu=0.0;ram=0.0;rd=0.0;wr=0.0;disk=0.0;def=0.0;free=0.0}
  for($i=0;$i -lt $n;$i++){
    $all=@(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process)
    $mine=@($all | Where-Object { $ids -contains $_.IDProcess })
    $a.cpu+=(($mine | Measure-Object PercentProcessorTime -Sum).Sum)/100
    $a.ram+=(($mine | Measure-Object WorkingSet -Sum).Sum)/1MB
    $a.rd +=(($mine | Measure-Object IOReadBytesPersec -Sum).Sum)/1MB
    $a.wr +=(($mine | Measure-Object IOWriteBytesPersec -Sum).Sum)/1MB
    $a.def+=((@($all | Where-Object { $_.Name -eq 'MsMpEng' }) | Measure-Object PercentProcessorTime -Sum).Sum)/100
    $dk=Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk -Filter "Name='_Total'"
    $a.disk+=[double]$dk.PercentDiskTime
    $a.free+=[double](Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory/1024
    if($i -lt ($n-1)){ Start-Sleep -Seconds 2 }
  }
  $sample=[pscustomobject]@{seconds=(($n-1)*2);game_cores=[math]::Round($a.cpu/$n,2);game_ram_mb=[math]::Round($a.ram/$n);game_read_mbs=[math]::Round($a.rd/$n,1);game_write_mbs=[math]::Round($a.wr/$n,1);disk_busy_pct=[math]::Round($a.disk/$n);defender_cores=[math]::Round($a.def/$n,2);ram_free_mb=[math]::Round($a.free/$n)}
}
$ErrorActionPreference='Continue'
[pscustomobject]@{ running=($p.Count -gt 0); path=$path; drive=$dl; media=$media; free_gb=$free; size_gb=$size; crash_count=$crashCount; crash_dates=$crashDates; defender_on=$defOn; defender_excluded=$excl; sample=$sample } | ConvertTo-Json -Depth 5 -Compress
"##;

pub const DEMO_GAME: &str = r#"{"running":true,"path":"D:\\Games\\MapleStory\\MapleStory.exe","drive":"D","media":"HDD","free_gb":22.0,"size_gb":931.0,
 "crash_count":3,"crash_dates":["2026-11-26","2026-11-25","2026-11-25"],"defender_on":true,"defender_excluded":false,
 "sample":{"seconds":6,"game_cores":1.0,"game_ram_mb":1400,"game_read_mbs":14.2,"game_write_mbs":0.4,"disk_busy_pct":96,"defender_cores":0.9,"ram_free_mb":900}}"#;

fn opt_bool(v: &Value, k: &str) -> Option<bool> { v.get(k).and_then(|x| x.as_bool()) }

pub fn from_json(query: &str, text: &str) -> Result<GameReport, String> {
    let v: Value = crate::scan::parse_output(text, "game scan")?;
    let sample = v.get("sample").filter(|x| x.is_object()).map(|x| Sample {
        seconds: f(x, "seconds") as u32, game_cores: f(x, "game_cores"), game_ram_mb: f(x, "game_ram_mb"),
        game_read_mbs: f(x, "game_read_mbs"), game_write_mbs: f(x, "game_write_mbs"), disk_busy_pct: f(x, "disk_busy_pct"),
        defender_cores: f(x, "defender_cores"), ram_free_mb: f(x, "ram_free_mb") });
    let dates = match v.get("crash_dates") {
        Some(Value::Array(a)) => a.iter().filter_map(|d| d.as_str().map(String::from)).collect(),
        Some(Value::String(d)) => vec![d.clone()],
        _ => vec![],
    };
    Ok(GameReport {
        query: query.to_string(),
        running: matches!(v.get("running"), Some(Value::Bool(true))),
        path: s(&v, "path"), drive: s(&v, "drive"), drive_media: s(&v, "media"),
        drive_free_gb: f(&v, "free_gb"), drive_size_gb: f(&v, "size_gb"),
        crash_count: f(&v, "crash_count") as u32, crash_dates: dates,
        defender_on: opt_bool(&v, "defender_on"), defender_excluded: opt_bool(&v, "defender_excluded"),
        sample,
    })
}

pub fn investigate(query: &str, demo: bool) -> Result<GameReport, String> {
    let q = clean_query(query).ok_or("Type the program's name (letters and numbers only), for example MapleStory.")?;
    if demo || !cfg!(windows) { return from_json(&q, DEMO_GAME); }
    from_json(&q, &run_ps_env(&format!("{}{}", crate::util::MEDIA_FN, GAME_PS), &[("PITCREW_APP", &q)])?)
}

pub fn findings(r: &GameReport, si: &SystemInfo) -> Vec<Rec> {
    use Confidence::*;
    use Severity::*;
    let mut out = vec![];
    if r.path.is_empty() && !r.running {
        out.push(rec("game_notfound", Info, High, "Couldn't find that program",
            "It isn't running and isn't in the list of installed programs. Start it, wait until it has loaded, and scan again, so Pitcrew can see where it lives and watch what the PC does while it runs.".into()));
        return out;
    }
    let other_ssd = si.disks.iter().any(|d| d.media.to_lowercase().contains("ssd"));
    if r.drive_media.eq_ignore_ascii_case("HDD") {
        let mut x = rec("game_on_hdd", Important, High, &format!("The game is on a hard drive ({}:)", r.drive),
            if other_ssd { "Loading screens are mostly disk reads, and a hard drive is many times slower than an SSD for that. You have an SSD, so moving the game there is the single biggest fix for slow loading.".to_string() }
            else { "Loading screens are mostly disk reads, and a hard drive is many times slower than an SSD for that. An SSD is the biggest upgrade for load times.".to_string() });
        x.guide = Some(if other_ssd { "free_space" } else { "ssd" });
        out.push(x);
    }
    if !r.drive.is_empty() && r.drive_media.is_empty() {
        out.push(rec("game_media_unknown", Info, High, &format!("Couldn't tell whether drive {}: is an SSD or a hard drive", r.drive),
            "Windows didn't report the drive type, which is common with some USB, RAID and older drivers. Open the Health tab (drive health) to see it. If it is a hard drive, slow loading is expected and an SSD fixes it.".into()));
    }
    if r.drive_size_gb > 0.0 && (r.drive_free_gb < 15.0 || r.drive_free_gb / r.drive_size_gb < 0.10) {
        out.push(rec("game_drive_full", Warn, High, &format!("The game's drive is nearly full ({:.0} GB free of {:.0} GB)", r.drive_free_gb, r.drive_size_gb),
            "A nearly full drive slows writes, patching and shader/cache files. Free some space.".into()));
    }
    if r.crash_count > 0 {
        out.push(rec("game_crashes", if r.crash_count >= 3 { Warn } else { Info }, High,
            &format!("Windows logged {} crash/hang report(s) for it in the last 60 days", r.crash_count),
            format!("Most recent days: {}. Crashes and hangs often start after a driver, game or overlay update. Check the timeline on the Health tab for what changed on or just before those days.", r.crash_dates.join(", "))));
    }
    if let Some(sm) = &r.sample {
        if sm.disk_busy_pct >= 85.0 {
            let mut x = rec("game_disk_busy", Important, High, &format!("The disk was {:.0}% busy while the game ran", sm.disk_busy_pct),
                format!("A disk this busy makes loading and stuttering inevitable. The game itself was reading {:.1} MB/s and writing {:.1} MB/s, so something else may be competing: a Defender scan, an update, a sync client or another program.", sm.game_read_mbs, sm.game_write_mbs));
            x.guide = Some("startup");
            out.push(x);
        }
        if sm.defender_cores >= 0.4 {
            let excluded = r.defender_excluded == Some(true);
            if !excluded {
                let mut x = rec("game_defender", Warn, Medium, &format!("Windows Defender was using about {:.1} CPU cores while the game ran", sm.defender_cores),
                    "Real-time scanning of game files can noticeably slow loading. Excluding the game's own folder is a common fix.".into());
                x.tradeoff = Some("Files in an excluded folder are no longer scanned. Only do it for a game you trust, never for Downloads or a whole drive.".into());
                x.guide = Some("defender_exclusion");
                out.push(x);
            }
        }
        if sm.ram_free_mb > 0.0 && sm.ram_free_mb < 1024.0 {
            out.push(rec("game_ram", Warn, Medium, &format!("Only {:.0} MB of RAM was free while the game ran", sm.ram_free_mb),
                "When free memory runs out, Windows pushes data to disk and the game stutters. Close big programs (browsers are the usual culprit) before playing.".into()));
        }
        if sm.game_cores >= 0.85 && sm.game_cores <= 1.3 {
            out.push(rec("game_one_core", Info, Medium, "The game is maxing out one CPU core",
                "Many games lean on one main thread, so one core at its limit with the rest idle means your CPU's single-core speed is the ceiling, not the number of cores. Nothing wrong in that, but a tweak elsewhere won't beat it.".into()));
        }
    } else if r.running {
        out.push(rec("game_nosample", Info, High, "Couldn't take live measurements", "Run the scan again while the game is on its loading screen or showing the lag.".into()));
    } else {
        out.push(rec("game_not_running", Info, High, "The game wasn't running during the scan",
            "Start it and scan again at the moment it lags, so Pitcrew can see disk, CPU and Defender activity.".into()));
    }
    if r.defender_excluded.is_none() && r.defender_on == Some(true) {
        out.push(rec("game_excl_unknown", Info, High, "Couldn't read Defender's exclusions", "Run Pitcrew as administrator to see whether the game folder is already excluded.".into()));
    }
    if r.sample.is_some() && out.iter().all(|x| x.severity <= Info) {
        out.push(rec("game_none", Info, Medium, "Nothing on this PC explains it",
            "If nothing here stands out, the cause may not be your PC. For an online game, long loads are often the game's servers or a patch. If you can, ask whether others have the same problem right now, then try a real restart and a repair/verify in the game's launcher.".into()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{from_json as si_from_json, DEMO_JSON};

    #[test]
    fn query_cleaning() {
        assert_eq!(clean_query("  MapleStory.exe ").as_deref(), Some("MapleStory"));
        assert_eq!(clean_query("Elden Ring").as_deref(), Some("Elden Ring"));
        for bad in ["", "a", "x; calc", "a*b", "$(evil)", "a\"b", "'; rm"] { assert!(clean_query(bad).is_none(), "{bad}"); }
    }
    #[test]
    fn demo_diagnosis() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let r = from_json("MapleStory", DEMO_GAME).unwrap();
        assert!(r.running && r.path.contains("MapleStory"));
        let ids: Vec<_> = findings(&r, &si).iter().map(|x| x.id).collect();
        for want in ["game_on_hdd", "game_disk_busy", "game_defender", "game_crashes", "game_ram", "game_one_core"] {
            assert!(ids.contains(&want), "missing {want}: {ids:?}");
        }
    }
    #[test]
    fn excluded_folder_is_not_nagged() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let mut r = from_json("MapleStory", DEMO_GAME).unwrap();
        r.defender_excluded = Some(true);
        assert!(!findings(&r, &si).iter().any(|x| x.id == "game_defender"));
    }
    #[test]
    fn not_running_does_not_claim_nothing_is_wrong() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let r = from_json("MapleStory", r#"{"running":false,"path":"G:\\Steam\\MapleStory","drive":"G","media":"","free_gb":173,"size_gb":930,"crash_count":1,"crash_dates":"2026-11-29"}"#).unwrap();
        let ids: Vec<_> = findings(&r, &si).iter().map(|x| x.id).collect();
        assert!(!ids.contains(&"game_none"), "{ids:?}");
        assert!(ids.contains(&"game_not_running") && ids.contains(&"game_media_unknown"), "{ids:?}");
    }
    #[test]
    fn not_found() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let r = from_json("Nope", r#"{"running":false,"path":"","sample":null}"#).unwrap();
        assert_eq!(findings(&r, &si)[0].id, "game_notfound");
    }
}
