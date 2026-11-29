//! Live monitor: CPU, memory and GPU as they are right now, so you can see throttling or a maxed-out part while a game runs.
//! Honest limit: Windows doesn't expose CPU temperature to normal programs. Tools like HWiNFO get it by installing a
//! kernel driver, which Pitcrew deliberately does not do. NVIDIA GPUs report everything through nvidia-smi, which ships with the driver.
use std::collections::VecDeque;

pub const HISTORY: usize = 120;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuLive { pub name: String, pub util_pct: f32, pub temp_c: Option<f32>, pub clock_mhz: Option<f32>, pub power_w: Option<f32>, pub vram_used_mb: f32, pub vram_total_mb: f32, pub throttle: Vec<String> }

#[derive(Debug, Clone, Default)]
pub struct Live { pub cpu_pct: f32, pub ram_used_mb: f32, pub ram_total_mb: f32, pub cpu_temp_c: Option<f32>, pub gpu: Option<GpuLive> }

#[derive(Default)]
pub struct History { pub cpu: VecDeque<f32>, pub ram: VecDeque<f32>, pub gpu: VecDeque<f32> }

fn push(q: &mut VecDeque<f32>, v: f32) { if q.len() >= HISTORY { q.pop_front(); } q.push_back(v); }

impl History {
    pub fn add(&mut self, l: &Live) {
        push(&mut self.cpu, l.cpu_pct);
        push(&mut self.ram, if l.ram_total_mb > 0.0 { l.ram_used_mb / l.ram_total_mb * 100.0 } else { 0.0 });
        if let Some(g) = &l.gpu { push(&mut self.gpu, g.util_pct); }
    }
}

pub const NVIDIA_QUERY: &str = "name,utilization.gpu,temperature.gpu,clocks.gr,power.draw,memory.used,memory.total,clocks_throttle_reasons.active";

fn num(x: &str) -> Option<f32> { x.trim().trim_matches(|c| c == '[' || c == ']').parse::<f32>().ok() }

/// Reasons the GPU is holding its clocks down, from nvidia-smi's bitmask. Idle and app-clock bits are normal and ignored.
pub fn throttle_reasons(mask: u64) -> Vec<String> {
    let mut v = vec![];
    if mask & (0x20 | 0x40) != 0 { v.push("Thermal: the GPU is too hot and slowing down".to_string()); }
    if mask & (0x4 | 0x80) != 0 { v.push("Power limit: the GPU is hitting its power cap".to_string()); }
    if mask & 0x8 != 0 { v.push("Hardware slowdown: the GPU forced itself to slow down".to_string()); }
    v
}

pub fn parse_nvidia_smi(csv: &str) -> Option<GpuLive> {
    let line = csv.lines().find(|l| !l.trim().is_empty())?;
    let c: Vec<&str> = line.split(',').map(|x| x.trim()).collect();
    if c.len() < 7 { return None; }
    let mask = c.get(7).and_then(|m| u64::from_str_radix(m.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
    Some(GpuLive { name: c[0].to_string(), util_pct: num(c[1])?, temp_c: num(c[2]), clock_mhz: num(c[3]), power_w: num(c[4]), vram_used_mb: num(c[5]).unwrap_or(0.0), vram_total_mb: num(c[6]).unwrap_or(0.0), throttle: throttle_reasons(mask) })
}

/// Runs nvidia-smi if it exists. None on non-NVIDIA PCs, which is normal.
pub fn read_nvidia() -> Option<GpuLive> {
    let mut cmd = std::process::Command::new("nvidia-smi");
    cmd.arg(format!("--query-gpu={NVIDIA_QUERY}")).arg("--format=csv,noheader,nounits").stdin(std::process::Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    let out = cmd.output().ok()?;
    if !out.status.success() { return None; }
    parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout))
}

pub fn demo_live(step: usize) -> Live {
    let w = ((step as f32) / 6.0).sin();
    Live { cpu_pct: 58.0 + 22.0 * w, ram_used_mb: 5600.0, ram_total_mb: 8192.0, cpu_temp_c: None,
        gpu: Some(GpuLive { name: "NVIDIA GeForce GTX 1060 3GB".into(), util_pct: 94.0 + 4.0 * w, temp_c: Some(71.0), clock_mhz: Some(1708.0), power_w: Some(112.0), vram_used_mb: 2480.0, vram_total_mb: 3072.0, throttle: vec![] }) }
}

/// How much CPU time drivers spend handling hardware events (DPCs and interrupts). This is what LatencyMon
/// measures; Windows only reveals WHICH driver to kernel tracing tools, so Pitcrew reports the amount and the usual suspects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Latency { pub dpc_avg: f64, pub dpc_max: f64, pub int_avg: f64, pub int_max: f64, pub samples: usize }

pub const LATENCY_PS: &str = r##"
$out = @()
for ($i = 0; $i -lt 10; $i++) {
  $c = Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -Filter "Name='_Total'"
  if ($c) { $out += [pscustomobject]@{ d = [double]$c.PercentDPCTime; i = [double]$c.PercentInterruptTime } }
  Start-Sleep -Milliseconds 1000
}
ConvertTo-Json -InputObject @($out) -Compress
"##;

pub fn parse_latency(text: &str) -> Result<Latency, String> {
    let v = crate::scan::parse_output(text, "driver latency check")?;
    let arr = v.as_array().cloned().unwrap_or_default();
    let d: Vec<f64> = arr.iter().filter_map(|x| x.get("d").and_then(|y| y.as_f64())).collect();
    let i: Vec<f64> = arr.iter().filter_map(|x| x.get("i").and_then(|y| y.as_f64())).collect();
    if d.is_empty() { return Err("Windows returned no processor counters.".into()); }
    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let max = |v: &[f64]| v.iter().cloned().fold(0.0, f64::max);
    Ok(Latency { dpc_avg: avg(&d), dpc_max: max(&d), int_avg: avg(&i), int_max: max(&i), samples: d.len() })
}

pub fn check_latency(demo: bool) -> Result<Latency, String> {
    if demo { return Ok(Latency { dpc_avg: 0.4, dpc_max: 1.6, int_avg: 0.3, int_max: 0.9, samples: 10 }); }
    parse_latency(&crate::util::run_ps_env(LATENCY_PS, &[])?)
}

/// (is it a problem, explanation)
pub fn latency_verdict(l: &Latency) -> (bool, String) {
    let bad = l.dpc_avg >= 2.0 || l.dpc_max >= 8.0 || l.int_avg >= 2.0 || l.int_max >= 8.0;
    let nums = format!("Drivers used {:.1}% of the CPU on deferred work (peak {:.1}%) and {:.1}% on interrupts (peak {:.1}%).", l.dpc_avg, l.dpc_max, l.int_avg, l.int_max);
    if bad {
        (true, format!("{nums} Under about 1% is normal; this much can cause audio crackle and micro-stutter. The usual causes are Wi-Fi/network, audio, USB and graphics drivers: update them, try a network cable with Wi-Fi turned off, and unplug USB devices one at a time. Windows only shows which driver it is to kernel tracing tools such as LatencyMon."))
    } else {
        (false, format!("{nums} That's normal, so no driver is likely to be causing stutter."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latency_parses_and_judges() {
        let l = parse_latency(r#"[{"d":0.5,"i":0.2},{"d":9.1,"i":0.4}]"#).unwrap();
        assert_eq!(l.samples, 2); assert_eq!(l.dpc_max, 9.1);
        assert!(latency_verdict(&l).0);
        assert!(!latency_verdict(&check_latency(true).unwrap()).0);
    }
    #[test]
    fn parses_a_real_nvidia_smi_line() {
        let g = parse_nvidia_smi("NVIDIA GeForce GTX 1060 3GB, 97, 74, 1771, 118.40, 2511, 3072, 0x0000000000000004\n").unwrap();
        assert_eq!(g.util_pct, 97.0); assert_eq!(g.temp_c, Some(74.0)); assert_eq!(g.vram_total_mb, 3072.0);
        assert_eq!(g.throttle.len(), 1); assert!(g.throttle[0].starts_with("Power"));
    }
    #[test]
    fn na_fields_and_idle_bits_are_handled() {
        let g = parse_nvidia_smi("GPU, 3, [N/A], [N/A], [N/A], 300, 4096, 0x0000000000000001").unwrap();
        assert_eq!(g.temp_c, None); assert!(g.throttle.is_empty());
        assert!(parse_nvidia_smi("").is_none());
        assert!(parse_nvidia_smi("garbage").is_none());
    }
    #[test]
    fn thermal_bit_is_reported() { assert!(throttle_reasons(0x40)[0].starts_with("Thermal")); assert!(throttle_reasons(0x2).is_empty()); }
    #[test]
    fn history_is_bounded() {
        let mut h = History::default();
        for i in 0..1000 { h.add(&Live { cpu_pct: i as f32, ram_total_mb: 1.0, ..Default::default() }); }
        assert_eq!(h.cpu.len(), HISTORY); assert_eq!(*h.cpu.back().unwrap(), 999.0);
    }
}
