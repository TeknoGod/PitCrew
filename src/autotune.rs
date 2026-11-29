//! Auto-tune: measure the game, try one tweak at a time, keep it only if frame rate or 1% lows clearly improve,
//! otherwise put it back. Only tweaks marked `auto` (performance-only, instant, low risk) are ever tried here.
use crate::catalog::{self, Tw};
use crate::stream::{stats, Shared};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// (average FPS, 1% low FPS)
pub type Perf = (f64, f64);

#[derive(Clone, Debug, Default)]
pub struct Step { pub id: String, pub name: String, pub before: Option<Perf>, pub after: Option<Perf>, pub kept: Option<bool>, pub note: String }

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub game: String,
    pub phase: String,
    pub progress: f32,
    pub seconds_left: f64,
    pub baseline: Option<Perf>,
    pub noise_pct: Option<f64>,
    pub steps: Vec<Step>,
    pub done: bool,
    pub error: Option<String>,
}

pub struct Tuner { pub status: Arc<Mutex<Status>>, pub cancel: Arc<AtomicBool> }

/// How much better a result must be to count, given how much two identical runs differed.
pub fn margin(noise: f64) -> f64 { (2.0 * noise).max(0.03) }

/// Noise between two baseline runs, as a fraction.
pub fn noise(a: Perf, b: Perf) -> f64 {
    let rel = |x: f64, y: f64| if x + y > 0.0 { (x - y).abs() / ((x + y) / 2.0) } else { 1.0 };
    rel(a.0, b.0).max(rel(a.1, b.1))
}

/// Keep a tweak only if average FPS or the 1% low improved beyond the noise, and neither got worse beyond it.
pub fn decide(base: Perf, after: Perf, noise: f64) -> (bool, String) {
    let m = margin(noise);
    let ga = after.0 / base.0 - 1.0;
    let gl = after.1 / base.1 - 1.0;
    let pct = |g: f64| format!("{:+.0}%", g * 100.0);
    if ga < -m || gl < -m { return (false, format!("Worse (average {}, 1% low {}), so it was put back.", pct(ga), pct(gl))); }
    if ga > m || gl > m { return (true, format!("Better (average {}, 1% low {}). Kept.", pct(ga), pct(gl))); }
    (false, format!("No real difference (average {}, 1% low {}; anything under {:.0}% is noise), so it was put back.", pct(ga), pct(gl), m * 100.0))
}

fn set(st: &Arc<Mutex<Status>>, f: impl FnOnce(&mut Status)) { if let Ok(mut s) = st.lock() { f(&mut s); } }

/// Wait `secs` while counting down, then return stats for that window. None if cancelled or too few frames.
fn measure(src: &Shared, secs: f64, st: &Arc<Mutex<Status>>, cancel: &AtomicBool, label: &str) -> Result<Perf, String> {
    let start = src.now();
    set(st, |s| s.phase = label.to_string());
    loop {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
        if !src.alive.load(Ordering::Relaxed) { return Err("The game closed (or frame capture stopped) during the measurement.".into()); }
        let left = secs - (src.now() - start);
        set(st, |s| s.seconds_left = left.max(0.0));
        if left <= 0.0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(600)); // let buffered frames arrive
    let fr = stats(&src.window(start, start + secs)).ok_or("Not enough frames were captured. Keep the game in the foreground and playing during each measurement.")?;
    Ok((fr.avg_fps, fr.low1_fps))
}

pub fn start(game: String, game_dir: String, src: Arc<Shared>, candidates: Vec<Tw>, secs: f64, demo: bool) -> Tuner {
    let status = Arc::new(Mutex::new(Status { game: game.clone(), phase: "Starting".into(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (st, cx) = (status.clone(), cancel.clone());
    std::thread::spawn(move || {
        let result = run(&game, &game_dir, &src, candidates, if demo { 2.0 } else { secs }, demo, &st, &cx);
        set(&st, |s| { s.done = true; s.seconds_left = 0.0; if let Err(e) = result { s.error = Some(e); s.phase = "Stopped".into(); } else { s.phase = "Done".into(); s.progress = 1.0; } });
    });
    Tuner { status, cancel }
}

#[allow(clippy::too_many_arguments)]
fn run(game: &str, game_dir: &str, src: &Shared, candidates: Vec<Tw>, secs: f64, demo: bool, st: &Arc<Mutex<Status>>, cancel: &AtomicBool) -> Result<(), String> {
    set(st, |s| s.phase = "Checking which tweaks are already on".into());
    let already = if demo { vec!["power_high".to_string()] } else { catalog::check_all(&candidates, game_dir) };
    let todo: Vec<Tw> = candidates.into_iter().filter(|t| t.auto && !already.contains(&t.id)).collect();
    if todo.is_empty() { set(st, |s| s.phase = "Every auto-tunable tweak is already on.".into()); return Ok(()); }
    let total = (todo.len() + 2) as f32;
    std::thread::sleep(Duration::from_secs(if demo { 0 } else { 3 }));
    let a = measure(src, secs, st, cancel, "Measuring your normal performance (1 of 2)")?;
    set(st, |s| s.progress = 1.0 / total);
    let b = measure(src, secs, st, cancel, "Measuring your normal performance (2 of 2)")?;
    let n = noise(a, b);
    let mut base = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    set(st, |s| { s.progress = 2.0 / total; s.baseline = Some(base); s.noise_pct = Some(n * 100.0); });
    if n > 0.10 && !demo {
        return Err(format!("Two identical measurements differed by {:.0}%, so a tweak's effect couldn't be told apart from normal variation. Stand still in one spot (or use the game's benchmark) and try again.", n * 100.0));
    }
    for (i, t) in todo.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
        let mut step = Step { id: t.id.clone(), name: t.name.clone(), before: Some(base), ..Default::default() };
        set(st, |s| { s.phase = format!("Trying: {}", t.name); s.steps.push(step.clone()); });
        let applied = if demo { Ok(String::new()) } else { catalog::apply(t, game_dir) };
        if let Err(e) = applied {
            step.note = format!("Couldn't apply: {e}");
            step.kept = Some(false);
            set(st, |s| { if let Some(x) = s.steps.last_mut() { *x = step.clone(); } s.progress = (i + 3) as f32 / total; });
            continue;
        }
        std::thread::sleep(Duration::from_secs(if demo { 0 } else { 3 }));
        let after = match measure(src, secs, st, cancel, &format!("Measuring with: {}", t.name)) {
            Ok(p) => if demo { (p.0 * if i % 2 == 0 { 1.06 } else { 1.0 }, p.1 * if i % 2 == 0 { 1.09 } else { 0.99 }) } else { p },
            Err(e) => { if !demo { let _ = catalog::revert(t); } return Err(format!("{e} The tweak being tested ({}) was put back.", t.name)); }
        };
        let (keep, note) = decide(base, after, n);
        if !keep && !demo { if let Err(e) = catalog::revert(t) { step.note = format!("{note} Reverting failed: {e}"); } }
        if keep { base = after; }
        step.after = Some(after);
        step.kept = Some(keep);
        if step.note.is_empty() { step.note = note; }
        set(st, |s| { if let Some(x) = s.steps.last_mut() { *x = step.clone(); } s.progress = (i + 3) as f32 / total; });
    }
    if !demo { save_result(game, st); }
    Ok(())
}

fn save_result(game: &str, st: &Arc<Mutex<Status>>) {
    let Ok(s) = st.lock() else { return };
    let file = crate::watch::data_dir().join("autotune.json");
    let mut all: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    all.insert(game.to_string(), serde_json::json!({
        "when": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "baseline": s.baseline.map(|b| vec![b.0, b.1]),
        "kept": s.steps.iter().filter(|x| x.kept == Some(true)).map(|x| x.id.clone()).collect::<Vec<_>>(),
    }));
    if let Some(d) = file.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(file, serde_json::to_string_pretty(&serde_json::Value::Object(all)).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_only_clear_wins() {
        assert!(decide((60.0, 40.0), (66.0, 44.0), 0.01).0, "+10% is a win");
        assert!(!decide((60.0, 40.0), (61.0, 40.5), 0.01).0, "+2% is noise");
        assert!(!decide((60.0, 40.0), (70.0, 30.0), 0.01).0, "higher average but much worse lows is not a win");
        assert!(!decide((60.0, 40.0), (64.0, 42.0), 0.04).0, "+7% is inside 2x a 4% noise");
    }
    #[test]
    fn noise_is_the_bigger_of_avg_and_low_spread() {
        assert!((noise((60.0, 40.0), (60.0, 44.0)) - 0.0952).abs() < 0.001);
        assert_eq!(margin(0.0), 0.03);
    }
    #[test]
    fn demo_run_completes_and_keeps_some() {
        let s = crate::stream::Stream::demo();
        std::thread::sleep(Duration::from_millis(300));
        let cands: Vec<Tw> = catalog::all().into_iter().filter(|t| t.auto).take(3).collect();
        let t = start("MapleStory".into(), String::new(), s.shared.clone(), cands, 1.0, true);
        for _ in 0..200 { if t.status.lock().unwrap().done { break; } std::thread::sleep(Duration::from_millis(100)); }
        let st = t.status.lock().unwrap();
        assert!(st.done && st.error.is_none(), "{:?}", st.error);
        assert!(st.steps.iter().any(|x| x.kept == Some(true)));
    }
}
