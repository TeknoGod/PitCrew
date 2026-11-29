use crate::cpu;
use crate::model::*;

/// Facts that go stale. Re-check these now and then (last verified 2026-11-29).
pub const WIN10_ESU_END: &str = "12 Oct 2027"; // consumer Extended Security Updates, per Microsoft
pub const WIN10_EOS: &str = "14 Oct 2025";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity { Info, Tip, Warn, Important }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confidence { High, Medium, Low }

#[derive(Clone, Debug)]
pub struct Rec {
    pub id: &'static str,
    pub severity: Severity,
    pub confidence: Confidence,
    pub title: String,
    pub detail: String,
    pub tradeoff: Option<String>,
    pub guide: Option<&'static str>,
    pub tweak: Option<&'static str>,
}

pub fn rec(id: &'static str, severity: Severity, confidence: Confidence, title: &str, detail: String) -> Rec {
    Rec { id, severity, confidence, title: title.into(), detail, tradeoff: None, guide: None, tweak: None }
}

pub fn evaluate(si: &SystemInfo) -> Vec<Rec> {
    let mut out = vec![];
    let old_cpu = cpu::is_old_cpu(&si.cpu_name);
    let low_ram = si.ram_gb > 0.0 && si.ram_gb <= 8.5;
    let hdd = si.sys_drive_media.eq_ignore_ascii_case("HDD");

    // --- Windows 10 vs 11 -------------------------------------------------
    if si.is_win11() {
        let mut why = vec![];
        if old_cpu { why.push(format!("an older CPU ({})", si.cpu_name)); }
        if low_ram { why.push(format!("only {:.0} GB of RAM", si.ram_gb.round())); }
        if hdd { why.push("Windows installed on a hard drive, not an SSD".to_string()); }
        if why.len() >= 2 {
            let mut r = rec("win10_lighter", Severity::Tip, Confidence::Medium,
                "Windows 10 would probably feel lighter on this PC",
                format!("This PC has {}. On constrained hardware like this, Windows 11 tends to use more RAM and background activity than Windows 10, which is where people see the difference. On modern hardware the two perform within a few percent of each other, so this only applies to weaker machines. I can't measure it on your PC; this is a pattern, not a benchmark.", why.join(" + ")));
            r.tradeoff = Some(format!(
                "Windows 10 left standard support on {WIN10_EOS}. Consumer Extended Security Updates run until {WIN10_ESU_END} (needs Windows 10 22H2 and enrolment); after that there are no security patches. Going back means a clean install, so back up first. Cheaper steps to try first: an SSD (if you have an HDD), more RAM, and trimming startup apps."));
            r.guide = Some("reinstall_win");
            out.push(r);
        }
        if old_cpu {
            let mut r = rec("win11_unsupported_cpu", Severity::Info, Confidence::High,
                "This CPU is below Windows 11's official requirements",
                format!("{} is older than what Microsoft officially supports for Windows 11 (Intel 8th gen / Ryzen 2000 and newer). It runs, but Microsoft doesn't promise updates for unsupported installs.", si.cpu_name));
            r.guide = Some("reinstall_win");
            out.push(r);
        }
    }
    if si.is_win10() {
        out.push(rec("win10_eol", Severity::Warn, Confidence::High,
            "Windows 10 no longer gets regular security updates",
            format!("Support ended {WIN10_EOS}. Free consumer Extended Security Updates run until {WIN10_ESU_END} if you enrol (Settings > Windows Update). After that, patches stop. Plan to move to Windows 11 or stay on ESU until then.")));
        if cpu::is_intel_hybrid(&si.cpu_name) {
            let mut r = rec("win11_hybrid", Severity::Tip, Confidence::Medium,
                "Your CPU is designed for Windows 11's scheduler",
                format!("{} mixes performance and efficiency cores. Windows 11 is built to place work on the right cores for these chips, so it is the better fit than Windows 10, and it keeps getting security updates.", si.cpu_name));
            r.tradeoff = Some("Gains vary by workload; many games show little difference. The security-update argument is the stronger one.".into());
            out.push(r);
        }
    }

    // --- Storage ------------------------------------------------------------
    if hdd {
        let mut r = rec("hdd_system", Severity::Important, Confidence::High,
            "Windows is on a hard drive; an SSD is the biggest upgrade available",
            "Boot, app launch and Windows Update times are dominated by drive speed. Moving Windows to even a cheap SATA SSD usually makes a bigger difference than any software tweak or OS change.".into());
        r.guide = Some("ssd");
        out.push(r);
    }
    if si.sys_size_gb > 0.0 {
        let pct = si.sys_free_gb / si.sys_size_gb * 100.0;
        if si.sys_free_gb < 20.0 || pct < 10.0 {
            let critical = si.sys_free_gb < 5.0 || (pct < 5.0 && si.sys_free_gb < 15.0);
            let mut r = rec("low_disk", if critical { Severity::Important } else { Severity::Warn }, Confidence::High,
                if critical { "System drive is almost completely full" } else { "System drive is nearly full" },
                format!("Only {:.0} GB ({:.0}%) free. Windows needs room for updates, the page file and temp files; a full drive slows everything down.", si.sys_free_gb, pct));
            r.tweak = Some("temp_clean");
            r.guide = Some("free_space");
            out.push(r);
        }
    }

    // A drive that is filling up but is not yet a problem: Windows Central suggests keeping the system drive well below full.
    if si.sys_size_gb > 0.0 {
        let pct_free = si.sys_free_gb / si.sys_size_gb * 100.0;
        if si.sys_free_gb >= 20.0 && (10.0..20.0).contains(&pct_free) {
            let mut r = rec("disk_filling", Severity::Tip, Confidence::Medium, "System drive is getting full",
                format!("{:.0}% free ({:.0} GB). Nothing is wrong yet, but SSDs and Windows both slow down as a drive fills. Worth tidying before it becomes a problem.", pct_free, si.sys_free_gb));
            r.guide = Some("free_space");
            out.push(r);
        }
    }

    // --- Two GPUs: the game may be running on the weak one -------------------------
    {
        let lower: Vec<String> = si.gpus.iter().map(|g| g.name.to_lowercase()).collect();
        let integrated = lower.iter().any(|n| n.contains("intel") || n.contains("radeon(tm) graphics") || n.contains("radeon graphics") || n.contains("vega"));
        let discrete = lower.iter().any(|n| n.contains("nvidia") || n.contains("geforce") || n.contains("radeon rx") || n.contains("rtx") || n.contains("gtx"));
        if integrated && discrete {
            let detail = if si.is_laptop {
                "This laptop has an integrated GPU and a dedicated one. A game that runs on the integrated chip is very slow for what the PC can do. Setting 'High performance' per game fixes it, and it's quick to check.".to_string()
            } else {
                "This PC has an integrated GPU and a graphics card. If the monitor cable is plugged into the motherboard, games run on the integrated chip. Plug it into the graphics card.".to_string()
            };
            let mut r = rec("two_gpus", Severity::Tip, Confidence::Medium, "Check that games use your dedicated GPU", detail);
            r.guide = Some("gpu_pref");
            out.push(r);
        }
    }

    // --- Memory ---------------------------------------------------------------
    if si.ram_gb > 0.0 && si.ram_gb < 7.5 {
        out.push(rec("ram_low", Severity::Warn, Confidence::High, "Very little RAM",
            format!("{:.1} GB is tight for current Windows plus a browser. More RAM would help more than most tweaks.", si.ram_gb)));
    } else if low_ram {
        out.push(rec("ram_8", Severity::Info, Confidence::Medium, "8 GB of RAM is the bare minimum today",
            "Fine for light use; browsers with many tabs plus a game or editing software will start swapping to disk. 16 GB is the comfortable level.".into()));
    }
    if si.ram_rated_mhz > 0 && si.ram_running_mhz > 0
        && (si.ram_running_mhz as f64) < si.ram_rated_mhz as f64 * 0.85 {
        let mut r = rec("xmp_off", Severity::Tip, Confidence::Medium, "Your RAM may be running below its rated speed",
            format!("Memory reports {} MHz running vs {} MHz rated. This usually means XMP/EXPO is switched off in the BIOS, so you're leaving free performance unused, mostly noticeable in games and on AMD Ryzen.", si.ram_running_mhz, si.ram_rated_mhz));
        r.tradeoff = Some("Needs a BIOS change. If the PC becomes unstable afterwards, turn it back off. Some prebuilt/OEM boards don't offer the option at all.".into());
        r.guide = Some("xmp");
        out.push(r);
    }

    // --- Startup / power --------------------------------------------------------
    if si.startup.len() >= 12 {
        let names: Vec<_> = si.startup.iter().take(6).map(|s| s.name.as_str()).collect();
        let mut r = rec("startup_many", Severity::Tip, Confidence::High, "Lots of programs launch at startup",
            format!("{} startup entries (e.g. {}). Each one adds boot time and background RAM/CPU use. Disabling ones you don't need immediately is safe and reversible.", si.startup.len(), names.join(", ")));
        r.guide = Some("startup");
        out.push(r);
    }
    if si.power_plan_guid == GUID_POWER_SAVER && !si.is_laptop {
        let mut r = rec("power_saver_desktop", Severity::Tip, Confidence::High, "Desktop is set to 'Power saver'",
            "Power saver caps CPU speed. On a desktop there's no battery to protect, so Balanced (or High performance) is better.".into());
        r.tweak = Some("power_high");
        r.guide = Some("power_plan");
        out.push(r);
    }

    // --- Drivers ------------------------------------------------------------------
    if si.gpus.iter().any(|g| g.name.to_lowercase().contains("basic display")) {
        out.push(rec("gpu_basic", Severity::Important, Confidence::High, "No real graphics driver installed",
            "Windows is using the generic 'Basic Display Adapter'. Games and even video playback will be slow until the proper driver is installed. See the Drivers tab.".into()));
    }
    if !si.problems.is_empty() {
        out.push(rec("device_problems", Severity::Warn, Confidence::High, "Windows reports devices with problems",
            format!("{} device(s) have errors in Device Manager. See the Drivers tab.", si.problems.len())));
    }
    if si.gpus.iter().any(|g| {
        let n = g.name.to_lowercase();
        (n.contains("nvidia") || n.contains("radeon")) && g.vram_mb > 0
    }) {
        let mut r = rec("refresh_rate", Severity::Info, Confidence::Medium, "Check your monitor is running at its full refresh rate",
            "A very common problem: a 120/144/165 Hz monitor stuck at 60 Hz after a driver reinstall or cable swap. Takes 30 seconds to check.".into());
        r.guide = Some("refresh_rate");
        out.push(r);
    }

    out.sort_by(|a, b| b.severity.cmp(&a.severity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{guides, scan, tweaks};

    fn modern_win11() -> SystemInfo {
        SystemInfo {
            os_build: 26100, cpu_name: "Intel(R) Core(TM) i7-13700K".into(), ram_gb: 31.8,
            ram_rated_mhz: 5600, ram_running_mhz: 5600, sys_drive_media: "SSD".into(),
            sys_size_gb: 1000.0, sys_free_gb: 400.0, power_plan_guid: GUID_BALANCED.into(), ..Default::default()
        }
    }
    fn ids(si: &SystemInfo) -> Vec<&'static str> { evaluate(si).iter().map(|r| r.id).collect() }

    #[test]
    fn old_pc_gets_downgrade_hint_with_tradeoff() {
        let si = scan::from_json(scan::DEMO_JSON).unwrap();
        let recs = evaluate(&si);
        let r = recs.iter().find(|r| r.id == "win10_lighter").expect("downgrade rec");
        assert!(r.tradeoff.as_ref().unwrap().contains(WIN10_ESU_END));
        assert!(recs.iter().any(|r| r.id == "hdd_system"));
        assert!(recs.iter().any(|r| r.id == "xmp_off"));
        assert!(recs.iter().any(|r| r.id == "startup_many"));
        assert!(recs[0].severity >= recs[recs.len() - 1].severity);
    }
    #[test]
    fn modern_pc_is_not_told_to_downgrade() {
        let v = ids(&modern_win11());
        assert!(!v.contains(&"win10_lighter"));
        assert!(v.is_empty(), "unexpected: {v:?}");
    }
    #[test]
    fn single_weak_factor_is_not_enough() {
        let mut si = modern_win11();
        si.ram_gb = 7.9; // only low RAM
        assert!(!ids(&si).contains(&"win10_lighter"));
    }
    #[test]
    fn win10_on_hybrid_cpu_suggests_win11() {
        let mut si = modern_win11();
        si.os_build = 19045;
        let v = ids(&si);
        assert!(v.contains(&"win11_hybrid") && v.contains(&"win10_eol"));
    }
    #[test]
    fn references_resolve() {
        let si = scan::from_json(scan::DEMO_JSON).unwrap();
        for r in evaluate(&si) {
            if let Some(g) = r.guide { assert!(guides::find(g).is_some(), "missing guide {g}"); }
            if let Some(t) = r.tweak { assert!(tweaks::find(t).is_some(), "missing tweak {t}"); }
        }
    }

    #[test]
    fn thirty_eight_gb_of_a_big_drive_is_only_a_warning() {
        let si = SystemInfo { sys_free_gb: 38.0, sys_size_gb: 931.0, ..Default::default() };
        // 38 GB is under the 20 GB / 10% "nearly full" bar only by percentage, and it must not be called critical.
        let r = evaluate(&si);
        assert!(r.iter().find(|x| x.id == "low_disk").map_or(true, |d| d.severity == Severity::Warn));
    }
    #[test]
    fn two_gb_free_is_important() {
        let si = SystemInfo { sys_free_gb: 2.0, sys_size_gb: 100.0, ..Default::default() };
        let r = evaluate(&si);
        let d = r.iter().find(|x| x.id == "low_disk").unwrap();
        assert_eq!(d.severity, Severity::Important);
    }

    #[test]
    fn two_gpus_gets_a_tip_but_one_gpu_does_not() {
        let g = |n: &str| Gpu { name: n.into(), ..Default::default() };
        let two = SystemInfo { gpus: vec![g("Intel(R) UHD Graphics 630"), g("NVIDIA GeForce GTX 1650")], is_laptop: true, ..Default::default() };
        assert!(evaluate(&two).iter().any(|r| r.id == "two_gpus"));
        let one = SystemInfo { gpus: vec![g("NVIDIA GeForce GTX 1060 3GB")], ..Default::default() };
        assert!(!evaluate(&one).iter().any(|r| r.id == "two_gpus"));
    }
    #[test]
    fn filling_drive_is_only_a_tip() {
        let si = SystemInfo { sys_free_gb: 60.0, sys_size_gb: 400.0, ..Default::default() };
        let r = evaluate(&si);
        assert!(r.iter().any(|x| x.id == "disk_filling" && x.severity == Severity::Tip));
        assert!(!r.iter().any(|x| x.id == "low_disk"));
    }
    #[test]
    fn every_guide_and_tweak_a_rule_points_to_exists() {
        let si = SystemInfo { gpus: vec![Gpu { name: "Intel UHD".into(), ..Default::default() }, Gpu { name: "NVIDIA RTX 3060".into(), ..Default::default() }],
            sys_free_gb: 60.0, sys_size_gb: 400.0, ram_gb: 4.0, ..Default::default() };
        for r in evaluate(&si) {
            if let Some(g) = r.guide { assert!(crate::guides::find(g).is_some(), "missing guide {g}"); }
            if let Some(t) = r.tweak { assert!(crate::tweaks::TWEAKS.iter().any(|x| x.id == t), "missing tweak {t}"); }
        }
    }
}
