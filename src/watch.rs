//! Automatic game watcher. While Pitcrew is open it notices when a game starts, measures how it loads (how long, how
//! hard it reads the disk, what else was busy), remembers each session, and tells you when loading is much slower
//! than your own usual. The measuring is native and light (no PowerShell), so it doesn't add to the lag it's looking for.
use crate::rules::{rec, Confidence, Rec, Severity};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const ACTIVE_READ_MBS: f64 = 3.0;   // disk reading above this counts as "loading"
const QUIET_GAP_S: f64 = 10.0;      // loading is over after this long without heavy reads
const LOAD_WINDOW_S: f64 = 300.0;   // only the first five minutes can be a load
const MIN_SESSION_S: f64 = 30.0;    // ignore short-lived helper processes
const BASELINE_SESSIONS: usize = 3; // sessions needed before "slower than usual" means anything
const MAX_PER_GAME: usize = 30;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub t: f64,             // seconds since the game started
    pub cores: f64,         // game CPU, 1.0 = one full core
    pub ram_mb: f64,
    pub read_mbs: f64,
    pub write_mbs: f64,
    pub free_ram_mb: f64,
    pub other_cores: f64,   // CPU used by everything except the game
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub name: String,
    pub path: String,
    pub start_unix: i64,
    pub duration_s: f64,
    pub load_secs: Option<f64>,
    pub load_read_mb: f64,
    pub avg_cores_load: f64,
    pub peak_ram_mb: f64,
    pub min_free_ram_mb: f64,
    pub other_cores_load: f64,
}

#[derive(Clone, Debug)]
pub enum Event {
    Started { name: String, path: String, pid: u32 },
    /// The game's real process turned out to be a different one (launcher hand-off); frame capture must follow it.
    Retarget { pid: u32 },
    Tick { name: String, sample: Sample },
    Ended { summary: Summary, verdict: Verdict },
}

#[derive(Clone, Debug, Default)]
pub struct Verdict {
    pub baseline_secs: Option<f64>,
    pub previous_sessions: usize,
    /// Day (unix seconds) of the most recent session that loaded normally, to anchor "what changed since".
    pub last_good_unix: Option<i64>,
    pub slower: bool,
    pub recs: Vec<Rec>,
}

// ---------- recognising a game ----------

const GAME_FOLDERS: &[&str] = &[
    "\\steamapps\\common\\", "\\epic games\\", "\\gog galaxy\\games\\", "\\gog games\\", "\\riot games\\", "\\xboxgames\\",
    "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\nexon\\library\\", "\\battle.net\\games\\", "\\rockstar games\\",
];
const HELPER_WORDS: &[&str] = &[
    "crash", "helper", "launcher", "setup", "redist", "vcredist", "dxsetup", "unins", "report", "webhelper", "overlay",
    "anticheat", "easyanticheat", "battleye", "beservice", "eac", "updater", "install", "cef", "subprocess", "bootstrap",
];

pub fn is_game_path(path: &str) -> bool {
    let p = path.to_lowercase().replace('/', "\\");
    GAME_FOLDERS.iter().any(|f| p.contains(f))
}

pub fn is_helper(exe_name: &str) -> bool {
    let n = exe_name.to_lowercase();
    HELPER_WORDS.iter().any(|w| n.contains(w))
}

pub fn matches_watchlist(exe_name: &str, extra: &[String]) -> bool {
    let n = exe_name.to_lowercase();
    extra.iter().any(|e| { let e = e.trim().to_lowercase(); e.len() >= 3 && n.contains(&e) })
}

// ---------- measuring a load ----------

/// Seconds until loading finished: the end of the first burst of heavy disk reading that is followed by a quiet gap.
pub fn load_phase(samples: &[Sample]) -> Option<f64> {
    let mut started = false;
    let mut last_active = 0.0;
    for s in samples.iter().filter(|s| s.t <= LOAD_WINDOW_S) {
        if s.read_mbs >= ACTIVE_READ_MBS { started = true; last_active = s.t; }
        else if started && s.t - last_active >= QUIET_GAP_S { break; }
    }
    if started { Some(last_active) } else { None }
}

pub fn summarize(name: &str, path: &str, start_unix: i64, samples: &[Sample]) -> Summary {
    let load = load_phase(samples);
    let in_load: Vec<&Sample> = samples.iter().filter(|s| load.map_or(false, |l| s.t <= l)).collect();
    let avg = |f: fn(&Sample) -> f64| if in_load.is_empty() { 0.0 } else { in_load.iter().map(|s| f(s)).sum::<f64>() / in_load.len() as f64 };
    // Read volume: each sample covers roughly the gap to the previous one.
    let mut prev_t = 0.0;
    let mut mb = 0.0;
    for s in &in_load { mb += s.read_mbs * (s.t - prev_t).max(0.0); prev_t = s.t; }
    Summary {
        name: name.into(), path: path.into(), start_unix,
        duration_s: samples.last().map_or(0.0, |s| s.t),
        load_secs: load,
        load_read_mb: mb,
        avg_cores_load: avg(|s| s.cores),
        peak_ram_mb: samples.iter().map(|s| s.ram_mb).fold(0.0, f64::max),
        min_free_ram_mb: samples.iter().map(|s| s.free_ram_mb).filter(|v| *v > 0.0).fold(f64::MAX, f64::min).min(1e9),
        other_cores_load: avg(|s| s.other_cores),
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// Compare this session with the same game's earlier ones.
pub fn judge(prev: &[Summary], now: &Summary) -> Verdict {
    use Confidence::*;
    use Severity::*;
    let mut v = Verdict { previous_sessions: prev.len(), ..Default::default() };
    let past: Vec<f64> = prev.iter().filter_map(|s| s.load_secs).collect();

    if let Some(load) = now.load_secs {
        if past.len() >= BASELINE_SESSIONS {
            let usual = median(past.clone());
            v.baseline_secs = Some(usual);
            if load > usual * 1.5 && load - usual >= 10.0 {
                v.slower = true;
                v.recs.push(rec("load_slower", Warn, High,
                    &format!("{} took {:.0} s to load. Your usual is about {:.0} s", now.name, load, usual),
                    "That is clearly slower than your own earlier sessions. Check the 'what changed since' list below for updates, driver installs or programs that arrived after the last normal session.".into()));
            } else {
                v.recs.push(rec("load_normal", Info, High, &format!("{} loaded in {:.0} s, in line with your usual {:.0} s", now.name, load, usual),
                    "Nothing unusual compared with your earlier sessions.".into()));
            }
            v.last_good_unix = prev.iter().rev()
                .find(|s| s.load_secs.map_or(false, |l| l <= usual * 1.25))
                .map(|s| s.start_unix);
        } else {
            v.recs.push(rec("load_baseline", Info, High, &format!("Recording how {} loads ({} of {} sessions so far)", now.name, past.len() + 1, BASELINE_SESSIONS),
                "After a few sessions Pitcrew knows your normal loading time and can tell you when it gets slower. It can't know how the game loaded before Pitcrew was watching.".into()));
        }
    } else {
        v.recs.push(rec("load_unmeasured", Info, Medium, &format!("Couldn't measure a loading phase for {}", now.name),
            "The game didn't read from the disk in a way that looks like a load (it may have been running for a while already, or kept everything in memory).".into()));
    }

    if now.min_free_ram_mb > 0.0 && now.min_free_ram_mb < 1024.0 {
        v.recs.push(rec("watch_ram", Warn, Medium, &format!("Free RAM dropped to {:.0} MB while {} ran", now.min_free_ram_mb, now.name),
            "When memory runs out Windows swaps to disk and the game stutters or loads slowly. Close big programs (browsers especially) before playing.".into()));
    }
    if now.other_cores_load >= 1.0 && now.load_secs.is_some() {
        let mut r = rec("watch_other_cpu", Warn, Medium, &format!("Other programs were using about {:.1} CPU cores while it loaded", now.other_cores_load),
            "Something besides the game was busy during the load. Windows Defender scanning game files, a launcher updating, or a sync client are the usual causes. Run the full check to see whether Defender is involved.".into());
        r.guide = Some("defender_exclusion");
        v.recs.push(r);
    }
    v
}

/// A believable slow session for `--demo` (the real watcher is not started in demo mode).
pub fn demo_session() -> (Summary, Verdict) {
    let day = 86400;
    let base = now_unix() - 10 * day;
    let prev: Vec<Summary> = (0..4).map(|i| Summary { name: "MapleStory".into(), start_unix: base + i * day, load_secs: Some(29.0 + i as f64), min_free_ram_mb: 4000.0, ..Default::default() }).collect();
    let now = Summary { name: "MapleStory".into(), path: "G:\\SteamLibrary\\steamapps\\common\\MapleStory".into(), start_unix: now_unix() - 600,
        duration_s: 2400.0, load_secs: Some(78.0), load_read_mb: 5200.0, avg_cores_load: 1.0, peak_ram_mb: 1400.0, min_free_ram_mb: 900.0, other_cores_load: 1.6 };
    let v = judge(&prev, &now);
    (now, v)
}

// ---------- saving what was seen ----------

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(if cfg!(windows) { "Pitcrew" } else { ".pitcrew" })
}

fn to_json(s: &Summary) -> Value {
    json!({"name": s.name, "path": s.path, "start": s.start_unix, "duration": s.duration_s, "load": s.load_secs, "load_read_mb": s.load_read_mb,
           "cores": s.avg_cores_load, "peak_ram": s.peak_ram_mb, "min_free": s.min_free_ram_mb, "other": s.other_cores_load})
}
fn num(v: &Value, k: &str) -> f64 { v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) }
fn from_json(v: &Value) -> Summary {
    Summary {
        name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
        path: v.get("path").and_then(|x| x.as_str()).unwrap_or("").into(),
        start_unix: v.get("start").and_then(|x| x.as_i64()).unwrap_or(0),
        duration_s: num(v, "duration"),
        load_secs: v.get("load").and_then(|x| x.as_f64()),
        load_read_mb: num(v, "load_read_mb"), avg_cores_load: num(v, "cores"), peak_ram_mb: num(v, "peak_ram"),
        min_free_ram_mb: num(v, "min_free"), other_cores_load: num(v, "other"),
    }
}

pub fn load_history(file: &std::path::Path) -> Vec<Summary> {
    std::fs::read_to_string(file).ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_array().map(|a| a.iter().map(from_json).collect()))
        .unwrap_or_default()
}

pub fn save_history(file: &std::path::Path, all: &[Summary]) {
    // Keep the newest sessions per game so the file stays small.
    let mut kept: Vec<Summary> = vec![];
    for s in all.iter().rev() {
        if kept.iter().filter(|k| k.name == s.name).count() < MAX_PER_GAME { kept.push(s.clone()); }
    }
    kept.reverse();
    if let Some(dir) = file.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::write(file, serde_json::to_string_pretty(&Value::Array(kept.iter().map(to_json).collect())).unwrap_or_default());
}

pub fn history_file() -> PathBuf { data_dir().join("sessions.json") }

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub auto_watch: bool, pub extra: Vec<String>, pub experimental: bool, pub presentmon: bool,
    /// What the person said they want from Pitcrew in the welcome screen: fps, stutter, loading, privacy, slow.
    pub goals: Vec<String>,
    /// How far tweaks may go: "safe", "balanced" or "all".
    pub level: String,
    pub onboarded: bool,
}
impl Default for Settings { fn default() -> Self { Settings { auto_watch: true, extra: vec![], experimental: false, presentmon: false, goals: vec![], level: "safe".into(), onboarded: false } } }

pub fn load_settings() -> Settings {
    let v = std::fs::read_to_string(data_dir().join("settings.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(v) = v else { return Settings::default() }; // no file yet: first launch, so `onboarded` stays false
    Settings {
        auto_watch: v.get("auto_watch").and_then(|x| x.as_bool()).unwrap_or(true),
        extra: v.get("extra").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default(),
        experimental: v.get("experimental").and_then(|x| x.as_bool()).unwrap_or(false),
        presentmon: v.get("presentmon").and_then(|x| x.as_bool()).unwrap_or(false),
        goals: v.get("goals").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default(),
        level: v.get("level").and_then(|x| x.as_str()).filter(|l| ["safe", "balanced", "all"].contains(l)).unwrap_or("safe").to_string(),
        // People who used Pitcrew before the welcome screen existed don't need it.
        onboarded: v.get("onboarded").and_then(|x| x.as_bool()).unwrap_or(true),
    }
}

pub fn save_settings(s: &Settings) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("settings.json"), json!({"auto_watch": s.auto_watch, "extra": s.extra, "experimental": s.experimental, "presentmon": s.presentmon, "goals": s.goals, "level": s.level, "onboarded": s.onboarded}).to_string());
}

// ---------- the background watcher ----------

pub struct Shared { pub enabled: AtomicBool, pub extra: Mutex<Vec<String>> }

fn now_unix() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

struct Active { pid: Pid, name: String, path: String, start_unix: i64, started: Instant, last: Instant, samples: Vec<Sample>, ticks: u32 }

/// A launcher or helper can match too. Switch to another process of the same game only when it holds clearly more memory.
pub fn should_switch(current_mem: u64, candidate_mem: u64) -> bool { candidate_mem >= 100 * 1_048_576 && candidate_mem >= current_mem.saturating_mul(2) }

fn find_game(sys: &mut System, extra: &[String]) -> Option<(Pid, String, String)> {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet).with_memory());
    let mut best: Option<(Pid, String, String, u64)> = None;
    for (pid, p) in sys.processes() {
        let Some(exe) = p.exe() else { continue };
        let path = exe.to_string_lossy().to_string();
        let name = p.name().to_string_lossy().to_string();
        let by_path = is_game_path(&path) && !is_helper(&name);
        if by_path || matches_watchlist(&name, extra) {
            let mem = p.memory();
            if best.as_ref().map_or(true, |b| mem > b.3) { best = Some((*pid, name.trim_end_matches(".exe").to_string(), path, mem)); }
        }
    }
    best.map(|(p, n, path, _)| (p, n, path))
}

/// During a session: is there another process of the same game (same folder, or on the watch list) that is clearly the real one?
fn better_process(sys: &mut System, cur: Pid, path: &str, extra: &[String]) -> Option<(Pid, String)> {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet).with_memory());
    let cur_mem = sys.process(cur).map(|p| p.memory()).unwrap_or(0);
    let dir = std::path::Path::new(path).parent().map(|d| d.to_path_buf());
    let mut best: Option<(Pid, String, u64)> = None;
    for (pid, p) in sys.processes() {
        if *pid == cur { continue; }
        let Some(exe) = p.exe() else { continue };
        let name = p.name().to_string_lossy().to_string();
        if is_helper(&name) { continue; }
        let same_family = exe.parent().map(|d| d.to_path_buf()) == dir || matches_watchlist(&name, extra);
        if same_family && should_switch(cur_mem, p.memory()) && best.as_ref().map_or(true, |b| p.memory() > b.2) {
            best = Some((*pid, exe.to_string_lossy().to_string(), p.memory()));
        }
    }
    best.map(|(p, path, _)| (p, path))
}

/// Most samples kept for one session. The loading phase (first 5 minutes) is always kept at full
/// resolution; once the buffer is full the later part is thinned by half, so memory stays bounded
/// however long a game runs.
pub const MAX_SAMPLES: usize = 4000;
const FULL_RES_S: f64 = 300.0;

pub fn push_bounded(v: &mut Vec<Sample>, s: Sample) {
    v.push(s);
    if v.len() > MAX_SAMPLES {
        let keep_from = v.iter().position(|x| x.t > FULL_RES_S).unwrap_or(v.len());
        let mut i = 0usize;
        let mut idx = 0usize;
        v.retain(|_| { let k = idx < keep_from || i % 2 == 0; if idx >= keep_from { i += 1; } idx += 1; k });
    }
}

/// Runs forever on its own thread. `emit` delivers events to the UI.
pub fn spawn(shared: Arc<Shared>, emit: Box<dyn Fn(Event) + Send>) {
    std::thread::spawn(move || {
        // Newer sysinfo can fail to initialise; without it the watcher simply stays off.
        let Ok(mut sys) = System::new() else { return };
        let mut cur: Option<Active> = None;
        loop {
            if !shared.enabled.load(Ordering::Relaxed) {
                if cur.take().is_some() { /* switched off mid-game: drop the session */ }
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            match cur.take() {
                None => {
                    let extra = shared.extra.lock().map(|e| e.clone()).unwrap_or_default();
                    if let Some((pid, name, path)) = find_game(&mut sys, &extra) {
                        emit(Event::Started { name: name.clone(), path: path.clone(), pid: pid.as_u32() });
                        let now = Instant::now();
                        cur = Some(Active { pid, name, path, start_unix: now_unix(), started: now, last: now, samples: vec![], ticks: 0 });
                        std::thread::sleep(Duration::from_secs(2));
                    } else {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
                Some(mut a) => {
                    let kind = ProcessRefreshKind::nothing().with_cpu().with_memory().with_disk_usage();
                    a.ticks += 1;
                    if a.ticks % 10 == 5 {
                        let extra = shared.extra.lock().map(|e| e.clone()).unwrap_or_default();
                        if let Some((pid, path)) = better_process(&mut sys, a.pid, &a.path, &extra) { a.pid = pid; a.path = path; emit(Event::Retarget { pid: pid.as_u32() }); }
                    }
                    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[a.pid]), true, kind);
                    sys.refresh_memory();
                    sys.refresh_cpu_usage();
                    match sys.process(a.pid) {
                        None => {
                            let secs = a.started.elapsed().as_secs_f64();
                            if secs >= MIN_SESSION_S && !a.samples.is_empty() {
                                let summary = summarize(&a.name, &a.path, a.start_unix, &a.samples);
                                let file = history_file();
                                let mut all = load_history(&file);
                                let prev: Vec<Summary> = all.iter().filter(|s| s.name == a.name).cloned().collect();
                                let verdict = judge(&prev, &summary);
                                all.push(summary.clone());
                                save_history(&file, &all);
                                emit(Event::Ended { summary, verdict });
                            } else {
                                emit(Event::Ended { summary: Summary { name: a.name.clone(), duration_s: secs, ..Default::default() }, verdict: Verdict::default() });
                            }
                            std::thread::sleep(Duration::from_secs(2));
                        }
                        Some(p) => {
                            let dt = a.last.elapsed().as_secs_f64().max(0.5);
                            a.last = Instant::now();
                            let d = p.disk_usage();
                            let game_cores = p.cpu_usage() as f64 / 100.0;
                            let total_cores = sys.global_cpu_usage() as f64 / 100.0 * sys.cpus().len().max(1) as f64;
                            let sample = Sample {
                                t: a.started.elapsed().as_secs_f64(),
                                cores: game_cores,
                                ram_mb: p.memory() as f64 / 1_048_576.0,
                                read_mbs: d.read_bytes as f64 / 1_048_576.0 / dt,
                                write_mbs: d.written_bytes as f64 / 1_048_576.0 / dt,
                                free_ram_mb: sys.available_memory() as f64 / 1_048_576.0,
                                other_cores: (total_cores - game_cores).max(0.0),
                            };
                            emit(Event::Tick { name: a.name.clone(), sample: sample.clone() });
                            push_bounded(&mut a.samples, sample);
                            cur = Some(a);
                            std::thread::sleep(Duration::from_secs(2));
                        }
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_buffer_stays_bounded_and_keeps_the_load_phase() {
        let mut v: Vec<Sample> = vec![];
        for i in 1..=200_000 { push_bounded(&mut v, Sample { t: i as f64 * 2.0, ..Default::default() }); }
        assert!(v.len() <= MAX_SAMPLES, "len {}", v.len());
        assert_eq!(v.iter().filter(|x| x.t <= 300.0).count(), 150);
        assert!(v.windows(2).all(|w| w[0].t < w[1].t));
    }


    fn s(t: f64, read: f64) -> Sample { Sample { t, read_mbs: read, cores: 1.0, ram_mb: 1000.0, free_ram_mb: 4000.0, ..Default::default() } }
    fn session(load: Option<f64>, start: i64) -> Summary { Summary { name: "G".into(), start_unix: start, load_secs: load, min_free_ram_mb: 4000.0, ..Default::default() } }

    #[test]
    fn recognises_games_not_helpers() {
        assert!(is_game_path(r"G:\SteamLibrary\steamapps\common\MapleStory\MapleStory.exe"));
        assert!(is_game_path(r"C:\Program Files\Epic Games\Fortnite\x.exe"));
        assert!(!is_game_path(r"C:\Windows\System32\notepad.exe"));
        assert!(!is_game_path(r"C:\Program Files\Mozilla Firefox\firefox.exe"));
        assert!(is_helper("UnityCrashHandler64.exe") && is_helper("EasyAntiCheat_EOS.exe") && is_helper("Launcher.exe"));
        assert!(!is_helper("MapleStory.exe"));
        assert!(matches_watchlist("MapleStory.exe", &["maple".into()]));
        assert!(!matches_watchlist("MapleStory.exe", &["ma".into()]), "too short to be a safe match");
    }
    #[test]
    fn finds_the_end_of_a_load() {
        // heavy reads for 40 s, then quiet gameplay with a small blip
        let mut v: Vec<Sample> = (1..=20).map(|i| s(i as f64 * 2.0, 40.0)).collect();
        v.extend((21..=40).map(|i| s(i as f64 * 2.0, 0.2)));
        assert_eq!(load_phase(&v), Some(40.0));
    }
    #[test]
    fn no_heavy_reads_means_no_load() {
        let v: Vec<Sample> = (1..=30).map(|i| s(i as f64 * 2.0, 0.5)).collect();
        assert_eq!(load_phase(&v), None);
    }
    #[test]
    fn later_streaming_is_not_the_load() {
        let mut v: Vec<Sample> = (1..=10).map(|i| s(i as f64 * 2.0, 30.0)).collect();
        v.extend((11..=30).map(|i| s(i as f64 * 2.0, 0.1)));
        v.push(s(200.0, 50.0)); // asset streaming much later, after a long quiet gap
        assert_eq!(load_phase(&v), Some(20.0));
    }
    #[test]
    fn summary_numbers() {
        let v: Vec<Sample> = (1..=10).map(|i| s(i as f64 * 2.0, 10.0)).collect();
        let sm = summarize("G", "p", 0, &v);
        assert_eq!(sm.load_secs, Some(20.0));
        assert!((sm.load_read_mb - 200.0).abs() < 1.0);
        assert_eq!(sm.peak_ram_mb, 1000.0);
    }
    #[test]
    fn needs_a_baseline_before_judging() {
        let v = judge(&[session(Some(30.0), 1), session(Some(31.0), 2)], &session(Some(90.0), 3));
        assert!(!v.slower && v.recs.iter().any(|r| r.id == "load_baseline"));
    }
    #[test]
    fn flags_a_clearly_slower_load_and_finds_last_good_day() {
        let prev = [session(Some(30.0), 100), session(Some(32.0), 200), session(Some(29.0), 300), session(Some(31.0), 400)];
        let v = judge(&prev, &session(Some(75.0), 500));
        assert!(v.slower, "{v:?}");
        assert_eq!(v.last_good_unix, Some(400));
        assert!((v.baseline_secs.unwrap() - 30.5).abs() < 0.01);
        assert!(v.recs.iter().any(|r| r.id == "load_slower"));
    }
    #[test]
    fn normal_variation_is_not_flagged() {
        let prev = [session(Some(30.0), 1), session(Some(32.0), 2), session(Some(29.0), 3)];
        assert!(!judge(&prev, &session(Some(38.0), 4)).slower);
        let tiny = [session(Some(4.0), 1), session(Some(4.0), 2), session(Some(4.0), 3)];
        assert!(!judge(&tiny, &session(Some(8.0), 4)).slower, "a 4 s difference is not worth a warning");
    }
    #[test]
    fn history_round_trips_and_is_capped() {
        let dir = std::env::temp_dir().join(format!("pitcrew-test-{}", std::process::id()));
        let file = dir.join("sessions.json");
        let all: Vec<Summary> = (0..40).map(|i| session(Some(i as f64), i)).collect();
        save_history(&file, &all);
        let back = load_history(&file);
        assert_eq!(back.len(), MAX_PER_GAME);
        assert_eq!(back.last().unwrap().start_unix, 39, "newest kept");
        assert_eq!(back[0].load_secs, Some(10.0));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn missing_history_is_empty() {
        assert!(load_history(std::path::Path::new("/definitely/not/here.json")).is_empty());
    }

    /// Real-process smoke test (Unix `sleep` stands in for a game). Run with: cargo test -- --ignored watcher_sees_a_real_process
    #[test]
    #[ignore]
    fn watcher_sees_a_real_process() {
        let home = std::env::temp_dir().join(format!("pitcrew-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        unsafe { std::env::set_var("HOME", &home); }
        let shared = Arc::new(Shared { enabled: AtomicBool::new(true), extra: Mutex::new(vec!["sleep".into()]) });
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(shared, Box::new(move |e| { let _ = tx.send(e); }));
        let mut child = std::process::Command::new("sleep").arg("38").spawn().unwrap();
        // Reap the child as soon as it exits; otherwise Linux keeps it listed as a zombie (Windows has no such thing).
        let reaper = std::thread::spawn(move || { let _ = child.wait(); });
        let (mut started, mut ticks, mut ended) = (false, 0, None);
        let deadline = Instant::now() + Duration::from_secs(70);
        while Instant::now() < deadline && ended.is_none() {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Event::Started { .. }) => started = true,
                Ok(Event::Tick { .. }) => ticks += 1,
                Ok(Event::Ended { summary, verdict }) => ended = Some((summary, verdict)),
                Ok(Event::Retarget { .. }) => {}
                Err(_) => {}
            }
        }
        let _ = reaper.join();
        let (summary, verdict) = ended.unwrap_or_else(|| panic!("session should have ended (started={started}, ticks={ticks})"));
        assert!(started && ticks >= 10, "started={started} ticks={ticks}");
        assert!(summary.duration_s >= 30.0, "{summary:?}");
        assert!(!verdict.recs.is_empty());
        assert_eq!(load_history(&home.join(".pitcrew").join("sessions.json")).len(), 1);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn switches_to_the_real_game_process_only_when_clearly_bigger() {
        let mb = 1_048_576u64;
        assert!(should_switch(40 * mb, 900 * mb), "a launcher stub vs the real client");
        assert!(!should_switch(800 * mb, 900 * mb), "similar sizes: stay put");
        assert!(!should_switch(0, 50 * mb), "tiny helper is never the game");
    }
}
