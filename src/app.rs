use crate::community;
use crate::drivers::{self, DriverItem, DriverStatus};
use crate::game::{self, GameReport};
use crate::guides;
use crate::health::{self, Health};
use crate::install;
use crate::tools;
use crate::updater::{self, Update};
use crate::model::SystemInfo;
use crate::rules::{self, Confidence, Rec, Severity};
use crate::scan;
use crate::tweaks;
use crate::util;
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{channel, Receiver, Sender};

enum Msg {
    Scanned(Result<SystemInfo, String>),
    TweakDone(Result<String, String>),
    Applied(Vec<String>),
    DriverDone(Result<String, String>),
    PendingWu(Result<Vec<String>, String>),
    Health(Result<Health, String>),
    Game(Result<GameReport, String>),
    UpdateFound(Result<Option<Update>, String>),
    UpdateFailed(String),
}

#[derive(Clone)]
enum Install { WindowsUpdate, Winget(&'static str, &'static str) }

#[derive(PartialEq, Clone, Copy)]
enum Tab { Overview, Recs, Health, Game, Community, Drivers, Tools, Tweaks, Guides }

pub struct App {
    demo: bool,
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    tab: Tab,
    info: Option<SystemInfo>,
    recs: Vec<Rec>,
    drivers: Vec<DriverItem>,
    scanning: bool,
    busy: bool,
    error: Option<String>,
    log: Vec<String>,
    applied: Vec<String>,
    restore_point: bool,
    guide: &'static str,
    confirm: Option<Install>,
    pending_wu: Option<Vec<String>>,
    health: Option<Health>,
    health_recs: Vec<Rec>,
    game_query: String,
    game_report: Option<GameReport>,
    game_recs: Vec<Rec>,
    game_busy: bool,
    started_text: String,
    update: Option<Update>,
    update_note: Option<String>,
    update_busy: bool,
}

impl App {
    pub fn new(demo: bool, no_update_check: bool, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let mut app = App {
            demo, ctx, tx, rx, tab: Tab::Overview, info: None, recs: vec![], drivers: vec![], scanning: false,
            busy: false, error: None, log: vec![], applied: vec![], restore_point: true, guide: guides::GUIDES[0].id,
            confirm: None, pending_wu: None,
            health: None, health_recs: vec![], game_query: String::new(), game_report: None, game_recs: vec![], game_busy: false,
            started_text: String::new(), update: None, update_note: None, update_busy: false,
        };
        app.start_scan();
        if !no_update_check { app.check_update(); }
        app
    }

    fn start_scan(&mut self) {
        self.scanning = true;
        self.error = None;
        let (tx, ctx, demo) = (self.tx.clone(), self.ctx.clone(), self.demo);
        std::thread::spawn(move || {
            let r = scan::scan(demo);
            let _ = tx.send(Msg::Scanned(r));
            let _ = tx.send(Msg::Applied(tweaks::applied_ids()));
            ctx.request_repaint();
            let _ = tx.send(Msg::Health(health::scan(demo)));
            ctx.request_repaint();
        });
    }

    fn run_tweak(&mut self, id: &'static str, apply: bool) {
        let Some(t) = tweaks::find(id) else { return };
        self.busy = true;
        let (tx, ctx, rp) = (self.tx.clone(), self.ctx.clone(), self.restore_point);
        std::thread::spawn(move || {
            let r = if apply { tweaks::apply(t, rp) } else { tweaks::revert(t) };
            let _ = tx.send(Msg::TweakDone(r.map(|m| format!("{}: {m}", t.name))));
            let _ = tx.send(Msg::Applied(tweaks::applied_ids()));
            ctx.request_repaint();
        });
    }

    fn check_update(&mut self) {
        self.update_busy = true;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::UpdateFound(updater::check()));
            ctx.request_repaint();
        });
    }

    fn apply_update(&mut self) {
        let Some(u) = self.update.clone() else { return };
        self.update_busy = true;
        self.update_note = Some("Downloading and checking the update...".into());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || match updater::apply(&u) {
            Ok(exe) => {
                // Start the new version, then close this one.
                let _ = std::process::Command::new(exe).spawn();
                std::process::exit(0);
            }
            Err(e) => { let _ = tx.send(Msg::UpdateFailed(e)); ctx.request_repaint(); }
        });
    }

    fn run_game(&mut self) {
        self.game_busy = true;
        self.game_report = None;
        self.game_recs.clear();
        let (tx, ctx, demo, q) = (self.tx.clone(), self.ctx.clone(), self.demo, self.game_query.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Game(game::investigate(&q, demo)));
            ctx.request_repaint();
        });
    }

    fn run_install(&mut self, what: Install) {
        self.busy = true;
        let (tx, ctx, rp) = (self.tx.clone(), self.ctx.clone(), self.restore_point);
        std::thread::spawn(move || {
            let r = match what {
                Install::WindowsUpdate => install::install_windows_update_drivers(rp),
                Install::Winget(id, _) => install::winget_install(id, rp),
            };
            let _ = tx.send(Msg::DriverDone(r));
            ctx.request_repaint();
        });
    }

    fn check_wu(&mut self) {
        self.busy = true;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::PendingWu(install::pending_windows_update_drivers()));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Scanned(Ok(si)) => {
                    self.recs = rules::evaluate(&si);
                    self.drivers = drivers::check(&si, util::today_days());
                    self.info = Some(si);
                    self.scanning = false;
                }
                Msg::Scanned(Err(e)) => { self.error = Some(e); self.scanning = false; }
                Msg::TweakDone(r) => {
                    self.busy = false;
                    self.log.push(match r { Ok(m) => format!("OK  {m}"), Err(e) => format!("ERR {e}") });
                }
                Msg::Applied(a) => self.applied = a,
                Msg::Health(Ok(h)) => {
                    if let Some(si) = &self.info { self.health_recs = health::findings(&h, si); }
                    self.health = Some(h);
                }
                Msg::Health(Err(e)) => self.log.push(format!("ERR health check: {e}")),
                Msg::Game(r) => {
                    self.game_busy = false;
                    match r {
                        Ok(rep) => { if let Some(si) = &self.info { self.game_recs = game::findings(&rep, si); } self.game_report = Some(rep); }
                        Err(e) => self.error = Some(e),
                    }
                }
                Msg::UpdateFound(r) => {
                    self.update_busy = false;
                    match r {
                        Ok(u) => { self.update_note = if u.is_none() { Some(format!("You're on the latest version ({}).", updater::VERSION)) } else { None }; self.update = u; }
                        Err(e) => self.update_note = Some(e),
                    }
                }
                Msg::UpdateFailed(e) => { self.update_busy = false; self.update_note = Some(e); }
                Msg::DriverDone(r) => {
                    self.busy = false;
                    self.log.push(match r { Ok(m) => format!("OK  {m}"), Err(e) => format!("ERR {e}") });
                }
                Msg::PendingWu(r) => {
                    self.busy = false;
                    match r { Ok(v) => self.pending_wu = Some(v), Err(e) => self.log.push(format!("ERR {e}")) }
                }
            }
        }
    }
}

fn sev_color(s: Severity) -> Color32 {
    match s {
        Severity::Important => Color32::from_rgb(220, 70, 70),
        Severity::Warn => Color32::from_rgb(230, 160, 40),
        Severity::Tip => Color32::from_rgb(70, 160, 230),
        Severity::Info => Color32::GRAY,
    }
}

fn link_button(ui: &mut egui::Ui, label: &str, url: &str) {
    if ui.link(label).on_hover_text(url).clicked() { util::open_target(url); }
}

fn show_recs(ui: &mut egui::Ui, recs: &[Rec]) -> Option<(Tab, Option<&'static str>)> {
    let mut goto = None;
    for r in recs {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{:?}", r.severity).to_uppercase()).color(sev_color(r.severity)).strong());
                ui.label(RichText::new(&r.title).strong());
                let c = match r.confidence { Confidence::High => "high confidence", Confidence::Medium => "medium confidence", Confidence::Low => "low confidence" };
                ui.label(RichText::new(c).weak().small());
            });
            ui.label(&r.detail);
            if let Some(t) = &r.tradeoff { ui.label(RichText::new(format!("Trade-off: {t}")).color(Color32::from_rgb(230, 190, 120))); }
            ui.horizontal(|ui| {
                if let Some(g) = r.guide { if ui.button("Open guide").clicked() { goto = Some((Tab::Guides, Some(g))); } }
                if r.tweak.is_some() && ui.button("Go to tweak").clicked() { goto = Some((Tab::Tweaks, None)); }
            });
        });
    }
    goto
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();

        if let Some(u) = self.update.clone() {
            egui::Panel::top("update").show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Update available: Pitcrew {} (you have {})", u.version, updater::VERSION)).strong().color(Color32::from_rgb(90, 200, 120)));
                    if ui.add_enabled(!self.update_busy, egui::Button::new("Update now")).clicked() { self.apply_update(); }
                    if !u.page.is_empty() { link_button(ui, "What's new", &u.page); }
                    if u.sha256.is_none() { ui.label(RichText::new("no checksum published, so it can't auto-install").weak()); }
                });
                if let Some(n) = &self.update_note { ui.label(n); }
            });
        }

        egui::Panel::top("top").show_inside(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Pitcrew");
                ui.label(RichText::new(format!("v{}", updater::VERSION)).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!self.scanning, egui::Button::new("Rescan")).clicked() { self.start_scan(); }
                    if ui.add_enabled(!self.update_busy, egui::Button::new("Check for updates")).clicked() { self.update_note = None; self.check_update(); }
                    if self.demo { ui.label(RichText::new("DEMO DATA").color(Color32::YELLOW)); }
                    if self.scanning || self.update_busy { ui.spinner(); }
                });
            });
            ui.horizontal_wrapped(|ui| {
                for (t, label) in [(Tab::Overview, "Overview"), (Tab::Recs, "Recommendations"), (Tab::Health, "Health"), (Tab::Game, "Game Doctor"),
                                   (Tab::Community, "Community fixes"), (Tab::Drivers, "Drivers"), (Tab::Tools, "Tools for your PC"),
                                   (Tab::Tweaks, "Safe tweaks"), (Tab::Guides, "Guides")] {
                    ui.selectable_value(&mut self.tab, t, label);
                }
            });
            if self.update.is_none() { if let Some(n) = &self.update_note { ui.label(RichText::new(n).weak()); } }
        });

        egui::CentralPanel::default().show_inside(root, |ui| {
            if let Some(e) = &self.error { ui.colored_label(Color32::LIGHT_RED, e); }
            let Some(si) = self.info.clone() else {
                if self.scanning { ui.label("Scanning your PC..."); }
                return;
            };
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Overview => self.overview(ui, &si),
                Tab::Recs => self.recs_tab(ui),
                Tab::Health => self.health_tab(ui, &si),
                Tab::Game => self.game_tab(ui, &si),
                Tab::Tools => self.tools_tab(ui, &si),
                Tab::Community => self.community_tab(ui, &si),
                Tab::Drivers => self.drivers_tab(ui),
                Tab::Tweaks => self.tweaks_tab(ui),
                Tab::Guides => self.guides_tab(ui),
            });
            self.confirm_window(ui.ctx());
        });
    }
}

impl App {
    fn overview(&mut self, ui: &mut egui::Ui, si: &SystemInfo) {
        let gpu = si.gpus.iter().map(|g| g.name.clone()).collect::<Vec<_>>().join(", ");
        let rows: Vec<(&str, String)> = vec![
            ("System", format!("{} {}", si.manufacturer, si.model)),
            ("Windows", format!("{} (build {}){}", si.os_name(), si.os_build, if si.is_laptop { " - laptop" } else { "" })),
            ("CPU", format!("{} ({} cores / {} threads)", si.cpu_name, si.cores, si.threads)),
            ("RAM", format!("{:.1} GB, running {} MHz (rated {} MHz)", si.ram_gb, si.ram_running_mhz, si.ram_rated_mhz)),
            ("Graphics", gpu),
            ("Windows drive", format!("{} - {:.0} GB free of {:.0} GB", if si.sys_drive_media.is_empty() { "unknown type" } else { &si.sys_drive_media }, si.sys_free_gb, si.sys_size_gb)),
            ("Power plan", si.power_plan_name().to_string()),
            ("Startup apps", si.startup.len().to_string()),
        ];
        egui::Grid::new("ov").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
            for (k, v) in rows { ui.label(RichText::new(k).strong()); ui.label(v); ui.end_row(); }
        });
        ui.add_space(12.0);
        let n = |s: Severity| self.recs.iter().filter(|r| r.severity == s).count();
        ui.label(format!("{} important, {} warnings, {} tips. See Recommendations.", n(Severity::Important), n(Severity::Warn), n(Severity::Tip)));
        ui.add_space(8.0);
        ui.label(RichText::new("Nothing is uploaded. Driver installs only ever come from Windows Update or approved vendor packages via winget, and always ask you first.").weak());
    }

    fn recs_tab(&mut self, ui: &mut egui::Ui) {
        if self.recs.is_empty() { ui.label("Nothing to flag. This PC looks well set up."); }
        if let Some((t, g)) = show_recs(ui, &self.recs) { self.tab = t; if let Some(g) = g { self.guide = g; } }
    }

    fn drivers_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Installs come only from Windows Update (Microsoft-signed) or approved vendor packages via winget. Both need 'Run as administrator', and you confirm before anything is installed.");
        ui.checkbox(&mut self.restore_point, "Create a System Restore point first");
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy, egui::Button::new("Check Windows Update for drivers")).clicked() { self.check_wu(); }
            if ui.link("Open Windows Update").clicked() { util::open_target("ms-settings:windowsupdate"); }
            if self.busy { ui.spinner(); }
        });
        if let Some(p) = &self.pending_wu {
            if p.is_empty() { ui.label("Windows Update has no driver updates waiting."); }
            else {
                ui.label(RichText::new(format!("{} driver update(s) waiting:", p.len())).strong());
                for t in p { ui.label(format!("  - {t}")); }
                if ui.add_enabled(!self.busy, egui::Button::new("Install these driver updates")).clicked() { self.confirm = Some(Install::WindowsUpdate); }
            }
        }
        ui.add_space(6.0);
        for d in &self.drivers {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (txt, col) = match d.status {
                    DriverStatus::Ok => ("OK", Color32::from_rgb(90, 200, 120)),
                    DriverStatus::Old => ("OLD", Color32::from_rgb(230, 160, 40)),
                    DriverStatus::Missing => ("MISSING", Color32::from_rgb(220, 70, 70)),
                };
                ui.horizontal(|ui| { ui.label(RichText::new(txt).color(col).strong()); ui.label(RichText::new(&d.device).strong()); });
                ui.label(RichText::new(&d.installed).weak());
                ui.label(&d.note);
                ui.horizontal_wrapped(|ui| {
                    for (l, u) in &d.links { link_button(ui, l, u); }
                    if let Some((id, label)) = d.winget {
                        if ui.add_enabled(!self.busy, egui::Button::new(format!("Install {label} (official, via winget)"))).clicked() { self.confirm = Some(Install::Winget(id, label)); }
                    }
                });
            });
        }
        if !self.log.is_empty() {
            ui.separator();
            for l in self.log.iter().rev().take(6) { ui.label(RichText::new(l).monospace()); }
        }
    }

    fn tweaks_tab(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.restore_point, "Create a System Restore point before applying (needs Run as administrator)");
        ui.label(RichText::new("Each tweak below is small, does one thing, and (except temp cleanup) can be reverted to your exact previous value.").weak());
        ui.add_space(6.0);
        let mut action: Option<(&'static str, bool)> = None;
        for t in tweaks::TWEAKS {
            let applied = self.applied.iter().any(|a| a == t.id);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.name).strong());
                    if applied { ui.label(RichText::new("applied").color(Color32::from_rgb(90, 200, 120))); }
                    if !t.reversible { ui.label(RichText::new("cannot be undone").color(Color32::from_rgb(220, 70, 70))); }
                });
                ui.label(t.description);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy && !applied, egui::Button::new(if t.reversible { "Apply" } else { "Run" })).clicked() { action = Some((t.id, true)); }
                    if t.reversible && ui.add_enabled(!self.busy && applied, egui::Button::new("Revert")).clicked() { action = Some((t.id, false)); }
                });
            });
        }
        if let Some((id, apply)) = action { self.run_tweak(id, apply); }
        if self.busy { ui.horizontal(|ui| { ui.spinner(); ui.label("Working..."); }); }
        if !self.log.is_empty() {
            ui.separator();
            for l in self.log.iter().rev().take(8) { ui.label(RichText::new(l).monospace()); }
        }
    }

    fn guides_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for g in guides::GUIDES { ui.selectable_value(&mut self.guide, g.id, g.title); }
        });
        ui.separator();
        if let Some(g) = guides::find(self.guide) {
            ui.heading(g.title);
            ui.label(RichText::new(g.summary).weak());
            ui.add_space(6.0);
            for (i, s) in g.steps.iter().enumerate() { ui.label(format!("{}. {}", i + 1, s)); }
            if let Some((l, u)) = g.link { ui.add_space(6.0); link_button(ui, l, u); }
        }
    }

    fn community_tab(&mut self, ui: &mut egui::Ui, si: &SystemInfo) {
        ui.label("Fixes that come from the community (GitHub tools, vendor workarounds, forum findings) rather than Windows itself. These are matched to your hardware but are about symptoms, so only try one if you actually have the problem. Each shows its risk and how to undo it.");
        ui.add_space(6.0);
        let found = community::relevant(si);
        if found.is_empty() { ui.label("No community fixes match this hardware."); }
        let mut go_tweaks = false;
        for f in found {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(f.title).strong());
                    let c = match f.confidence { Confidence::High => "high", Confidence::Medium => "medium", Confidence::Low => "low" };
                    ui.label(RichText::new(format!("evidence: {c}")).weak().small());
                });
                ui.label(RichText::new(format!("Try it if you have: {}", f.symptoms)).color(Color32::from_rgb(70, 160, 230)));
                ui.label(f.what);
                ui.label(RichText::new(format!("Risk: {}", f.risk)).color(Color32::from_rgb(230, 190, 120)));
                ui.label(format!("Undo: {}", f.undo));
                ui.horizontal_wrapped(|ui| {
                    for (l, u) in f.sources { link_button(ui, l, u); }
                    if f.tweak.is_some() && ui.button("Go to tweak").clicked() { go_tweaks = true; }
                });
            });
        }
        if go_tweaks { self.tab = Tab::Tweaks; }
    }
}

impl App {
    fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(c) = self.confirm.clone() else { return };
        let (title, body) = match &c {
            Install::WindowsUpdate => ("Install driver updates?".to_string(), "This installs the driver updates listed on the Drivers tab from Windows Update. A restart may be needed afterwards.".to_string()),
            Install::Winget(id, label) => (format!("Install {label}?"), format!("This runs winget to install the approved package '{id}'. winget checks the installer against the publisher's hash before running it.")),
        };
        let mut open = true;
        egui::Window::new(title).collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
            ui.label(body);
            ui.label("Installing needs 'Run as administrator'.");
            ui.checkbox(&mut self.restore_point, "Create a System Restore point first");
            ui.horizontal(|ui| {
                if ui.button("Install").clicked() { self.confirm = None; self.run_install(c.clone()); }
                if ui.button("Cancel").clicked() { self.confirm = None; }
            });
        });
        if !open { self.confirm = None; }
    }

    fn started_day(&self) -> Option<i64> { util::parse_date(&self.started_text) }

    fn started_input(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("When did the problem start?");
            ui.add(egui::TextEdit::singleline(&mut self.started_text).hint_text("YYYY-MM-DD (optional)").desired_width(150.0));
            if !self.started_text.trim().is_empty() && self.started_day().is_none() { ui.colored_label(Color32::LIGHT_RED, "use the form 2026-11-25"); }
        });
    }

    fn timeline(&self, ui: &mut egui::Ui, h: &Health) {
        let start = self.started_day();
        let suspects: Vec<&health::Change> = start.map(|d| health::suspects(&h.changes, d, 7)).unwrap_or_default();
        if h.changes.is_empty() { ui.label("No recent updates, driver installs or program installs were found in the last 45 days."); }
        else if start.is_some() && suspects.is_empty() { ui.label("Nothing was installed or updated in the week before then. The cause may not be a change on this PC."); }
        egui::Grid::new("timeline").num_columns(3).spacing([16.0, 4.0]).show(ui, |ui| {
            for c in &h.changes {
                let sus = suspects.iter().any(|x| *x == c);
                let txt = |t: &str| if sus { RichText::new(t).strong().color(Color32::from_rgb(230, 160, 40)) } else { RichText::new(t) };
                ui.label(txt(&c.date)); ui.label(txt(&c.kind)); ui.label(txt(&format!("{}{}", c.what, if sus { "   <- suspect" } else { "" })));
                ui.end_row();
            }
        });
    }

    fn health_tab(&mut self, ui: &mut egui::Ui, _si: &SystemInfo) {
        let Some(h) = self.health.clone() else { ui.horizontal(|ui| { ui.spinner(); ui.label("Reading Windows' logs and drive health..."); }); return; };
        ui.label(format!("Based on Windows' own logs for the last {} days, drive health counters and a snapshot of what is running now.", health::WINDOW_DAYS));
        ui.add_space(4.0);
        if self.health_recs.is_empty() { ui.label(RichText::new("Nothing alarming in the logs. No driver crashes, hardware errors or disk errors found.").color(Color32::from_rgb(90, 200, 120))); }
        if let Some((t, g)) = show_recs(ui, &self.health_recs) { self.tab = t; if let Some(g) = g { self.guide = g; } }

        ui.add_space(8.0);
        ui.heading("What is using the PC right now");
        ui.columns(2, |cols| {
            cols[0].label(RichText::new("Most memory").strong());
            for p in &h.top_ram { cols[0].label(format!("{}  -  {:.1} GB", p.name, p.ram_mb / 1024.0)); }
            cols[1].label(RichText::new("Most CPU (1.0 = one full core)").strong());
            for p in &h.top_cpu { cols[1].label(format!("{}  -  {:.2}", p.name, p.cpu_cores)); }
        });

        ui.add_space(8.0);
        ui.heading("Drives");
        for d in &h.disks {
            let mut bits = vec![if d.media.is_empty() { "type unknown".to_string() } else { d.media.clone() }, if d.health.is_empty() { "health unknown".to_string() } else { d.health.clone() }];
            if let Some(t) = d.temp_c { bits.push(format!("{t:.0} C")); }
            if let Some(w) = d.wear_pct { bits.push(format!("{w:.0}% life used")); }
            if let Some(hr) = d.hours { bits.push(format!("{:.0} power-on hours", hr)); }
            ui.label(format!("{}  -  {}", d.name, bits.join(", ")));
        }

        ui.add_space(8.0);
        ui.heading("What changed recently");
        ui.label("Windows updates, driver installs and program installs from the last 45 days. If something started going wrong on a certain day, enter it and the changes just before it are highlighted.");
        self.started_input(ui);
        self.timeline(ui, &h);
    }

    fn game_tab(&mut self, ui: &mut egui::Ui, _si: &SystemInfo) {
        ui.label("Used to run fine and now it lags? Type the program's name. If it is running, Pitcrew watches disk, CPU, memory and Defender for about 6 seconds, so start the game and scan while it is loading or lagging.");
        ui.horizontal(|ui| {
            ui.label("Program:");
            let r = ui.add(egui::TextEdit::singleline(&mut self.game_query).hint_text("e.g. MapleStory").desired_width(220.0));
            let go = ui.add_enabled(!self.game_busy, egui::Button::new("Investigate")).clicked()
                || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.game_busy);
            if go { self.error = None; self.run_game(); }
            if self.game_busy { ui.spinner(); ui.label("Looking..."); }
        });
        self.started_input(ui);
        let Some(rep) = self.game_report.clone() else { return };
        ui.add_space(6.0);
        ui.separator();
        let place = if rep.path.is_empty() { "location unknown".to_string() } else { rep.path.clone() };
        ui.label(RichText::new(format!("{}  -  {}", rep.query, if rep.running { "running" } else { "not running" })).strong());
        ui.label(RichText::new(place).weak());
        if !rep.drive.is_empty() {
            ui.label(format!("Drive {}: {} - {:.0} GB free of {:.0} GB", rep.drive, if rep.drive_media.is_empty() { "type unknown" } else { &rep.drive_media }, rep.drive_free_gb, rep.drive_size_gb));
        }
        if let Some(sm) = &rep.sample {
            ui.label(format!("While it ran ({} s): game {:.1} cores, {:.1} GB RAM, reading {:.1} MB/s; disk {:.0}% busy; Defender {:.1} cores; {:.0} MB RAM free.",
                sm.seconds, sm.game_cores, sm.game_ram_mb / 1024.0, sm.game_read_mbs, sm.disk_busy_pct, sm.defender_cores, sm.ram_free_mb));
        }
        ui.add_space(4.0);
        if let Some((t, g)) = show_recs(ui, &self.game_recs) { self.tab = t; if let Some(g) = g { self.guide = g; } }
        if let (Some(h), Some(_)) = (self.health.clone(), self.started_day()) {
            ui.add_space(6.0);
            ui.heading("Changes around when it started");
            self.timeline(ui, &h);
        } else if self.health.is_some() {
            ui.label(RichText::new("Enter when the lag started above to see which updates, driver installs or programs landed just before it.").weak());
        }
    }

    fn tools_tab(&mut self, ui: &mut egui::Ui, si: &SystemInfo) {
        ui.label("Picked for your hardware and for what the health checks found. Official vendor tools and well-known community utilities only. Installs go through winget and need your confirmation.");
        ui.add_space(4.0);
        let list = tools::recommend(si, self.health.as_ref());
        for t in list {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.name).strong());
                    if t.community { ui.label(RichText::new("community tool, not official").weak().small()); }
                });
                ui.label(t.what);
                ui.label(RichText::new(format!("Why for you: {}", t.why)).color(Color32::from_rgb(70, 160, 230)));
                ui.horizontal_wrapped(|ui| {
                    link_button(ui, if t.url.starts_with("http") { "Open page" } else { "Open" }, t.url);
                    if let Some((id, label)) = t.winget {
                        if ui.add_enabled(!self.busy, egui::Button::new(format!("Install {label} via winget"))).clicked() { self.confirm = Some(Install::Winget(id, label)); }
                    }
                });
            });
        }
        if !self.log.is_empty() {
            ui.separator();
            for l in self.log.iter().rev().take(4) { ui.label(RichText::new(l).monospace()); }
        }
    }
}
