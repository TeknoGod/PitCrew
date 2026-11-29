pub struct Guide {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub steps: &'static [&'static str],
    pub link: Option<(&'static str, &'static str)>,
}

pub const GUIDES: &[Guide] = &[
    Guide { id: "xmp", title: "Turn on XMP / EXPO (run RAM at its rated speed)",
        summary: "RAM usually boots at a safe default speed, not what you paid for.",
        steps: &[
            "Restart and press Del or F2 repeatedly to enter the BIOS/UEFI.",
            "Look for 'XMP', 'DOCP' (older AMD boards) or 'EXPO' (AMD DDR5), often under Ai Tweaker / Overclocking / Memory.",
            "Enable the profile (Profile 1 is normal), then Save & Exit.",
            "Back in Windows, run this tool again; 'running' MHz should now match 'rated'.",
            "If the PC crashes or won't boot, clear CMOS or disable the profile again. Your RAM is fine.",
        ], link: None },
    Guide { id: "startup", title: "Trim startup programs",
        summary: "Fewer startup apps = faster boot and less background use. Fully reversible.",
        steps: &[
            "Press Ctrl+Shift+Esc to open Task Manager, then open the 'Startup apps' tab.",
            "Sort by 'Startup impact'.",
            "Right-click anything you don't need right at login (launchers, updaters, chat apps) > Disable.",
            "Leave drivers, antivirus and your audio/touchpad software alone if unsure.",
            "Reboot. If something you wanted stopped working, re-enable it in the same place.",
        ], link: None },
    Guide { id: "ssd", title: "Move Windows to an SSD",
        summary: "The single biggest speed-up for an old PC.",
        steps: &[
            "Buy an SSD that fits (2.5\" SATA works in nearly any PC; M.2 NVMe only if your board has a slot).",
            "Back up anything important first.",
            "Easiest route: clean-install Windows on the SSD from a USB stick (see the reinstall guide).",
            "Alternatively clone the old drive with the SSD maker's free cloning tool (Samsung, Crucial, WD and others provide one).",
            "Keep the old HDD as storage for games and files, but not for Windows.",
        ], link: None },
    Guide { id: "clean_gpu", title: "Clean graphics driver install",
        summary: "Fixes stuttering and crashes that appear after driver updates.",
        steps: &[
            "Download the latest driver from your GPU vendor first (see the Drivers tab for links).",
            "Boot into Safe Mode and use Display Driver Uninstaller (DDU, a well-known free tool from Guru3D) to remove the old driver.",
            "Reboot normally, install the new driver, choose 'custom/clean install' if offered.",
            "Reboot once more.",
        ], link: Some(("Display Driver Uninstaller (official download)", "https://www.guru3d.com/download/display-driver-uninstaller-download/")) },
    Guide { id: "reinstall_win", title: "Clean install Windows (10 or 11)",
        summary: "Fresh installs remove years of leftover clutter, whichever version you choose.",
        steps: &[
            "Back up documents, game saves, browser data and licence keys to an external drive.",
            "Download Microsoft's official Media Creation Tool (Windows 11) or the Windows 10 ISO and write it to a USB stick (8 GB+).",
            "Your Windows licence is tied to the hardware; it re-activates automatically after install if the PC was activated before.",
            "Boot from the USB (F12/F11/Esc at startup), choose 'Custom install' and format the Windows partition.",
            "After installing, run Windows Update fully, then install the GPU driver from the vendor.",
            "Remember: Windows 10 is only patched via paid/enrolled ESU until Oct 2027. Decide with that in mind.",
        ], link: Some(("Microsoft: download Windows", "https://www.microsoft.com/software-download")) },
    Guide { id: "refresh_rate", title: "Make sure your monitor runs at its full refresh rate",
        summary: "A 144 Hz monitor at 60 Hz looks and feels noticeably worse.",
        steps: &[
            "Settings > System > Display > Advanced display.",
            "Under 'Choose a refresh rate', pick the highest option.",
            "If the high rates are missing: use a DisplayPort cable (or HDMI 2.0+), and make sure the monitor's own menu has it enabled.",
        ], link: None },
    Guide { id: "power_plan", title: "Pick the right power plan",
        summary: "Balanced is fine for most modern CPUs; Power saver caps speed.",
        steps: &[
            "Control Panel > Hardware and Sound > Power Options.",
            "Choose Balanced for everyday use, or High performance for a desktop doing heavy work or gaming.",
            "Laptops: leave it on Balanced; High performance mostly adds heat and fan noise.",
        ], link: None },
    Guide { id: "free_space", title: "Free up disk space safely",
        summary: "Windows slows down on a nearly full drive.",
        steps: &[
            "Settings > System > Storage > Temporary files, tick what you want removed (leave Downloads unticked unless sure).",
            "Settings > Apps > Installed apps: sort by size and remove what you don't use.",
            "Move big games/media to another drive. WinDirStat or TreeSize Free show what's using the space.",
        ], link: None },
];

pub fn find(id: &str) -> Option<&'static Guide> { GUIDES.iter().find(|g| g.id == id) }
