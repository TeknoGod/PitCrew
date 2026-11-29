mod community; mod cpu; mod drivers; mod game; mod guides; mod health; mod install; mod model; mod rules; mod scan; mod tools; mod tweaks; mod updater; mod util;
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

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a == "--demo");
    let no_update_check = args.iter().any(|a| a == "--no-update-check");
    updater::cleanup_old();
    if args.iter().any(|a| a == "--report") {
        text_report(demo);
        return Ok(());
    }
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1040.0, 700.0]).with_title("Pitcrew"),
        ..Default::default()
    };
    eframe::run_native("Pitcrew", opts, Box::new(move |cc| Ok(Box::new(app::App::new(demo, no_update_check, cc.egui_ctx.clone())))))
}
