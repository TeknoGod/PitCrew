//! Curated community fixes: things people found on GitHub / vendor notes / forums that Windows
//! itself never tells you about. Matched to hardware, but symptom-based, so we never claim a
//! machine "has" the problem. Add entries here as you find more.
use crate::model::SystemInfo;
use crate::rules::Confidence;

pub struct Fix {
    pub id: &'static str,
    pub title: &'static str,
    pub symptoms: &'static str,
    pub what: &'static str,
    pub risk: &'static str,
    pub undo: &'static str,
    pub confidence: Confidence,
    pub tweak: Option<&'static str>,
    pub sources: &'static [(&'static str, &'static str)],
    pub applies: fn(&SystemInfo) -> bool,
}

/// First number following `marker` in the lowercase name, e.g. ("rtx 4070", "rtx ") -> 4070.
fn num_after(name: &str, marker: &str) -> Option<u32> {
    let n = name.to_lowercase();
    let pos = n.find(marker)? + marker.len();
    let d: String = n[pos..].chars().take_while(|c| c.is_ascii_digit()).collect();
    d.parse().ok()
}

fn mpo_gpu(g: &str) -> bool {
    let n = g.to_lowercase();
    if n.contains("nvidia") || n.contains("geforce") {
        if let Some(x) = num_after(&n, "rtx ") { return (2000..6000).contains(&x); }
        if let Some(x) = num_after(&n, "gtx ") { return (1600..1700).contains(&x); }
    }
    if n.contains("radeon") || n.contains("amd") {
        if let Some(x) = num_after(&n, "rx ") { return (5000..10000).contains(&x); }
    }
    false
}

fn any_gpu(si: &SystemInfo, f: fn(&str) -> bool) -> bool { si.gpus.iter().any(|g| f(&g.name)) }
fn discrete_gpu(g: &str) -> bool {
    let n = g.to_lowercase();
    n.contains("nvidia") || n.contains("geforce") || n.contains("radeon rx") || n.contains("amd radeon(tm) rx")
}

pub const FIXES: &[Fix] = &[
    Fix {
        id: "mpo",
        title: "Multiplane Overlay (MPO) fix for flicker / stutter / driver crashes",
        symptoms: "screen flickering, stutter after alt-tabbing out of games, driver crashes or hangs with hardware-accelerated browsers or streaming, fullscreen stutter",
        what: "MPO is a Windows display feature that some NVIDIA RTX 20-50 / GTX 16 and AMD RX 5000-9000 setups reportedly have trouble with. Turning it off is a well-known workaround; NVIDIA has published its own way to do it. The community tool MPO-GPU-FIX automates this and several related toggles (HAGS, TDR, ULPS and more). Pitcrew includes just the MPO switch as a reversible tweak.",
        risk: "A few users report issues in some DX12 games with overlays disabled, so test for stability afterwards. Don't disable ULPS on Radeon RX 9000 cards if you use the bigger tool. Based on user reports, so results vary; if you have no symptoms there's nothing to fix.",
        undo: "Revert the tweak (or toggle the fix off in the original tool) and reboot.",
        confidence: Confidence::Medium,
        tweak: Some("mpo_off"),
        sources: &[("MPO-GPU-FIX releases (GitHub)", "https://github.com/RedDot-3ND7355/MPO-GPU-FIX/releases"),
                   ("MPO-GPU-FIX README", "https://github.com/RedDot-3ND7355/MPO-GPU-FIX")],
        applies: |si| any_gpu(si, mpo_gpu),
    },
    Fix {
        id: "hags",
        title: "Hardware-accelerated GPU scheduling (HAGS): try it on or off",
        symptoms: "game stutter or crashes that started after a driver or Windows update, or frame generation features that won't turn on",
        what: "HAGS lets the GPU manage its own memory scheduling. It helps some games and drivers and hurts others, so the only reliable method is to flip it, reboot and compare in your own games.",
        risk: "Low. Behaviour differs per game and driver version, so don't expect a guaranteed gain either way.",
        undo: "Flip the setting back: Settings > System > Display > Graphics > Default graphics settings > Hardware-accelerated GPU scheduling.",
        confidence: Confidence::Low,
        tweak: None,
        sources: &[("Microsoft: GPU scheduling announcement", "https://devblogs.microsoft.com/directx/hardware-accelerated-gpu-scheduling/")],
        applies: |si| any_gpu(si, discrete_gpu),
    },
    Fix {
        id: "memory_integrity",
        title: "Memory integrity (core isolation) can cost some gaming performance",
        symptoms: "lower frame rates than comparable PCs, especially on older CPUs",
        what: "Memory integrity uses virtualization to protect the kernel. On older CPUs that adds overhead; on recent CPUs it's usually small. Listed because it's a known cost, not because you should turn it off.",
        risk: "Turning it off lowers protection against kernel-level malware. Most people shouldn't. Some anti-cheats (Vanguard/Valorant, FACEIT) require it, so don't turn it off on a PC that plays those. If you do, do it only for a PC used purely for offline games.",
        undo: "Windows Security > Device security > Core isolation > Memory integrity > On.",
        confidence: Confidence::Low,
        tweak: None,
        sources: &[],
        applies: |si| si.is_win11() && crate::cpu::is_old_cpu(&si.cpu_name),
    },
];

pub fn relevant(si: &SystemInfo) -> Vec<&'static Fix> {
    FIXES.iter().filter(|f| (f.applies)(si)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Gpu;
    fn with_gpu(n: &str) -> SystemInfo { SystemInfo { gpus: vec![Gpu { name: n.into(), ..Default::default() }], ..Default::default() } }
    #[test]
    fn mpo_matching() {
        for g in ["NVIDIA GeForce RTX 4070", "NVIDIA GeForce RTX 2060", "NVIDIA GeForce GTX 1660 Super", "AMD Radeon RX 6700 XT", "AMD Radeon RX 9070"] {
            assert!(mpo_gpu(g), "{g}");
        }
        for g in ["NVIDIA GeForce GTX 1060 3GB", "Intel(R) UHD Graphics 630", "AMD Radeon RX 580", "NVIDIA GeForce GTX 1080 Ti"] {
            assert!(!mpo_gpu(g), "{g}");
        }
    }
    #[test]
    fn relevant_filters() {
        let ids = |si: &SystemInfo| relevant(si).iter().map(|f| f.id).collect::<Vec<_>>();
        assert!(ids(&with_gpu("NVIDIA GeForce RTX 3080")).contains(&"mpo"));
        assert!(!ids(&with_gpu("Intel(R) UHD Graphics 630")).contains(&"mpo"));
    }
    #[test]
    fn tweak_refs_resolve() {
        for f in FIXES { if let Some(t) = f.tweak { assert!(crate::tweaks::find(t).is_some()); } }
    }
}
