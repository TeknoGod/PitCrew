//! One live PresentMon process per game session, reading frame times as they happen. The overlay and auto-tune both
//! read from it, so there is never more than one trace running. No PowerShell involved: it starts in about a second.
use crate::deep::{frame_stats, FrameStats};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const MAX_FRAMES: usize = 30_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame { pub t: f64, pub ms: f64, pub cpu_ms: f64, pub gpu_ms: f64 }

pub struct Shared {
    pub frames: Mutex<VecDeque<Frame>>,
    pub alive: AtomicBool,
    pub error: Mutex<Option<String>>,
    pub t0: Instant,
    pub pid: u32,
}

impl Shared {
    pub fn now(&self) -> f64 { self.t0.elapsed().as_secs_f64() }
    pub fn window(&self, from: f64, to: f64) -> Vec<Frame> {
        self.frames.lock().map(|f| f.iter().filter(|x| x.t >= from && x.t <= to).copied().collect()).unwrap_or_default()
    }
    /// Stats over the last `secs` seconds.
    pub fn recent(&self, secs: f64) -> Option<FrameStats> { let n = self.now(); stats(&self.window(n - secs, n)) }
    /// Frames per second right now, from the last second's frame times (not from arrival times, which come in bursts).
    pub fn fps_now(&self) -> Option<f64> {
        let f = self.frames.lock().ok()?;
        let mut sum = 0.0; let mut n = 0;
        for x in f.iter().rev() { if sum >= 1000.0 { break; } sum += x.ms; n += 1; }
        if n < 3 || sum <= 0.0 { None } else { Some(n as f64 * 1000.0 / sum) }
    }
}

pub fn stats(frames: &[Frame]) -> Option<FrameStats> {
    let ms: Vec<f64> = frames.iter().map(|f| f.ms).collect();
    let c: Vec<f64> = frames.iter().map(|f| f.cpu_ms).filter(|x| x.is_finite()).collect();
    let g: Vec<f64> = frames.iter().map(|f| f.gpu_ms).filter(|x| x.is_finite()).collect();
    frame_stats(&ms, &c, &g)
}

/// Column positions in PresentMon's CSV header (1.x and 2.x names).
#[derive(Debug, PartialEq)]
pub struct Cols { pub ms: usize, pub cpu: Option<usize>, pub gpu: Option<usize> }

pub fn parse_header(line: &str) -> Option<Cols> {
    let h: Vec<String> = line.split(',').map(|x| x.trim().trim_matches('"').to_lowercase()).collect();
    let find = |names: &[&str]| h.iter().position(|x| names.contains(&x.as_str()));
    Some(Cols { ms: find(&["msbetweenpresents", "frametime"])?, cpu: find(&["mscpubusy", "cpubusy"]), gpu: find(&["msgpubusy", "gpubusy"]) })
}

pub fn parse_line(line: &str, c: &Cols, t: f64) -> Option<Frame> {
    let cells: Vec<&str> = line.split(',').collect();
    let num = |i: Option<usize>| i.and_then(|i| cells.get(i)).and_then(|x| x.trim().parse::<f64>().ok()).unwrap_or(f64::NAN);
    let ms = num(Some(c.ms));
    if !ms.is_finite() || ms <= 0.0 || ms > 5000.0 { return None; }
    Some(Frame { t, ms, cpu_ms: num(c.cpu), gpu_ms: num(c.gpu) })
}

pub struct Stream { pub shared: Arc<Shared>, child: Option<Child> }

impl Stream {
    pub fn start(pid: u32) -> Result<Stream, String> {
        let exe = crate::deep::ensure_presentmon()?;
        let mut cmd = Command::new(exe);
        cmd.args(["--process_id", &pid.to_string(), "--output_stdout", "--no_console_stats", "--session_name", "PitcrewLive", "--stop_existing_session", "--terminate_on_proc_exit"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
        let mut child = cmd.spawn().map_err(|e| format!("could not start PresentMon: {e}"))?;
        let shared = Arc::new(Shared { frames: Mutex::new(VecDeque::new()), alive: AtomicBool::new(true), error: Mutex::new(None), t0: Instant::now(), pid });
        if let Some(out) = child.stdout.take() {
            let s = shared.clone();
            std::thread::spawn(move || {
                let mut cols: Option<Cols> = None;
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    match &cols {
                        None => cols = parse_header(&line),
                        Some(c) => if let Some(f) = parse_line(&line, c, s.now()) {
                            if let Ok(mut q) = s.frames.lock() { if q.len() >= MAX_FRAMES { q.pop_front(); } q.push_back(f); }
                        },
                    }
                }
                s.alive.store(false, Ordering::Relaxed);
            });
        }
        if let Some(err) = child.stderr.take() {
            let s = shared.clone();
            std::thread::spawn(move || {
                let text: Vec<String> = BufReader::new(err).lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()).collect();
                if !text.is_empty() {
                    let all = text.join(" ");
                    let msg = if all.to_lowercase().contains("access") || all.to_lowercase().contains("administrator") || all.to_lowercase().contains("elevat") {
                        "Frame times need Pitcrew running as administrator.".to_string()
                    } else { all };
                    if let Ok(mut e) = s.error.lock() { *e = Some(msg); }
                }
            });
        }
        Ok(Stream { shared, child: Some(child) })
    }

    /// A fake stream for --demo and screenshots.
    pub fn demo() -> Stream {
        let shared = Arc::new(Shared { frames: Mutex::new(VecDeque::new()), alive: AtomicBool::new(true), error: Mutex::new(None), t0: Instant::now(), pid: 0 });
        let s = shared.clone();
        std::thread::spawn(move || {
            let mut i = 0u64;
            while s.alive.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let t = s.now();
                if let Ok(mut q) = s.frames.lock() {
                    for _ in 0..6 { i += 1; let ms = if i % 97 == 0 { 38.0 } else { 16.2 + (i % 5) as f64 * 0.3 };
                        if q.len() >= MAX_FRAMES { q.pop_front(); } q.push_back(Frame { t, ms, cpu_ms: 14.5, gpu_ms: 5.1 }); }
                }
            }
        });
        Stream { shared, child: None }
    }

    pub fn stop(&mut self) {
        self.shared.alive.store(false, Ordering::Relaxed);
        if let Some(mut c) = self.child.take() { let _ = c.kill(); let _ = c.wait(); }
    }
}

impl Drop for Stream { fn drop(&mut self) { self.stop(); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_presentmon_2_6_and_1_x_headers() {
        let h26 = "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,CPUStartTime,MsCPUBusy,MsCPUWait,MsGPULatency,MsGPUTime,MsGPUBusy,MsGPUWait,DisplayLatency,DisplayedTime,MsBetweenPresents";
        let c = parse_header(h26).unwrap();
        assert_eq!(c.ms, 17); assert_eq!(c.cpu, Some(9)); assert_eq!(c.gpu, Some(13));
        let f = parse_line("MapleStory.exe,1234,0x1,DXGI,0,0,0,Hardware: Legacy Flip,1.0,14.2,1.1,0.2,5.0,4.9,0.1,20,16.6,16.67", &c, 2.0).unwrap();
        assert_eq!(f.ms, 16.67); assert_eq!(f.cpu_ms, 14.2); assert_eq!(f.gpu_ms, 4.9);
        let c1 = parse_header("Application,ProcessID,MsBetweenPresents,MsInPresentAPI").unwrap();
        assert_eq!(c1.ms, 2); assert_eq!(c1.cpu, None);
        assert!(parse_header("no,useful,columns").is_none());
        assert!(parse_line("x,1,NA,1", &c1, 0.0).is_none());
    }
    #[test]
    fn fps_now_uses_frame_times_and_buffer_is_bounded() {
        let s = Shared { frames: Mutex::new(VecDeque::new()), alive: AtomicBool::new(true), error: Mutex::new(None), t0: Instant::now(), pid: 0 };
        { let mut q = s.frames.lock().unwrap(); for i in 0..200 { q.push_back(Frame { t: i as f64 / 60.0, ms: 1000.0 / 60.0, cpu_ms: f64::NAN, gpu_ms: f64::NAN }); } }
        let fps = s.fps_now().unwrap();
        assert!((fps - 60.0).abs() < 1.5, "{fps}");
        let w = s.window(1.0, 2.0);
        assert!(w.len() >= 59 && w.len() <= 61);
    }
}
