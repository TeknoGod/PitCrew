use crate::model::SystemInfo;
use crate::util::parse_date;

#[derive(Debug, Clone, PartialEq)]
pub enum DriverStatus { Ok, Old, Missing }

#[derive(Debug, Clone)]
pub struct DriverItem {
    pub device: String,
    pub installed: String,
    pub status: DriverStatus,
    pub note: String,
    pub links: Vec<(String, String)>, // (label, url) -- always official vendor pages
    pub winget: Option<(&'static str, &'static str)>, // (package id, label) for one-click install
}

const OLD_AFTER_DAYS: i64 = 365;

pub fn vendor_of(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.contains("nvidia") || n.contains("geforce") || n.contains("quadro") { "NVIDIA" }
    else if n.contains("amd") || n.contains("radeon") { "AMD" }
    else if n.contains("intel") { "Intel" }
    else if n.contains("basic display") { "Microsoft" }
    else { "Unknown" }
}

fn gpu_link(vendor: &str) -> Option<(String, String)> {
    Some(match vendor {
        "NVIDIA" => ("NVIDIA driver page".into(), "https://www.nvidia.com/en-us/drivers/".into()),
        "AMD" => ("AMD driver page".into(), "https://www.amd.com/en/support/download/drivers.html".into()),
        "Intel" => ("Intel download center".into(), "https://www.intel.com/content/www/us/en/download-center/home.html".into()),
        _ => return None,
    })
}

fn oem_link(maker: &str) -> Option<(String, String)> {
    let m = maker.to_lowercase();
    let table = [
        ("dell", "Dell support", "https://www.dell.com/support"),
        ("hp", "HP support", "https://support.hp.com"),
        ("hewlett", "HP support", "https://support.hp.com"),
        ("lenovo", "Lenovo support", "https://support.lenovo.com"),
        ("asus", "ASUS support", "https://www.asus.com/support/"),
        ("micro-star", "MSI support", "https://www.msi.com/support"),
        ("msi", "MSI support", "https://www.msi.com/support"),
        ("acer", "Acer support", "https://www.acer.com/support"),
        ("gigabyte", "Gigabyte support", "https://www.gigabyte.com/Support"),
    ];
    table.iter().find(|(k, _, _)| m.contains(k)).map(|(_, l, u)| (l.to_string(), u.to_string()))
}

pub fn check(si: &SystemInfo, today: i64) -> Vec<DriverItem> {
    let mut out = vec![];
    for g in &si.gpus {
        let vendor = vendor_of(&g.name);
        let mut links: Vec<(String, String)> = gpu_link(vendor).into_iter().collect();
        if si.is_laptop { links.extend(oem_link(&si.manufacturer)); }
        let age = parse_date(&g.driver_date).map(|d| today - d);
        let installed = format!("{} ({})", if g.driver_version.is_empty() { "unknown version" } else { &g.driver_version },
            if g.driver_date.is_empty() { "date unknown" } else { &g.driver_date });
        let (status, note) = if vendor == "Microsoft" {
            (DriverStatus::Missing, "Windows is using its generic display driver, so there is no proper GPU acceleration. Install the vendor driver.".to_string())
        } else {
            match age {
                Some(a) if a > OLD_AFTER_DAYS => (DriverStatus::Old, format!(
                    "Installed about {} months ago. For gaming, a newer driver is often worth it; if you don't game and nothing is broken, leaving it is fine.{}",
                    a / 30,
                    if si.is_laptop { " On laptops, check the laptop maker's page first; the generic driver can be blocked or unstable." } else { "" })),
                Some(_) => (DriverStatus::Ok, "Recent enough. No action needed.".to_string()),
                None => (DriverStatus::Ok, "Could not read the driver date, so check the vendor page if you have problems.".to_string()),
            }
        };
        out.push(DriverItem { device: format!("Graphics: {}", g.name), installed, status, note, links, winget: crate::install::winget_for_vendor(vendor) });
    }

    // Chipset / platform: only worth it on desktops with a clearly old setup, so keep it as a pointer.
    let cpu = si.cpu_name.to_lowercase();
    let chip_link = if cpu.contains("amd") || cpu.contains("ryzen") {
        Some(("AMD chipset drivers".to_string(), "https://www.amd.com/en/support/download/drivers.html".to_string()))
    } else if cpu.contains("intel") {
        Some(("Intel chipset/driver assistant".to_string(), "https://www.intel.com/content/www/us/en/support/detect.html".to_string()))
    } else { None };
    let mut links: Vec<_> = chip_link.into_iter().collect();
    links.extend(oem_link(&si.manufacturer));
    out.push(DriverItem {
        device: "Chipset, audio, network, storage".into(),
        installed: "Not individually checked".into(),
        status: DriverStatus::Ok,
        note: "Windows Update handles most of these well. Only chase these if something is broken. Updating drivers that work is rarely worth the risk, and 'driver updater' programs are best avoided.".into(),
        links,
        winget: None,
    });

    for p in &si.problems {
        out.push(DriverItem {
            device: format!("Problem device: {}", p.name),
            installed: format!("Device Manager error code {}", p.code),
            status: DriverStatus::Missing,
            note: "Windows reports this device has no working driver. Run Windows Update first, then check your PC or motherboard maker.".into(),
            links: oem_link(&si.manufacturer).into_iter().collect(),
            winget: None,
        });
    }
    out
}
