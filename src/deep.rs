//! EXPERIMENTAL deep capture: "what is the game itself doing?"
//!
//! For about 30 seconds it reads Windows' own performance data for the game's process (GPU engine use, video memory,
//! its busiest thread, page faults, disk activity) and, optionally, real frame times through PresentMon (Intel's
//! open-source tool, which reads Windows' standard frame-presentation events). From that it names the bottleneck
//! (GPU, one maxed CPU thread, disk, memory) with the numbers that prove it, and it remembers each capture so a later
//! one can show a measured before/after.
//!
//! It never injects code into the game and never reads the game's memory.
use crate::scan::{f, items, s};
use crate::util::run_ps_env;
use serde_json::{json, Value};
use std::path::PathBuf;

pub const DEFAULT_SECS: u32 = 30;
const PRESENTMON_URL_PREFIX: &str = "https://github.com/GameTechDev/PresentMon/releases/download/";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counters {
    pub samples: usize,
    pub gpu_pct: f64,        // average of the busiest GPU engine (3D, compute, ...) for this process
    pub gpu_pct_peak: f64,
    pub vram_mb: f64,
    pub main_thread_pct: f64, // average of the busiest thread; 100 = one full core
    pub cores: f64,
    pub disk_busy_pct: f64,
    pub disk_queue: f64,
    pub pages_in_per_s: f64,  // hard page faults: Windows reading memory back from disk
    pub free_ram_mb: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Which program the frames were measured from (empty when unknown).
    pub app: String,
    pub frames: usize,
    pub avg_fps: f64,
    pub low1_fps: f64,
    pub low01_fps: f64,
    pub worst_ms: f64,
    pub stutters: usize,
    pub avg_ms: f64,
    pub cpu_busy_ms: Option<f64>,
    pub gpu_busy_ms: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct DeepReport {
    pub game: String,
    pub when_unix: i64,
    pub counters: Option<Counters>,
    pub frames: Option<FrameStats>,
    pub frame_note: Option<String>, // why there are no frame stats, if so
    pub tweaks_on: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Gpu, CpuThread, Disk, Memory, NotThePc, Unclear }

#[derive(Clone, Debug)]
pub struct Verdict { pub kind: Kind, pub headline: String, pub evidence: Vec<String>, pub advice: Vec<String> }

// ---------- frame-time maths ----------

fn mean(v: &[f64]) -> f64 { if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 } }

/// Average FPS of the slowest `fraction` of frames (the "1% low" convention used by capture tools).
fn low_fps(sorted_desc: &[f64], fraction: f64) -> f64 {
    let n = ((sorted_desc.len() as f64 * fraction).ceil() as usize).max(1).min(sorted_desc.len());
    let ms = mean(&sorted_desc[..n]);
    if ms > 0.0 { 1000.0 / ms } else { 0.0 }
}

pub fn frame_stats(frame_ms: &[f64], cpu_busy: &[f64], gpu_busy: &[f64]) -> Option<FrameStats> {
    let ft: Vec<f64> = frame_ms.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if ft.len() < 30 { return None; }
    let avg_ms = mean(&ft);
    let mut sorted = ft.clone();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
    let median = sorted[sorted.len() / 2];
    let stutters = ft.iter().filter(|&&x| x > median * 2.5 && x > 25.0).count();
    let opt = |v: &[f64]| { let v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite() && *x >= 0.0).collect(); if v.is_empty() { None } else { Some(mean(&v)) } };
    Some(FrameStats { app: String::new(),
        frames: ft.len(), avg_fps: 1000.0 / avg_ms, low1_fps: low_fps(&sorted, 0.01), low01_fps: low_fps(&sorted, 0.001),
        worst_ms: sorted[0], stutters, avg_ms, cpu_busy_ms: opt(cpu_busy), gpu_busy_ms: opt(gpu_busy),
    })
}

const NOT_GAMES: &[&str] = &["dwm.exe", "explorer.exe", "shellexperiencehost.exe", "searchhost.exe", "startmenuexperiencehost.exe", "textinputhost.exe", "applicationframehost.exe", "lockapp.exe", "msedgewebview2.exe"];

/// PresentMon is run for every program at once, so a game whose process name Pitcrew guessed wrong is still found:
/// prefer a program whose name contains the game's name, otherwise the program that drew the most frames (not the desktop).
pub fn parse_for_game(text: &str, game: &str) -> Result<FrameStats, String> {
    let mut lines = text.lines();
    let head = lines.next().ok_or("PresentMon wrote an empty file")?;
    let header: Vec<String> = head.split(',').map(|h| h.trim().trim_matches('"').to_lowercase()).collect();
    let Some(app_col) = header.iter().position(|h| h == "application" || h == "processname") else { return parse_presentmon_csv(text); };
    let mut groups: std::collections::HashMap<String, Vec<&str>> = std::collections::HashMap::new();
    for l in lines {
        if let Some(a) = l.split(',').nth(app_col) { groups.entry(a.trim().trim_matches('"').to_string()).or_default().push(l); }
    }
    let want = game.to_lowercase().trim_end_matches(".exe").to_string();
    let by_name = groups.keys().filter(|k| !want.is_empty() && k.to_lowercase().contains(&want)).max_by_key(|k| groups[*k].len()).cloned();
    let chosen = by_name.or_else(|| groups.keys().filter(|k| !NOT_GAMES.contains(&k.to_lowercase().as_str())).max_by_key(|k| groups[*k].len()).cloned());
    let Some(app) = chosen else { return Err("PresentMon recorded no programs drawing frames.".into()); };
    let mut sub = String::from(head);
    for l in &groups[&app] { sub.push('\n'); sub.push_str(l); }
    let mut st = parse_presentmon_csv(&sub)?;
    st.app = app;
    Ok(st)
}

/// Parse a PresentMon CSV (versions 1.x and 2.x use different column names).
pub fn parse_presentmon_csv(text: &str) -> Result<FrameStats, String> {
    let mut lines = text.lines();
    let header: Vec<String> = lines.next().ok_or("PresentMon wrote an empty file")?.split(',').map(|h| h.trim().trim_matches('"').to_lowercase()).collect();
    let col = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let ft = col(&["frametime", "msbetweenpresents"]).ok_or("The PresentMon file has no frame-time column")?;
    let cpu = col(&["cpubusy"]);
    let gpu = col(&["gpubusy"]);
    let (mut f_ms, mut c_ms, mut g_ms) = (vec![], vec![], vec![]);
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        if let Some(v) = cells.get(ft).and_then(|x| x.trim().parse::<f64>().ok()) {
            f_ms.push(v);
            if let Some(v) = cpu.and_then(|i| cells.get(i)).and_then(|x| x.trim().parse::<f64>().ok()) { c_ms.push(v); }
            if let Some(v) = gpu.and_then(|i| cells.get(i)).and_then(|x| x.trim().parse::<f64>().ok()) { g_ms.push(v); }
        }
    }
    frame_stats(&f_ms, &c_ms, &g_ms).ok_or_else(|| "Too few frames were captured (the game needs to be drawing frames, in the foreground, during the capture).".into())
}

// ---------- the verdict ----------

pub fn diagnose(c: Option<&Counters>, fr: Option<&FrameStats>) -> Verdict {
    let mut ev: Vec<String> = vec![];
    let v = |kind, headline: &str, ev: Vec<String>, advice: &[&str]| Verdict { kind, headline: headline.into(), evidence: ev, advice: advice.iter().map(|s| s.to_string()).collect() };

    if let Some(c) = c {
        if c.free_ram_mb > 0.0 && c.free_ram_mb < 700.0 || c.pages_in_per_s > 250.0 {
            ev.push(format!("{:.0} MB of RAM was free and Windows read {:.0} pages/s back from disk (hard faults)", c.free_ram_mb, c.pages_in_per_s));
            return v(Kind::Memory, "The PC is running out of memory", ev,
                &["Close browsers and other big programs before playing.", "If this is normal for you, more RAM is the real fix."]);
        }
    }
    if let Some(fr) = fr {
        if let (Some(cpu), Some(gpu)) = (fr.cpu_busy_ms, fr.gpu_busy_ms) {
            ev.push(format!("Per frame ({:.1} ms): the CPU was busy {:.1} ms, the GPU {:.1} ms", fr.avg_ms, cpu, gpu));
            if gpu >= fr.avg_ms * 0.85 && gpu >= cpu {
                return v(Kind::Gpu, "The graphics card is the limit", ev,
                    &["Lower resolution or render scale: that is the setting with the biggest effect on a GPU limit.", "Turn down shadows, anti-aliasing and view distance.", "Check the GPU isn't thermal throttling (HWiNFO on the Tools tab)."]);
            }
            if cpu >= fr.avg_ms * 0.85 {
                return v(Kind::CpuThread, "The CPU is the limit", ev,
                    &["Lower settings that load the CPU: view distance, crowd and NPC counts, physics.", "Close background programs, then re-measure.", "A faster CPU (single-core speed) is the real fix."]);
            }
        }
    }
    if let Some(c) = c {
        ev.push(format!("GPU {:.0}% busy (peak {:.0}%), busiest CPU thread {:.0}% of a core, disk {:.0}% busy", c.gpu_pct, c.gpu_pct_peak, c.main_thread_pct, c.disk_busy_pct));
        if c.disk_busy_pct >= 85.0 && c.gpu_pct < 70.0 {
            return v(Kind::Disk, "The disk is the limit", ev,
                &["Move the game to an SSD.", "Check Defender isn't scanning the game folder (Game Doctor shows this).", "Close anything else using the disk (updates, sync, downloads)."]);
        }
        if c.gpu_pct >= 90.0 {
            return v(Kind::Gpu, "The graphics card is the limit", ev,
                &["Lower resolution or render scale first.", "Turn down shadows, anti-aliasing and view distance.", "Check the GPU isn't thermal throttling (HWiNFO on the Tools tab)."]);
        }
        if c.main_thread_pct >= 90.0 {
            return v(Kind::CpuThread, "One CPU thread is the limit", ev,
                &["The game's main thread is maxed out, so more cores won't help; single-core speed does.", "Lower view distance, crowd and NPC counts.", "Close background programs so nothing competes for that core."]);
        }
        if c.cores < 0.15 && c.gpu_pct < 10.0 {
            return v(Kind::Unclear, "The game looked idle during the capture", ev,
                &["It used almost no CPU or GPU, so it was probably at a launcher, minimised or sitting at a menu.", "Click into the game and play normally (ideally in the spot that lags) for the whole capture, then capture again.", "If the game really was in the foreground, Pitcrew may have measured a helper process instead of the game itself."]);
        }
        if fr.is_none() && c.gpu_pct < 60.0 && c.main_thread_pct < 70.0 && c.disk_busy_pct < 60.0 {
            return v(Kind::Unclear, "Nothing was maxed out, but this is only half the picture", ev,
                &["The GPU, CPU, disk and memory had room to spare during the capture.", "Without frame times I can't see whether the game was actually running slowly, so I can't say it's outside the PC.", "Run the capture again and make sure frame times come through (run Pitcrew as administrator, game in the foreground)."]);
        }
        if c.gpu_pct < 60.0 && c.main_thread_pct < 70.0 && c.disk_busy_pct < 60.0 {
            return v(Kind::NotThePc, "Nothing on this PC is the limit", ev,
                &["The GPU, CPU, disk and memory all had room to spare.", "Then the slowness is probably outside the PC: a frame cap, V-Sync, or (for online games) the game's servers or your connection."]);
        }
    }
    v(Kind::Unclear, "No single clear bottleneck", ev, &["Capture again while the problem is happening (for example during the loading screen or the laggy area)."])
}

// ---------- history and before/after ----------

pub fn captures_file() -> PathBuf { crate::watch::data_dir().join("captures.json") }

fn to_json(r: &DeepReport) -> Value {
    json!({"game": r.game, "when": r.when_unix, "tweaks_on": r.tweaks_on,
           "avg_fps": r.frames.as_ref().map(|f| f.avg_fps), "low1": r.frames.as_ref().map(|f| f.low1_fps), "stutters": r.frames.as_ref().map(|f| f.stutters),
           "gpu": r.counters.as_ref().map(|c| c.gpu_pct), "thread": r.counters.as_ref().map(|c| c.main_thread_pct), "disk": r.counters.as_ref().map(|c| c.disk_busy_pct)})
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past { pub game: String, pub when: i64, pub avg_fps: Option<f64>, pub low1: Option<f64>, pub gpu: Option<f64>, pub thread: Option<f64>, pub tweaks_on: Vec<String> }

pub fn load_past(file: &std::path::Path) -> Vec<Past> {
    let v = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(Value::Array(a)) = v else { return vec![] };
    a.iter().map(|x| Past {
        game: s(x, "game"), when: x.get("when").and_then(|w| w.as_i64()).unwrap_or(0),
        avg_fps: x.get("avg_fps").and_then(|w| w.as_f64()), low1: x.get("low1").and_then(|w| w.as_f64()),
        gpu: x.get("gpu").and_then(|w| w.as_f64()), thread: x.get("thread").and_then(|w| w.as_f64()),
        tweaks_on: items(x, "tweaks_on").iter().filter_map(|t| t.as_str().map(String::from)).collect(),
    }).collect()
}

pub fn save_capture(file: &std::path::Path, r: &DeepReport) {
    let mut all: Vec<Value> = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    all.push(to_json(r));
    let keep = all.len().saturating_sub(100);
    all.drain(..keep);
    if let Some(d) = file.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(file, serde_json::to_string_pretty(&Value::Array(all)).unwrap_or_default());
}

/// "Avg FPS 58 -> 71 (+22%) ..." against the previous capture of the same game, with the tweaks that differ between the two.
pub fn compare(prev: &Past, now: &DeepReport) -> Option<String> {
    let nf = now.frames.as_ref()?;
    let pf = prev.avg_fps?;
    let pct = |a: f64, b: f64| if a > 0.0 { (b - a) / a * 100.0 } else { 0.0 };
    let mut out = format!("Average {:.0} -> {:.0} FPS ({:+.0}%)", pf, nf.avg_fps, pct(pf, nf.avg_fps));
    if let Some(l) = prev.low1 { out.push_str(&format!(", 1% low {:.0} -> {:.0} ({:+.0}%)", l, nf.low1_fps, pct(l, nf.low1_fps))); }
    let newly: Vec<&String> = now.tweaks_on.iter().filter(|t| !prev.tweaks_on.contains(t)).collect();
    let gone: Vec<&String> = prev.tweaks_on.iter().filter(|t| !now.tweaks_on.contains(t)).collect();
    if !newly.is_empty() { out.push_str(&format!(". Newly on since then: {}", newly.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))); }
    if !gone.is_empty() { out.push_str(&format!(". Turned off since then: {}", gone.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))); }
    if newly.is_empty() && gone.is_empty() { out.push_str(". No Pitcrew tweaks changed between the two, so this difference comes from something else (settings, scene, background load). Compare like with like: same place, same settings"); }
    out.push('.');
    Some(out)
}

// ---------- capturing ----------

const COUNTERS_PS: &str = r##"
$ErrorActionPreference='SilentlyContinue'
$q=$env:PITCREW_APP; $secs=[int]$env:PITCREW_SECS
$p=@(Get-Process | Where-Object { $_.ProcessName -like "*$q*" } | Sort-Object WorkingSet64 -Descending)
if($p.Count -eq 0){ '{"error":"The program is not running. Start it and capture while it is on screen."}'; exit }
$id=$p[0].Id
$rows=@()
for($i=0;$i -lt $secs;$i++){
  $t0=Get-Date
  $gpu=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_${id}_%'")
  $gmax=($gpu | Group-Object { ($_.Name -split '_engtype_')[-1] } | ForEach-Object { ($_.Group | Measure-Object UtilizationPercentage -Sum).Sum } | Measure-Object -Maximum).Maximum
  $vr=(@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid_${id}_%'") | Measure-Object DedicatedUsage -Sum).Sum
  $tmax=(@(Get-CimInstance Win32_PerfFormattedData_PerfProc_Thread -Filter "IDProcess=$id") | Measure-Object PercentProcessorTime -Maximum).Maximum
  $pr=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$id"
  $dk=@(Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk | Where-Object { $_.Name -ne '_Total' })
  $os=Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory
  $rows+=[pscustomobject]@{gpu=[double]$gmax;vram=[double]$vr/1MB;thread=[double]$tmax;cpu=[double]$pr.PercentProcessorTime/100;
    disk=[double]($dk | Measure-Object PercentDiskTime -Maximum).Maximum;queue=[double]($dk | Measure-Object CurrentDiskQueueLength -Maximum).Maximum;
    pin=[double]$os.PagesInputPersec;free=[double]$os.AvailableMBytes}
  $left=1000-((Get-Date)-$t0).TotalMilliseconds; if($left -gt 0){ Start-Sleep -Milliseconds ([int]$left) }
}
[pscustomobject]@{pid=$id;rows=$rows} | ConvertTo-Json -Depth 4 -Compress
"##;

pub fn parse_counters(text: &str) -> Result<Counters, String> {
    let v = crate::scan::parse_output(text, "capture")?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) { return Err(e.to_string()); }
    let rows = items(&v, "rows");
    if rows.is_empty() { return Err("No samples were collected.".into()); }
    let col = |k: &str| rows.iter().map(|r| f(r, k)).collect::<Vec<f64>>();
    let max = |k: &str| col(k).into_iter().fold(0.0, f64::max);
    Ok(Counters {
        samples: rows.len(), gpu_pct: mean(&col("gpu")).min(100.0), gpu_pct_peak: max("gpu").min(100.0), vram_mb: max("vram"),
        main_thread_pct: mean(&col("thread")), cores: mean(&col("cpu")), disk_busy_pct: mean(&col("disk")).min(100.0),
        disk_queue: mean(&col("queue")), pages_in_per_s: mean(&col("pin")), free_ram_mb: col("free").into_iter().fold(f64::MAX, f64::min),
    })
}

pub fn capture_counters(game: &str, secs: u32) -> Result<Counters, String> {
    if !cfg!(windows) { return Err("Deep capture only works on Windows.".into()); }
    parse_counters(&run_ps_env(COUNTERS_PS, &[("PITCREW_APP", game), ("PITCREW_SECS", &secs.to_string())])?)
}

fn presentmon_dir() -> PathBuf { crate::watch::data_dir().join("tools") }

/// Download PresentMon once (official release, checked against the SHA-256 GitHub publishes) and return its path.
#[cfg(pm_bundled)]
static BUNDLED_PRESENTMON: &[u8] = include_bytes!("../assets/PresentMon.exe");

/// The copy that ships inside Pitcrew (MIT licensed, see THIRD-PARTY.txt): written out only if the one on disk differs.
#[cfg(pm_bundled)]
fn extract_bundled() -> Result<PathBuf, String> {
    let dir = presentmon_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = dir.join("PresentMon.exe");
    let same = std::fs::read(&exe).map(|b| b == BUNDLED_PRESENTMON).unwrap_or(false);
    if !same { std::fs::write(&exe, BUNDLED_PRESENTMON).map_err(|e| format!("could not unpack PresentMon: {e}"))?; }
    let _ = std::fs::write(dir.join("THIRD-PARTY.txt"), include_str!("../THIRD-PARTY.txt"));
    Ok(exe)
}

pub fn ensure_presentmon() -> Result<PathBuf, String> {
    if !cfg!(windows) { return Err("PresentMon only works on Windows.".into()); }
    #[cfg(pm_bundled)]
    { return extract_bundled(); }
    #[cfg(not(pm_bundled))]
    ensure_presentmon_download()
}

#[cfg(not(pm_bundled))]
fn ensure_presentmon_download() -> Result<PathBuf, String> {
    let dir = presentmon_dir();
    let exe = dir.join("PresentMon.exe");
    let digest_file = dir.join("PresentMon.sha256");
    if exe.exists() {
        if let Ok(expected) = std::fs::read_to_string(&digest_file) {
            let got = run_ps_env("(Get-FileHash -Algorithm SHA256 -LiteralPath $env:PITCREW_OUT).Hash", &[("PITCREW_OUT", &exe.to_string_lossy())]).unwrap_or_default();
            if got.trim().eq_ignore_ascii_case(expected.trim()) { return Ok(exe); }
        }
        let _ = std::fs::remove_file(&exe); // changed or unverifiable: fetch again
    }
    let info = run_ps_env(r##"
$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
$r=Invoke-RestMethod -Uri 'https://api.github.com/repos/GameTechDev/PresentMon/releases/latest' -Headers @{'User-Agent'='Pitcrew'}
$a=@($r.assets | Where-Object { $_.name -match '^PresentMon.*x64\.exe$' -and $_.name -notmatch 'Service|Capture|Setup|Installer' }) | Select-Object -First 1
if(-not $a){ '{"error":"no console build found"}' } else { [pscustomobject]@{name=$a.name;url=$a.browser_download_url;digest=$a.digest} | ConvertTo-Json -Compress }"##, &[])?;
    let v = crate::scan::parse_output(&info, "PresentMon lookup")?;
    if v.get("error").is_some() { return Err("Couldn't find PresentMon's console download on its releases page (github.com/GameTechDev/PresentMon/releases). Install it yourself and tell me the file name.".into()); }
    let url = s(&v, "url");
    let digest = s(&v, "digest");
    let sha = digest.strip_prefix("sha256:").ok_or("PresentMon's release has no published checksum, so it won't be downloaded automatically.")?.to_lowercase();
    if !url.starts_with(PRESENTMON_URL_PREFIX) { return Err("The PresentMon download address isn't from its official releases, so it was refused.".into()); }
    crate::updater::download_verified(&url, &exe, &sha)?;
    std::fs::write(&digest_file, &sha).map_err(|e| e.to_string())?;
    Ok(exe)
}

pub fn capture_frames(game: &str, secs: u32) -> Result<FrameStats, String> {
    let exe = ensure_presentmon()?;
    let csv = presentmon_dir().join("capture.csv");
    let _ = std::fs::remove_file(&csv);
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["--output_file"]).arg(&csv)
        .args(["--timed", &secs.to_string(), "--terminate_after_timed", "--no_console_stats", "--stop_existing_session"])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    let out = cmd.output().map_err(|e| format!("could not start PresentMon: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let o = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let said = if err.is_empty() { o } else { err };
    let text = std::fs::read_to_string(&csv).map_err(|_| capture_failure(&said))?;
    parse_for_game(&text, game).map_err(|e| if said.to_lowercase().contains("lost") { format!("{e} {}", capture_failure(&said)) } else { e })
}

/// Why a capture may have come back empty, from what PresentMon itself printed.
pub fn capture_failure(said: &str) -> String {
    let mut m = String::from("PresentMon didn't produce a capture. Common reasons: Pitcrew isn't running as administrator, or the game wasn't drawing frames in the foreground during the capture.");
    if said.to_lowercase().contains("lost") {
        m.push_str(" PresentMon also reported lost trace events: Windows dropped data because the system or another tool was holding the same trace session. Close overlays and other monitoring or capture tools (Afterburner/RTSS, Xbox Game Bar, other PresentMon-based tools) and try again. Some anti-cheat software can interfere too.");
    }
    if !said.is_empty() { m.push_str(&format!(" PresentMon said: {}", said.lines().last().unwrap_or(""))); }
    m
}

/// Capture the counters and (optionally) frame times at the same time.
pub fn capture(game: &str, secs: u32, with_frames: bool, tweaks_on: Vec<String>) -> Result<DeepReport, String> {
    let g = game.to_string();
    let frames_thread = with_frames.then(|| std::thread::spawn(move || capture_frames(&g, secs)));
    let counters = capture_counters(game, secs);
    let (frames, frame_note) = match frames_thread.map(|h| h.join().unwrap_or_else(|_| Err("frame capture crashed".into()))) {
        Some(Ok(f)) => (Some(f), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    let counters = match counters { Ok(c) => Some(c), Err(e) if frames.is_none() => return Err(e), Err(_) => None };
    Ok(DeepReport { game: game.into(), when_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0), counters, frames, frame_note, tweaks_on })
}

/// A believable capture for `--demo`.
pub fn demo() -> DeepReport {
    DeepReport {
        game: "MapleStory".into(), when_unix: 1_764_400_000, tweaks_on: vec!["game_mode".into(), "power_high".into()], frame_note: None,
        counters: Some(Counters { samples: 30, gpu_pct: 38.0, gpu_pct_peak: 52.0, vram_mb: 1180.0, main_thread_pct: 96.0, cores: 1.2, disk_busy_pct: 22.0, disk_queue: 0.4, pages_in_per_s: 12.0, free_ram_mb: 2100.0 }),
        frames: Some(FrameStats { app: "MapleStory.exe".into(), frames: 1820, avg_fps: 61.0, low1_fps: 34.0, low01_fps: 21.0, worst_ms: 96.0, stutters: 9, avg_ms: 16.4, cpu_busy_ms: Some(15.9), gpu_busy_ms: Some(6.1) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(ms: f64, n: usize) -> Vec<f64> { vec![ms; n] }

    #[test]
    fn frame_stats_basic() {
        let fs = frame_stats(&steady(16.667, 600), &[], &[]).unwrap();
        assert!((fs.avg_fps - 60.0).abs() < 0.1 && (fs.low1_fps - 60.0).abs() < 0.1 && fs.stutters == 0);
    }
    #[test]
    fn lows_and_stutters_catch_hitches() {
        let mut v = steady(16.667, 990);
        v.extend(steady(100.0, 10)); // ten 100 ms hitches in 1000 frames
        let fs = frame_stats(&v, &[], &[]).unwrap();
        assert_eq!(fs.stutters, 10);
        assert!((fs.low1_fps - 10.0).abs() < 0.5, "1% low should be the hitches: {}", fs.low1_fps);
        assert!(fs.avg_fps > 50.0, "{}", fs.avg_fps);
        assert_eq!(fs.worst_ms, 100.0);
    }
    #[test]
    fn too_few_frames_is_not_a_result() { assert!(frame_stats(&steady(16.0, 10), &[], &[]).is_none()); }

    #[test]
    fn parses_presentmon_2x_csv() {
        let mut csv = String::from("Application,ProcessID,FrameTime,CPUBusy,GPUBusy\n");
        for _ in 0..60 { csv.push_str("game.exe,100,16.7,15.9,6.0\n"); }
        let fs = parse_presentmon_csv(&csv).unwrap();
        assert!((fs.avg_fps - 59.9).abs() < 0.5);
        assert!((fs.cpu_busy_ms.unwrap() - 15.9).abs() < 0.01);
        assert!((fs.gpu_busy_ms.unwrap() - 6.0).abs() < 0.01);
    }
    #[test]
    fn parses_presentmon_1x_csv() {
        let mut csv = String::from("Application,ProcessID,msBetweenPresents,msInPresentAPI\n");
        for _ in 0..60 { csv.push_str("game.exe,100,8.33,0.2\n"); }
        let fs = parse_presentmon_csv(&csv).unwrap();
        assert!((fs.avg_fps - 120.0).abs() < 1.0);
        assert_eq!(fs.cpu_busy_ms, None);
    }
    #[test]
    fn bad_csv_gives_a_message() {
        assert!(parse_presentmon_csv("").is_err());
        assert!(parse_presentmon_csv("a,b,c\n1,2,3\n").unwrap_err().contains("frame-time"));
    }

    fn counters(gpu: f64, thread: f64, disk: f64, free: f64, pin: f64) -> Counters {
        Counters { samples: 30, gpu_pct: gpu, gpu_pct_peak: gpu, main_thread_pct: thread, disk_busy_pct: disk, free_ram_mb: free, pages_in_per_s: pin, ..Default::default() }
    }
    #[test]
    fn verdicts_from_counters() {
        assert_eq!(diagnose(Some(&counters(97.0, 40.0, 5.0, 4000.0, 0.0)), None).kind, Kind::Gpu);
        assert_eq!(diagnose(Some(&counters(35.0, 98.0, 5.0, 4000.0, 0.0)), None).kind, Kind::CpuThread);
        assert_eq!(diagnose(Some(&counters(20.0, 40.0, 95.0, 4000.0, 0.0)), None).kind, Kind::Disk);
        assert_eq!(diagnose(Some(&counters(30.0, 40.0, 10.0, 400.0, 0.0)), None).kind, Kind::Memory);
        assert_eq!(diagnose(Some(&counters(30.0, 40.0, 10.0, 4000.0, 500.0)), None).kind, Kind::Memory);
        assert_eq!(diagnose(Some(&counters(30.0, 40.0, 10.0, 4000.0, 0.0)), None).kind, Kind::Unclear, "no frame times: only half the picture");
        assert_eq!(diagnose(Some(&counters(75.0, 80.0, 30.0, 4000.0, 0.0)), None).kind, Kind::Unclear);
    }
    #[test]
    fn frame_busy_times_beat_counters() {
        let fr = FrameStats { avg_ms: 16.0, cpu_busy_ms: Some(15.0), gpu_busy_ms: Some(5.0), ..Default::default() };
        // counters say GPU is quiet and no thread is maxed, but per-frame times show the CPU side taking the whole frame
        assert_eq!(diagnose(Some(&counters(30.0, 50.0, 5.0, 4000.0, 0.0)), Some(&fr)).kind, Kind::CpuThread);
        let fr = FrameStats { avg_ms: 16.0, cpu_busy_ms: Some(4.0), gpu_busy_ms: Some(15.0), ..Default::default() };
        assert_eq!(diagnose(None, Some(&fr)).kind, Kind::Gpu);
    }
    #[test]
    fn parses_counter_output() {
        let c = parse_counters(r#"{"pid":5,"rows":[{"gpu":40,"vram":900,"thread":95,"cpu":1.1,"disk":10,"queue":0,"pin":0,"free":3000},{"gpu":60,"vram":1000,"thread":99,"cpu":1.3,"disk":20,"queue":1,"pin":10,"free":2500}]}"#).unwrap();
        assert_eq!(c.samples, 2);
        assert_eq!(c.gpu_pct, 50.0);
        assert_eq!(c.gpu_pct_peak, 60.0);
        assert_eq!(c.vram_mb, 1000.0);
        assert_eq!(c.free_ram_mb, 2500.0);
        assert!(parse_counters(r#"{"error":"The program is not running."}"#).unwrap_err().contains("not running"));
    }
    #[test]
    fn before_after_comparison_names_the_difference() {
        let prev = Past { game: "G".into(), avg_fps: Some(50.0), low1: Some(30.0), tweaks_on: vec!["game_mode".into()], ..Default::default() };
        let now = DeepReport { game: "G".into(), tweaks_on: vec!["game_mode".into(), "power_high".into()],
            frames: Some(FrameStats { avg_fps: 62.0, low1_fps: 45.0, ..Default::default() }), ..Default::default() };
        let t = compare(&prev, &now).unwrap();
        assert!(t.contains("50 -> 62") && t.contains("+24%") && t.contains("30 -> 45") && t.contains("power_high"), "{t}");
        let same = DeepReport { tweaks_on: vec!["game_mode".into()], frames: now.frames.clone(), ..Default::default() };
        assert!(compare(&prev, &same).unwrap().contains("comes from something else"));
        assert!(compare(&prev, &DeepReport::default()).is_none(), "no frame data, no comparison");
    }
    #[test]
    fn capture_history_round_trips() {
        let dir = std::env::temp_dir().join(format!("pitcrew-deep-{}", std::process::id()));
        let file = dir.join("c.json");
        let mut r = demo();
        save_capture(&file, &r);
        r.game = "Other".into();
        save_capture(&file, &r);
        let back = load_past(&file);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].game, "MapleStory");
        assert_eq!(back[0].avg_fps, Some(61.0));
        assert_eq!(back[0].tweaks_on, vec!["game_mode", "power_high"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_game_even_when_its_process_name_was_guessed_wrong() {
        let mut csv = String::from("Application,FrameTime\n");
        for _ in 0..40 { csv.push_str("dwm.exe,16.7\n"); }
        for _ in 0..10 { csv.push_str("MSEdge.exe,10\n"); }
        for i in 0..120 { csv.push_str(&format!("MapleStoryClient.exe,{}\n", 16 + i % 3)); }
        let csv = csv.as_str();
        // by name
        let by_name = parse_for_game(csv, "MapleStory").unwrap();
        assert_eq!(by_name.app, "MapleStoryClient.exe");
        // by most frames (name unknown), skipping the desktop compositor
        let by_count = parse_for_game(csv, "SomethingElse").unwrap();
        assert_eq!(by_count.app, "MapleStoryClient.exe");
    }
    #[test]
    fn idle_game_is_called_out_and_lost_events_are_explained() {
        let idle = Counters { samples: 30, gpu_pct: 3.0, gpu_pct_peak: 5.0, vram_mb: 100.0, main_thread_pct: 8.0, cores: 0.05, disk_busy_pct: 0.0, disk_queue: 0.0, pages_in_per_s: 0.0, free_ram_mb: 9000.0 };
        assert!(diagnose(Some(&idle), None).headline.contains("idle"));
        assert!(capture_failure("warning: 496890 ETW events were lost.").contains("lost trace events"));
    }
}
