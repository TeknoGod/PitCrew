use crate::model::*;
use crate::util::run_ps;
use serde_json::Value;

const SCAN_PS: &str = r#"
$ErrorActionPreference='SilentlyContinue'
try { [Console]::OutputEncoding=[Text.Encoding]::UTF8 } catch {}
$cpu=Get-CimInstance Win32_Processor | Select-Object -First 1
$os=Get-CimInstance Win32_OperatingSystem
$cs=Get-CimInstance Win32_ComputerSystem
$enc=Get-CimInstance Win32_SystemEnclosure
$mem=@(Get-CimInstance Win32_PhysicalMemory)
$gpus=@(Get-CimInstance Win32_VideoController | ForEach-Object {
  [pscustomobject]@{name=$_.Name;driver_version=$_.DriverVersion;driver_date=$(if($_.DriverDate){$_.DriverDate.ToString('yyyy-MM-dd')}else{''});vram_mb=[math]::Round($_.AdapterRAM/1MB)} })
$disks=@(Get-PhysicalDisk | ForEach-Object { [pscustomobject]@{name=$_.FriendlyName;media=(MediaOf $_);size_gb=[math]::Round($_.Size/1GB,1)} })
$sysmedia=''
try { $sysmedia=MediaOf (Get-Partition -DriveLetter ($env:SystemDrive.Substring(0,1)) | Get-Disk | Get-PhysicalDisk | Select-Object -First 1) } catch {}
$vol=Get-PSDrive -Name ($env:SystemDrive.Substring(0,1))
$startup=@(Get-CimInstance Win32_StartupCommand | ForEach-Object { [pscustomobject]@{name=$_.Name;command=$_.Command} })
$plan=(powercfg /getactivescheme 2>$null | Out-String)
$guid=''
if($plan -match '([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})'){ $guid=$Matches[1].ToLower() }
$problems=@(Get-CimInstance Win32_PnPEntity | Where-Object { $_.ConfigManagerErrorCode -ne 0 } | ForEach-Object { [pscustomobject]@{name=$_.Name;code=$_.ConfigManagerErrorCode} })
$ErrorActionPreference='Continue'
[pscustomobject]@{
 os_caption=$os.Caption; os_build=[int]$os.BuildNumber; manufacturer=$cs.Manufacturer; model=$cs.Model;
 chassis=@($enc.ChassisTypes);
 cpu_name=$cpu.Name; cores=$cpu.NumberOfCores; threads=$cpu.NumberOfLogicalProcessors;
 ram_bytes=$cs.TotalPhysicalMemory;
 ram_rated_mhz=($mem | Measure-Object Speed -Maximum).Maximum;
 ram_running_mhz=($mem | Measure-Object ConfiguredClockSpeed -Maximum).Maximum;
 gpus=$gpus; disks=$disks; sys_media=$sysmedia;
 sys_free_gb=[math]::Round($vol.Free/1GB,1); sys_size_gb=[math]::Round(($vol.Used+$vol.Free)/1GB,1);
 startup=$startup; power_plan_guid=$guid; problems=$problems
} | ConvertTo-Json -Depth 5 -Compress
"#;

/// Sample data (an older Windows 11 box) used for `--demo` and on non-Windows systems.
pub const DEMO_JSON: &str = r#"{
 "os_caption":"Microsoft Windows 11 Home","os_build":26100,"manufacturer":"Dell Inc.","model":"OptiPlex 3050","chassis":[3],
 "cpu_name":"Intel(R) Core(TM) i5-7400 CPU @ 3.00GHz","cores":4,"threads":4,"ram_bytes":8499000000,
 "ram_rated_mhz":3000,"ram_running_mhz":2133,
 "gpus":[{"name":"NVIDIA GeForce GTX 1060 3GB","driver_version":"31.0.15.2802","driver_date":"2023-02-14","vram_mb":3072}],
 "disks":[{"name":"ST1000DM010-2EP102","media":"HDD","size_gb":931.5}],
 "sys_media":"HDD","sys_free_gb":38.2,"sys_size_gb":931.0,
 "startup":[{"name":"OneDrive","command":"x"},{"name":"Spotify","command":"x"},{"name":"Steam","command":"x"},{"name":"Discord","command":"x"},
  {"name":"Adobe Updater","command":"x"},{"name":"Teams","command":"x"},{"name":"Skype","command":"x"},{"name":"RealTek Audio","command":"x"},
  {"name":"Dropbox","command":"x"},{"name":"Epic Games Launcher","command":"x"},{"name":"iTunesHelper","command":"x"},{"name":"Java Update","command":"x"},
  {"name":"Cortana","command":"x"},{"name":"Razer Synapse","command":"x"}],
 "power_plan_guid":"a1841308-3541-4fab-bc81-f71556f20b4a",
 "problems":[{"name":"PCI Simple Communications Controller","code":28}]
}"#;

pub(crate) fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}
pub(crate) fn f(v: &Value, k: &str) -> f64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(x)) => x.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}
/// PowerShell sometimes collapses one-element arrays into a bare object; accept both.
pub(crate) fn items<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    match v.get(k) {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(o @ Value::Object(_)) => vec![o],
        _ => vec![],
    }
}

/// Parse PowerShell's JSON, and when that fails say WHY in words a person can act on or report.
pub(crate) fn parse_output(text: &str, what: &str) -> Result<Value, String> {
    let t = text.trim().trim_start_matches('\u{feff}');
    if t.is_empty() {
        return Err(format!("The {what} returned no data. PowerShell may be blocked (antivirus, group policy) or a Windows component it reads is unavailable. Try running Pitcrew as administrator."));
    }
    serde_json::from_str(t).map_err(|e| {
        let head: String = t.chars().take(300).collect();
        format!("Could not read the {what} output ({e}). PowerShell said: {head}")
    })
}

pub fn from_json(text: &str) -> Result<SystemInfo, String> {
    let v: Value = parse_output(text, "scan")?;
    let laptop_types = [8.0, 9.0, 10.0, 11.0, 14.0, 30.0, 31.0, 32.0];
    let is_laptop = match v.get("chassis") {
        Some(Value::Array(a)) => a.iter().any(|x| x.as_f64().map_or(false, |n| laptop_types.contains(&n))),
        Some(Value::Number(n)) => n.as_f64().map_or(false, |n| laptop_types.contains(&n)),
        _ => false,
    };
    Ok(SystemInfo {
        os_caption: s(&v, "os_caption"),
        os_build: f(&v, "os_build") as u32,
        manufacturer: s(&v, "manufacturer"),
        model: s(&v, "model"),
        is_laptop,
        cpu_name: s(&v, "cpu_name"),
        cores: f(&v, "cores") as u32,
        threads: f(&v, "threads") as u32,
        ram_gb: f(&v, "ram_bytes") / 1024f64.powi(3),
        ram_rated_mhz: f(&v, "ram_rated_mhz") as u32,
        ram_running_mhz: f(&v, "ram_running_mhz") as u32,
        gpus: items(&v, "gpus").into_iter().map(|g| Gpu {
            name: s(g, "name"), driver_version: s(g, "driver_version"),
            driver_date: s(g, "driver_date"), vram_mb: f(g, "vram_mb") as u64 }).collect(),
        disks: items(&v, "disks").into_iter().map(|d| Disk {
            name: s(d, "name"), media: s(d, "media"), size_gb: f(d, "size_gb") }).collect(),
        sys_drive_media: s(&v, "sys_media"),
        sys_free_gb: f(&v, "sys_free_gb"),
        sys_size_gb: f(&v, "sys_size_gb"),
        startup: items(&v, "startup").into_iter().map(|x| StartupItem { name: s(x, "name"), command: s(x, "command") }).collect(),
        power_plan_guid: s(&v, "power_plan_guid"),
        problems: items(&v, "problems").into_iter().map(|p| DeviceProblem { name: s(p, "name"), code: f(p, "code") as u32 }).collect(),
    })
}

pub fn scan(demo: bool) -> Result<SystemInfo, String> {
    if demo || !cfg!(windows) {
        return from_json(DEMO_JSON);
    }
    from_json(&run_ps(&format!("{}{}", crate::util::MEDIA_FN, SCAN_PS))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demo_parses() {
        let si = from_json(DEMO_JSON).unwrap();
        assert!(si.is_win11());
        assert_eq!(si.cores, 4);
        assert_eq!(si.gpus.len(), 1);
        assert!((si.ram_gb - 7.9).abs() < 0.1);
        assert_eq!(si.startup.len(), 14);
    }
    #[test]
    fn tolerates_nulls_and_single_objects() {
        let si = from_json(r#"{"os_build":19045,"cpu_name":null,"gpus":{"name":"X"},"chassis":8}"#).unwrap();
        assert!(si.is_win10() && si.is_laptop);
        assert_eq!(si.gpus.len(), 1);
    }
}

#[cfg(test)]
mod parse_tests {
    use super::*;
    #[test]
    fn empty_output_gives_a_useful_message() {
        let e = from_json("").unwrap_err();
        assert!(e.contains("returned no data") && e.contains("administrator"), "{e}");
    }
    #[test]
    fn garbage_output_is_quoted_back() {
        let e = from_json("Get-Foo : something broke").unwrap_err();
        assert!(e.contains("something broke"), "{e}");
    }
}
