//! Tools picked for THIS PC: official vendor utilities and well-known community tools that actually do something,
//! chosen from the detected hardware and from what the health checks found. No "driver updater" junk.
use crate::community;
use crate::drivers::vendor_of;
use crate::health::Health;
use crate::model::SystemInfo;

pub struct Tool {
    pub name: &'static str,
    pub what: &'static str,
    pub why: String,
    pub url: &'static str,
    pub winget: Option<(&'static str, &'static str)>, // (package id, label), must also be in install::ALLOWED_WINGET
    pub community: bool,
}

fn t(name: &'static str, what: &'static str, why: String, url: &'static str) -> Tool {
    Tool { name, what, why, url, winget: None, community: false }
}

pub fn recommend(si: &SystemInfo, h: Option<&Health>) -> Vec<Tool> {
    let mut out: Vec<Tool> = vec![];
    let gpu_vendors: Vec<&str> = si.gpus.iter().map(|g| vendor_of(&g.name)).collect();
    let has = |v: &str| gpu_vendors.contains(&v);
    let cpu = si.cpu_name.to_lowercase();
    let gpu_names = si.gpus.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(" / ");

    // Health problems first: these are the ones that matter.
    if let Some(h) = h {
        if h.whea > 0 || h.bugchecks > 0 || h.unexpected_shutdowns >= 2 {
            out.push(t("Windows Memory Diagnostic", "Built into Windows. Restarts the PC and tests the RAM for errors.",
                "Your event log shows hardware errors, blue screens or unexpected shutdowns, and bad or unstable RAM is the cheapest thing to rule out.".into(), "mdsched.exe"));
        }
        if h.disk_errors > 0 || h.disks.iter().any(|d| d.read_errors.map_or(false, |e| e > 0.0)) {
            let mut x = t("CrystalDiskInfo", "Shows each drive's health status, temperature and error counters.",
                "Windows logged disk errors or your drive reports read errors. This shows whether the drive itself is failing.".into(), "https://crystalmark.info/en/software/crystaldiskinfo/");
            x.winget = Some(("CrystalDewWorld.CrystalDiskInfo", "CrystalDiskInfo"));
            out.push(x);
        }
    }

    // GPU
    if has("NVIDIA") {
        let mut x = t("NVIDIA App", "NVIDIA's own app: driver updates, game-optimised settings, performance overlay.",
            format!("You have {gpu_names}. This is the official way to get the right driver for it."), "https://www.nvidia.com/en-us/software/nvidia-app/");
        x.winget = Some(("Nvidia.NvidiaApp", "NVIDIA App"));
        out.push(x);
        out.push(t("Display Driver Uninstaller (DDU)", "Community tool that completely removes graphics drivers before a clean reinstall.",
            "The proper fix when a GPU driver update made things worse or games crash after switching driver versions. Run it in Safe Mode, then install the driver fresh.".into(),
            "https://www.wagnardsoft.com/display-driver-uninstaller-ddu"));
    }
    if has("AMD") {
        out.push(t("AMD Software: Adrenalin Edition", "AMD's graphics driver and control panel.",
            format!("You have {gpu_names}. Get it from AMD, not from a third-party updater."), "https://www.amd.com/en/support/download/drivers.html"));
        out.push(t("Display Driver Uninstaller (DDU)", "Community tool that completely removes graphics drivers before a clean reinstall.",
            "Use it when a driver update caused problems, then install the driver fresh.".into(), "https://www.wagnardsoft.com/display-driver-uninstaller-ddu"));
    }
    if has("Intel") {
        let mut x = t("Intel Driver & Support Assistant", "Intel's official tool: finds and installs the right Intel graphics and chipset drivers.",
            "Your PC uses Intel graphics, and this picks the correct driver for it.".into(), "https://www.intel.com/content/www/us/en/support/detect.html");
        x.winget = Some(("Intel.IntelDriverAndSupportAssistant", "Intel Driver & Support Assistant"));
        out.push(x);
    }
    if si.gpus.iter().any(|g| matches!(vendor_of(&g.name), "NVIDIA" | "AMD")) {
        let mut x = t("MSI Afterburner", "Shows GPU temperature, clocks and usage in-game; can set a fan curve or undervolt.",
            "Lets you see whether your graphics card is overheating or throttling while you play, which is the first thing to rule out for stutter.".into(), "https://www.msi.com/Landing/afterburner/graphics-cards");
        x.winget = Some(("Guru3D.Afterburner", "MSI Afterburner"));
        out.push(x);
    }
    if community::relevant(si).iter().any(|f| f.id == "mpo") {
        let mut x = t("MPO-GPU-FIX (community)", "Community tool that turns off Multiplane Overlay and related settings.",
            format!("{gpu_names} is in the range of cards people report MPO problems on. Only try it if you have flicker, alt-tab stutter or driver crashes. Pitcrew's own MPO tweak does the main part reversibly."), "https://github.com/RedDot-3ND7355/MPO-GPU-FIX/releases");
        x.community = true;
        out.push(x);
    }

    // CPU / platform
    if cpu.contains("ryzen") || cpu.contains("amd") {
        out.push(t("AMD chipset drivers", "AMD's chipset package for Ryzen systems, including its power plans.",
            format!("You have a {}. Up-to-date chipset drivers matter more on Ryzen than on most CPUs.", si.cpu_name), "https://www.amd.com/en/support/download/drivers.html"));
    }

    // Storage
    for d in &si.disks {
        let n = d.name.to_lowercase();
        let (name, what, url): (&'static str, &'static str, &'static str) =
            if n.contains("samsung") { ("Samsung Magician", "Samsung's SSD tool: health, firmware updates and speed checks.", "https://semiconductor.samsung.com/consumer-storage/magician/") }
            else if n.contains("wd") || n.contains("western digital") { ("WD Dashboard", "Western Digital's drive tool: health and firmware updates.", "https://support.wdc.com/downloads.aspx?p=279") }
            else if n.contains("crucial") { ("Crucial Storage Executive", "Crucial's SSD tool: health and firmware updates.", "https://www.crucial.com/support/storage-executive") }
            else if n.contains("kingston") { ("Kingston SSD Manager", "Kingston's SSD tool: health and firmware updates.", "https://www.kingston.com/en/support/technical/ssdmanager") }
            else if n.starts_with("st") && n.chars().nth(2).map_or(false, |c| c.is_ascii_digit()) { ("SeaTools", "Seagate's drive diagnostic.", "https://www.seagate.com/support/downloads/seatools/") }
            else { continue };
        if !out.iter().any(|o| o.name == name) {
            out.push(t(name, what, format!("Your drive '{}' is a match, and the maker's own tool is the reliable way to check it and keep its firmware current.", d.name), url));
        }
    }

    // Laptop / OEM
    if si.is_laptop {
        let m = si.manufacturer.to_lowercase();
        let url: Option<&'static str> = if m.contains("lenovo") { Some("https://support.lenovo.com") }
            else if m.contains("asus") { Some("https://www.asus.com/support/") }
            else if m.contains("dell") { Some("https://www.dell.com/support") }
            else if m.contains("hp") || m.contains("hewlett") { Some("https://support.hp.com") }
            else if m.contains("micro-star") || m.contains("msi") { Some("https://www.msi.com/support") }
            else if m.contains("acer") { Some("https://www.acer.com/support") }
            else { None };
        if let Some(u) = url {
            out.push(t("Your laptop maker's support page", "Laptop BIOS, firmware, battery and fan-control updates only come from here.",
                format!("{} {} is a laptop. Generic drivers can be blocked or unstable on laptops, so check the maker's page for your exact model before updating graphics drivers.", si.manufacturer, si.model), u));
        }
    }

    // Always useful
    let mut hw = t("HWiNFO", "Shows live temperatures, fan speeds, clocks and throttling for every part.",
        format!("The way to see if your {} or graphics card is getting too hot or throttling, which causes sudden lag.", si.cpu_name), "https://www.hwinfo.com/download/");
    hw.winget = Some(("REALiX.HWiNFO", "HWiNFO"));
    out.push(hw);
    if !out.iter().any(|o| o.name == "CrystalDiskInfo") {
        let mut x = t("CrystalDiskInfo", "Shows each drive's health status, temperature and error counters.",
            "Takes a minute and tells you whether a slow-loading drive is actually failing.".into(), "https://crystalmark.info/en/software/crystaldiskinfo/");
        x.winget = Some(("CrystalDewWorld.CrystalDiskInfo", "CrystalDiskInfo"));
        out.push(x);
    }
    out.push(t("LatencyMon", "Finds drivers that cause audio crackle and micro-stutter (high DPC latency).",
        "Only worth running if you get crackling audio or short freezes that nothing else explains.".into(), "https://www.resplendence.com/latencymon"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::{from_json, DEMO_HEALTH};
    use crate::scan::{from_json as si_from_json, DEMO_JSON};

    fn names(v: &[Tool]) -> Vec<&str> { v.iter().map(|x| x.name).collect() }

    #[test]
    fn demo_pc_gets_matching_tools() {
        let si = si_from_json(DEMO_JSON).unwrap();
        let h = from_json(DEMO_HEALTH).unwrap();
        let r = recommend(&si, Some(&h));
        let n = names(&r);
        for want in ["NVIDIA App", "Display Driver Uninstaller (DDU)", "SeaTools", "HWiNFO", "CrystalDiskInfo"] {
            assert!(n.contains(&want), "missing {want}: {n:?}");
        }
        assert!(!n.contains(&"Samsung Magician"));
        assert!(!n.contains(&"MPO-GPU-FIX (community)"), "GTX 1060 is outside the MPO range");
        assert_eq!(n.iter().filter(|x| **x == "CrystalDiskInfo").count(), 1);
    }
    #[test]
    fn rtx_card_gets_mpo_tool() {
        let mut si = si_from_json(DEMO_JSON).unwrap();
        si.gpus[0].name = "NVIDIA GeForce RTX 4070".into();
        assert!(names(&recommend(&si, None)).contains(&"MPO-GPU-FIX (community)"));
    }
    #[test]
    fn winget_ids_are_allowlisted() {
        let si = si_from_json(DEMO_JSON).unwrap();
        for tool in recommend(&si, None) {
            if let Some((id, _)) = tool.winget { assert!(crate::install::ALLOWED_WINGET.iter().any(|(a, _)| *a == id), "{id}"); }
        }
    }
}
