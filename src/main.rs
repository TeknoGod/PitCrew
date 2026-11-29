// Release builds on Windows are GUI programs: no black console window behind the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod autotune;
mod catalog;
mod community;
mod diskmap;
mod monitor;
mod startup; mod cpu; mod deep;
mod gameicons;
mod overlay;
mod stream; mod drivers; mod game; mod guides; mod health; mod install; mod model; mod recipes;
mod rules; mod scan; mod tools; mod tweaks; mod updater; mod util; mod watch;
mod pslint;
mod app;

fn text_report(demo: bool) {
    match scan::scan(demo) {
        Err(e) => eprintln!("scan failed: {e}"),
        Ok(si) => {
            println!("{} (build {}) | {} | {} cores/{} threads | {:.1} GB RAM | system drive: {}",
                si.os_name(), si.os_build, si.cpu_name, si.cores, si.threads, si.ram_gb, si.sys_drive_media);
            println!("\n== Recommendations ==");
            for r in rules::evaluate(&si) {
                println!("[{:?} / {:?} confidence] {}\n   {}", r.severity, r.confidence, r.title, r.detail);
                if let Some(t) = r.tradeoff { println!("   Trade-off: {t}"); }
            }
            println!("\n== Drivers ==");
            for d in drivers::check(&si, util::today_days()) {
                println!("[{:?}] {} - {}\n   {}", d.status, d.device, d.installed, d.note);
                for (l, u) in d.links { println!("   -> {l}: {u}"); }
            }
        }
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
}

/// Without a console window, an unexpected crash would vanish silently. Leave a note the user can send me.
fn install_crash_log() {
    std::panic::set_hook(Box::new(|info| {
        let dir = watch::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("crash.log"), format!("{info}\n"));
    }));
}

fn main() -> eframe::Result<()> {
    install_crash_log();
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a == "--demo");
    let no_update_check = args.iter().any(|a| a == "--no-update-check");
    updater::cleanup_old();
    if args.iter().any(|a| a == "--report") {
        // The text report prints to the terminal you launched it from, even though the app has no console of its own.
        #[cfg(windows)]
        unsafe { AttachConsole(0xFFFF_FFFF); }
        text_report(demo);
        return Ok(());
    }
    // Hidden helpers for testing and screenshots: --tab=game  --size=1100x1300
    let arg = |k: &str| args.iter().find_map(|a| a.strip_prefix(k).map(String::from));
    let start_tab = arg("--tab=");
    let theme = arg("--theme=");
    let size = arg("--size=").and_then(|s| { let (w, h) = s.split_once('x')?; Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?]) }).unwrap_or([480.0, 800.0]);
    let opts = eframe::NativeOptions {
        viewport: {
            let vb = eframe::egui::ViewportBuilder::default().with_inner_size(size).with_min_inner_size([400.0, 520.0]).with_title("Pitcrew");
            match eframe::icon_data::from_png_bytes(include_bytes!("../assets/pitcrew.png")) { Ok(icon) => vb.with_icon(std::sync::Arc::new(icon)), Err(_) => vb }
        },
        ..Default::default()
    };
    eframe::run_native("Pitcrew", opts, Box::new(move |cc| {
        match theme.as_deref() {
            Some("light") => cc.egui_ctx.options_mut(|o| o.theme_preference = eframe::egui::ThemePreference::Light),
            Some("dark") => cc.egui_ctx.options_mut(|o| o.theme_preference = eframe::egui::ThemePreference::Dark),
            _ => {}
        }
        Ok(Box::new(app::App::new(demo, no_update_check, start_tab.as_deref(), cc.egui_ctx.clone())))
    }))
}
