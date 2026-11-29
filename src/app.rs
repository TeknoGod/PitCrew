use crate::community;
use crate::drivers::{self, DriverItem, DriverStatus};
use crate::guides;
use crate::install;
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
}

#[derive(Clone)]
enum Install { WindowsUpdate, Winget(&'static str, &'static str) }

#[derive(PartialEq, Clone, Copy)]
enum Tab { Overview, Recs, Community, Drivers, Tweaks, Guides }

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
}

impl App {
    pub fn new(demo: bool, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let mut app = App {
            demo, ctx, tx, rx, tab: Tab::Overview, info: None, recs: vec![], drivers: vec![], scanning: false,
            busy: false, error: None, log: vec![], applied: vec![], restore_point: true, guide: guides::GUIDES[0].id,
            confirm: None, pending_wu: None,
        };
        app.start_scan();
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

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();

        egui::Panel::top("top").show_inside(root, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Pitcrew");
                ui.separator();
                for (t, label) in [(Tab::Overview, "Overview"), (Tab::Recs, "Recommendations"), (Tab::Community, "Community fixes"), (Tab::Drivers, "Drivers"),
                                   (Tab::Tweaks, "Safe tweaks"), (Tab::Guides, "Guides")] {
                    ui.selectable_value(&mut self.tab, t, label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!self.scanning, egui::Button::new("Rescan")).clicked() { self.start_scan(); }
                    if self.demo { ui.label(RichText::new("DEMO DATA").color(Color32::YELLOW)); }
                    if self.scanning { ui.spinner(); }
                });
            });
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
                Tab::Community => self.community_tab(ui, &si),
                Tab::Drivers => self.drivers_tab(ui),
                Tab::Tweaks => self.tweaks_tab(ui),
                Tab::Guides => self.guides_tab(ui),
            });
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
        let mut goto: Option<(Tab, Option<&'static str>)> = None;
        for r in &self.recs {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:?}", r.severity).to_uppercase()).color(sev_color(r.severity)).strong());
                    ui.label(RichText::new(&r.title).strong());
                    let c = match r.confidence { Confidence::High => "high confidence", Confidence::Medium => "medium confidence", Confidence::Low => "low confidence" };
                    ui.label(RichText::new(c).weak().small());
                });
                ui.label(&r.detail);
                if let Some(t) = &r.tradeoff {
                    ui.label(RichText::new(format!("Trade-off: {t}")).color(Color32::from_rgb(230, 190, 120)));
                }
                ui.horizontal(|ui| {
                    if let Some(g) = r.guide { if ui.button("Open guide").clicked() { goto = Some((Tab::Guides, Some(g))); } }
                    if r.tweak.is_some() && ui.button("Go to tweak").clicked() { goto = Some((Tab::Tweaks, None)); }
                });
            });
        }
        if let Some((t, g)) = goto { self.tab = t; if let Some(g) = g { self.guide = g; } }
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
        if let Some(c) = self.confirm.clone() {
            let (title, body) = match &c {
                Install::WindowsUpdate => ("Install driver updates?".to_string(), "This installs the driver updates listed above from Windows Update. A restart may be needed afterwards.".to_string()),
                Install::Winget(id, label) => (format!("Install {label}?"), format!("This runs winget to install the official package '{id}'. It is the vendor's own app, which then manages your driver.")),
            };
            let mut open = true;
            egui::Window::new(title).collapsible(false).resizable(false).open(&mut open).show(ui.ctx(), |ui| {
                ui.label(body);
                ui.label(if self.restore_point { "A restore point will be created first." } else { "No restore point will be created." });
                ui.horizontal(|ui| {
                    if ui.button("Install").clicked() { self.confirm = None; self.run_install(c.clone()); }
                    if ui.button("Cancel").clicked() { self.confirm = None; }
                });
            });
            if !open { self.confirm = None; }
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
