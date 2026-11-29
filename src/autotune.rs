//! Auto-tune: try one tweak at a time and keep it only if it clearly helps.
//!
//! Online games swing a lot (other players, mobs, effects), so one "before" and one "after" run can differ by 20%
//! on their own. Instead each tweak is tested in alternating rounds: off, on, on, off, off, on (ABBA order cancels
//! slow drift such as walking into a busier area). A tweak is kept only if it's better in EVERY round and the
//! median gain is real. Only tweaks marked `auto` (performance-only, instant, low risk) are ever tried here.
use crate::catalog::{self, Tw};
use crate::stream::{stats, Shared};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// (average FPS, 1% low FPS)
pub type Perf = (f64, f64);
pub const ROUNDS: usize = 3;

#[derive(Clone, Debug, Default)]
pub struct Step { pub id: String, pub name: String, pub rounds: Vec<(Perf, Perf)>, pub kept: Option<bool>, pub note: String }

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub game: String,
    pub phase: String,
    pub progress: f32,
    pub seconds_left: f64,
    pub baseline: Option<Perf>,
    pub capped: Option<f64>,
    pub plan: Vec<String>,
    pub steps: Vec<Step>,
    pub done: bool,
    pub error: Option<String>,
}

pub struct Tuner { pub status: Arc<Mutex<Status>>, pub cancel: Arc<AtomicBool> }

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() { return 0.0; }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// Median gain (average FPS, 1% low) over paired rounds, as fractions.
pub fn gains(rounds: &[(Perf, Perf)]) -> (f64, f64) {
    (median(rounds.iter().map(|(off, on)| on.0 / off.0 - 1.0).collect()), median(rounds.iter().map(|(off, on)| on.1 / off.1 - 1.0).collect()))
}

/// Decide from paired rounds of (off, on).
pub fn decide(rounds: &[(Perf, Perf)]) -> (bool, String) {
    if rounds.is_empty() { return (false, "No measurements.".into()); }
    let ga: Vec<f64> = rounds.iter().map(|(off, on)| on.0 / off.0 - 1.0).collect();
    let gl: Vec<f64> = rounds.iter().map(|(off, on)| on.1 / off.1 - 1.0).collect();
    let (ma, ml) = (median(ga.clone()), median(gl.clone()));
    let pct = |g: f64| format!("{:+.0}%", g * 100.0);
    let per = ga.iter().map(|g| pct(*g)).collect::<Vec<_>>().join(", ");
    if ma < -0.02 || ml < -0.04 {
        return (false, format!("Slower with it (average {}, 1% low {}; rounds {per}), so it was put back.", pct(ma), pct(ml)));
    }
    let all_a = ga.iter().all(|g| *g > 0.0);
    let all_l = gl.iter().all(|g| *g > 0.0);
    if (ma > 0.02 && all_a && ml > -0.02) || (ml > 0.05 && all_l && ma > -0.01) {
        return (true, format!("Faster in every round (average {}, 1% low {}; rounds {per}). Kept.", pct(ma), pct(ml)));
    }
    (false, format!("No consistent difference (average {}, 1% low {}; rounds {per}), so it was put back.", pct(ma), pct(ml)))
}

/// Is the game held at a frame cap (V-Sync or an in-game limit)? Then tweaks can't raise the average, only the lows.
pub fn cap_of(avg_fps: f64, low1: f64) -> Option<f64> {
    [30.0, 60.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 240.0].into_iter().find(|c| (avg_fps - c).abs() / c < 0.025 && low1 > 0.8 * c)
}

fn set(st: &Arc<Mutex<Status>>, f: impl FnOnce(&mut Status)) { if let Ok(mut s) = st.lock() { f(&mut s); } }

fn measure(src: &Shared, secs: f64, st: &Arc<Mutex<Status>>, cancel: &AtomicBool, label: &str) -> Result<Perf, String> {
    let start = src.now();
    set(st, |s| s.phase = label.to_string());
    loop {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
        if !src.alive.load(Ordering::Relaxed) { return Err("The game closed (or frame capture stopped).".into()); }
        let left = secs - (src.now() - start);
        set(st, |s| s.seconds_left = left.max(0.0));
        if left <= 0.0 { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    if secs >= 2.0 { std::thread::sleep(Duration::from_millis(600)); }
    let fr = stats(&src.window(start, start + secs)).ok_or("Too few frames were captured. Keep the game in the foreground and playing.")?;
    Ok((fr.avg_fps, fr.low1_fps))
}

/// The tweaks auto-tune would try for this game, in order (already-on ones removed by the caller).
pub fn candidates(game_dir: &str) -> Vec<Tw> {
    catalog::all().into_iter().filter(|t| t.auto && (!t.needs_game_dir || !game_dir.is_empty())).collect()
}

pub fn start(game: String, game_dir: String, src: Arc<Shared>, todo: Vec<Tw>, secs: f64, demo: bool) -> Tuner {
    let status = Arc::new(Mutex::new(Status { game: game.clone(), phase: "Starting".into(), plan: todo.iter().map(|t| t.name.clone()).collect(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (st, cx) = (status.clone(), cancel.clone());
    std::thread::spawn(move || {
        let r = run(&game, &game_dir, &src, todo, if demo { 0.7 } else { secs }, demo, &st, &cx);
        set(&st, |s| { s.done = true; s.seconds_left = 0.0; match r { Err(e) => { s.error = Some(e); s.phase = "Stopped".into(); } Ok(()) => { s.phase = "Done".into(); s.progress = 1.0; } } });
    });
    Tuner { status, cancel }
}

#[allow(clippy::too_many_arguments)]
fn run(game: &str, dir: &str, src: &Shared, todo: Vec<Tw>, secs: f64, demo: bool, st: &Arc<Mutex<Status>>, cancel: &AtomicBool) -> Result<(), String> {
    if todo.is_empty() { set(st, |s| s.phase = "Every auto-tunable tweak is already on.".into()); return Ok(()); }
    let pause = if demo { Duration::ZERO } else { Duration::from_secs(2) };
    let total = (todo.len() * ROUNDS * 2 + 1) as f32;
    let mut done = 0f32;
    std::thread::sleep(pause);
    let base = measure(src, secs, st, cancel, "Measuring how it runs now").map_err(|e| format!("{e} Nothing was changed."))?;
    done += 1.0;
    let cap = cap_of(base.0, base.1);
    set(st, |s| { s.baseline = Some(base); s.capped = cap; s.progress = done / total; });

    for (i, t) in todo.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled. Nothing is left changed by the test.".into()); }
        let mut step = Step { id: t.id.clone(), name: t.name.clone(), ..Default::default() };
        set(st, |s| s.steps.push(step.clone()));
        let fake = |on: bool, p: Perf, r: usize| if !demo || !on { p } else if i % 2 == 0 { (p.0 * 1.07, p.1 * 1.1) } else { (p.0 * if r == 1 { 1.08 } else { 0.99 }, p.1) };
        let mut is_on = false;
        let mut failed: Option<String> = None;
        for r in 0..ROUNDS {
            // ABBA: even rounds measure off then on, odd rounds on then off.
            let order = if r % 2 == 0 { [false, true] } else { [true, false] };
            let mut pair = ((0.0, 0.0), (0.0, 0.0));
            for want_on in order {
                if want_on != is_on {
                    let res = if demo { Ok(String::new()) } else if want_on { catalog::apply(t, dir) } else { catalog::revert(t) };
                    if let Err(e) = res { failed = Some(e); break; }
                    is_on = want_on;
                    std::thread::sleep(pause);
                }
                let label = format!("{}: round {} of {ROUNDS}, {}", t.name, r + 1, if want_on { "with it" } else { "without it" });
                let p = match measure(src, secs, st, cancel, &label) {
                    Ok(p) => fake(want_on, p, r),
                    Err(e) => { if is_on && !demo { let _ = catalog::revert(t); } return Err(format!("{e} The tweak being tested ({}) was put back.", t.name)); }
                };
                if want_on { pair.1 = p } else { pair.0 = p }
                done += 1.0;
                set(st, |s| s.progress = done / total);
            }
            if failed.is_some() { break; }
            step.rounds.push(pair);
            set(st, |s| if let Some(x) = s.steps.last_mut() { *x = step.clone(); });
        }
        if let Some(e) = failed {
            if is_on && !demo { let _ = catalog::revert(t); }
            step.kept = Some(false);
            step.note = format!("Couldn't apply: {e}");
        } else {
            let (keep, note) = decide(&step.rounds);
            let fix = if keep && !is_on && !demo { catalog::apply(t, dir).err() } else if !keep && is_on && !demo { catalog::revert(t).err() } else { None };
            step.kept = Some(keep);
            step.note = match fix { Some(e) => format!("{note} (Setting it back failed: {e})"), None => note };
        }
        done = ((i + 1) * ROUNDS * 2 + 1) as f32;
        set(st, |s| { if let Some(x) = s.steps.last_mut() { *x = step.clone(); } s.progress = done / total; });
    }
    if !demo { save_result(game, st); }
    Ok(())
}

pub fn results_file() -> std::path::PathBuf { crate::watch::data_dir().join("autotune.json") }

/// Measured gains per tweak: id -> (average gain, 1% low gain, game). Newest game result wins.
pub fn measured() -> std::collections::HashMap<String, (f64, f64, String)> {
    let v: serde_json::Value = std::fs::read_to_string(results_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut games: Vec<(&String, &serde_json::Value)> = v.as_object().map(|m| m.iter().collect()).unwrap_or_default();
    games.sort_by_key(|(_, g)| g.get("when").and_then(|w| w.as_u64()).unwrap_or(0));
    let mut out = std::collections::HashMap::new();
    for (game, g) in games { if let Some(m) = g.get("gains").and_then(|x| x.as_object()) { for (id, ab) in m {
        let a = ab.get(0).and_then(|x| x.as_f64()).unwrap_or(0.0); let l = ab.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0);
        out.insert(id.clone(), (a, l, game.clone())); } } }
    out
}

fn save_result(game: &str, st: &Arc<Mutex<Status>>) {
    let Ok(s) = st.lock() else { return };
    let file = results_file();
    let mut all: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut gains_map = all.get(game).and_then(|g| g.get("gains")).and_then(|g| g.as_object()).cloned().unwrap_or_default();
    for st in s.steps.iter().filter(|x| x.rounds.len() == ROUNDS) { let (a, l) = gains(&st.rounds); gains_map.insert(st.id.clone(), serde_json::json!([a, l])); }
    all.insert(game.to_string(), serde_json::json!({
        "when": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "baseline": s.baseline.map(|b| vec![b.0, b.1]),
        "kept": s.steps.iter().filter(|x| x.kept == Some(true)).map(|x| x.id.clone()).collect::<Vec<_>>(),
        "gains": gains_map,
    }));
    if let Some(d) = file.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(file, serde_json::to_string_pretty(&serde_json::Value::Object(all)).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(off: f64, on: f64) -> (Perf, Perf) { ((off, off * 0.6), (on, on * 0.6)) }
    #[test]
    fn keeps_only_wins_that_show_up_every_round() {
        assert!(decide(&[r(60.0, 65.0), r(52.0, 56.0), r(70.0, 75.0)]).0, "+7% in every round, despite a 30% swing between rounds");
        assert!(!decide(&[r(60.0, 80.0), r(60.0, 59.0), r(60.0, 58.0)]).0, "one lucky round is not a win");
        assert!(!decide(&[r(60.0, 61.0), r(60.0, 60.5), r(60.0, 60.8)]).0, "+1% is noise");
        let (keep, note) = decide(&[r(60.0, 55.0), r(60.0, 56.0), r(60.0, 57.0)]);
        assert!(!keep && note.starts_with("Slower"));
    }
    #[test]
    fn detects_frame_caps() {
        assert_eq!(cap_of(59.8, 57.0), Some(60.0));
        assert_eq!(cap_of(143.0, 130.0), Some(144.0));
        assert_eq!(cap_of(87.0, 50.0), None);
        assert_eq!(cap_of(60.0, 30.0), None, "average at 60 but lows far below: not held by a cap");
    }
    #[test]
    fn demo_run_completes_and_keeps_some() {
        let s = crate::stream::Stream::demo();
        std::thread::sleep(Duration::from_millis(800));
        let todo: Vec<Tw> = candidates("").into_iter().take(2).collect();
        let t = start("MapleStory".into(), String::new(), s.shared.clone(), todo, 1.0, true);
        for _ in 0..300 { if t.status.lock().unwrap().done { break; } std::thread::sleep(Duration::from_millis(100)); }
        let st = t.status.lock().unwrap();
        assert!(st.done && st.error.is_none(), "{:?}", st.error);
        assert_eq!(st.steps.len(), 2);
        assert!(st.steps.iter().all(|x| x.rounds.len() == ROUNDS));
        assert!(st.steps.iter().any(|x| x.kept == Some(true)));
    }
}
