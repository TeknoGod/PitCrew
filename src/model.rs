#[derive(Debug, Clone, Default)]
pub struct Gpu { pub name: String, pub driver_version: String, pub driver_date: String, pub vram_mb: u64 }
#[derive(Debug, Clone, Default)]
pub struct Disk { pub name: String, pub media: String, pub size_gb: f64 }
#[derive(Debug, Clone, Default)]
pub struct StartupItem { pub name: String, pub command: String }
#[derive(Debug, Clone, Default)]
pub struct DeviceProblem { pub name: String, pub code: u32 }

pub const GUID_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const GUID_POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const GUID_HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub os_caption: String,
    pub os_build: u32,
    pub manufacturer: String,
    pub model: String,
    pub is_laptop: bool,
    pub cpu_name: String,
    pub cores: u32,
    pub threads: u32,
    pub ram_gb: f64,
    pub ram_rated_mhz: u32,
    pub ram_running_mhz: u32,
    pub gpus: Vec<Gpu>,
    pub disks: Vec<Disk>,
    pub sys_drive_media: String,
    pub sys_free_gb: f64,
    pub sys_size_gb: f64,
    pub startup: Vec<StartupItem>,
    pub power_plan_guid: String,
    pub problems: Vec<DeviceProblem>,
}

impl SystemInfo {
    /// Build numbers are language-independent, unlike the OS caption.
    pub fn is_win11(&self) -> bool { self.os_build >= 22000 }
    pub fn is_win10(&self) -> bool { (10240..22000).contains(&self.os_build) }
    pub fn os_name(&self) -> &'static str {
        if self.is_win11() { "Windows 11" } else if self.is_win10() { "Windows 10" } else { "Windows (older/unknown)" }
    }
    pub fn power_plan_name(&self) -> &'static str {
        match self.power_plan_guid.as_str() {
            GUID_BALANCED => "Balanced",
            GUID_POWER_SAVER => "Power saver",
            GUID_HIGH_PERF => "High performance",
            "" => "unknown",
            _ => "Custom / OEM plan",
        }
    }
}
