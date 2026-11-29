use crate::community;
use crate::diskmap;
use crate::monitor;
use crate::startup;
use crate::deep;
use crate::drivers::{self, DriverItem, DriverStatus};
use crate::game::{self, GameReport};
use crate::guides;
use crate::health::{self, Health};
use crate::install;
use crate::tools;
use crate::updater::{self, Update};
use crate::watch;
use crate::model::SystemInfo;
use crate::rules::{self, Confidence, Rec, Severity};
use crate::scan;
use crate::tweaks;
use crate::util;
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    Watch(watch::Event),
    TweakState(Vec<String>),
    Deep(Result<(deep::DeepReport, deep::Verdict, Option<String>), String>),
    Startup(Result<startup::Startup, String>),
    StartupDone(Result<String, String>),
    Space(Result<(PathBuf, Vec<diskmap::Entry>), String>),
    MonGpu(Option<monitor::GpuLive>),
}

fn tab_from_name(n: Option<&str>) -> Tab {
    match n.unwrap_or("") {
        "recs" => Tab::Recs, "health" => Tab::Health, "game" => Tab::Game, "community" => Tab::Community, "drivers" => Tab::Drivers,
        "tools" => Tab::Tools, "tweaks" => Tab::Tweaks, "guides" => Tab::Guides,
        "startup" => Tab::Startup, "space" => Tab::Space, "live" => Tab::Live, _ => Tab::Overview,
    }
}

#[derive(Clone)]
enum Install { WindowsUpdate, Winget(&'static str, &'static str) }

#[derive(PartialEq, Clone, Copy)]
enum Tab { Overview, Recs, Health, Game, Community, Drivers, Tools, Tweaks, Guides, Startup, Space, Live }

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
    watch_shared: Arc<watch::Shared>,
    watch_settings: watch::Settings,
    extra_text: String,
    watching: Option<(String, watch::Sample)>,
    last_session: Option<(watch::Summary, watch::Verdict)>,
    history: Vec<watch::Summary>,
    notice: Option<String>,
    tweak_on: Vec<String>,
    deep_busy: bool,
    deep_result: Option<(deep::DeepReport, deep::Verdict, Option<String>)>,
    startup: Option<startup::Startup>,
    startup_busy: bool,
    startup_note: Option<String>,
    space_root: Option<PathBuf>,
    space: Option<Vec<diskmap::Entry>>,
    space_busy: bool,
    space_err: Option<String>,
    space_input: String,
    space_prog: Arc<diskmap::Progress>,
    mon_sys: Option<sysinfo::System>,
    mon_live: monitor::Live,
    mon_hist: monitor::History,
    mon_last: Option<Instant>,
    mon_gpu_last: Option<Instant>,
    mon_gpu_busy: bool,
    mon_step: usize,
}

impl App {
    pub fn new(demo: bool, no_update_check: bool, start_tab: Option<&str>, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        theme(&ctx);
        let mut settings = watch::load_settings();
        if demo { settings.experimental = true; settings.presentmon = true; }
        let shared = Arc::new(watch::Shared { enabled: AtomicBool::new(settings.auto_watch), extra: Mutex::new(settings.extra.clone()) });
        if !demo {
            let (wtx, wctx) = (tx.clone(), ctx.clone());
            watch::spawn(shared.clone(), Box::new(move |e| { let _ = wtx.send(Msg::Watch(e)); wctx.request_repaint(); }));
        }
        let mut app = App {
            demo, ctx, tx, rx, tab: tab_from_name(start_tab), info: None, recs: vec![], drivers: vec![], scanning: false,
            busy: false, error: None, log: vec![], applied: vec![], restore_point: true, guide: guides::GUIDES[0].id,
            confirm: None, pending_wu: None,
            health: None, health_recs: vec![], game_query: String::new(), game_report: None, game_recs: vec![], game_busy: false,
            started_text: String::new(), update: None, update_note: None, update_busy: false,
            extra_text: settings.extra.join(", "), watch_settings: settings, watch_shared: shared,
            watching: None, last_session: if demo { Some(watch::demo_session()) } else { None },
            history: if demo { vec![] } else { watch::load_history(&watch::history_file()) }, notice: None, tweak_on: if demo { vec!["power_high".into()] } else { vec![] }, deep_busy: false,
            deep_result: if demo { let d = deep::demo(); let v = deep::diagnose(d.counters.as_ref(), d.frames.as_ref()); Some((d, v, Some("Average 52 -> 61 FPS (+17%), 1% low 29 -> 34 (+17%). Newly on since then: power_high.".into()))) } else { None },
            startup: None, startup_busy: false, startup_note: None,
            space_root: None, space: None, space_busy: false, space_err: None, space_input: default_root(), space_prog: Arc::new(diskmap::Progress::default()),
            mon_sys: None, mon_live: monitor::Live::default(), mon_hist: monitor::History::default(), mon_last: None, mon_gpu_last: None, mon_gpu_busy: false, mon_step: 0,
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
            let _ = tx.send(Msg::TweakState(tweaks::already_on()));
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
            let _ = tx.send(Msg::TweakState(tweaks::already_on()));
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

    fn run_deep(&mut self, game: String) {
        self.deep_busy = true;
        self.error = None;
        let (tx, ctx, frames, on) = (self.tx.clone(), self.ctx.clone(), self.watch_settings.presentmon, self.tweak_on.clone());
        std::thread::spawn(move || {
            let r = deep::capture(&game, deep::DEFAULT_SECS, frames, on).map(|rep| {
                let file = deep::captures_file();
                let prev = deep::load_past(&file).into_iter().rev().find(|p| p.game == rep.game && p.avg_fps.is_some());
                let note = prev.as_ref().and_then(|p| deep::compare(p, &rep));
                let verdict = deep::diagnose(rep.counters.as_ref(), rep.frames.as_ref());
                deep::save_capture(&file, &rep);
                (rep, verdict, note)
            });
            let _ = tx.send(Msg::Deep(r));
            ctx.request_repaint();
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
                Msg::Startup(r) => { self.startup_busy = false; match r { Ok(x) => self.startup = Some(x), Err(e) => self.startup_note = Some(e) } }
                Msg::StartupDone(r) => { self.startup_note = Some(match r { Ok(m) => m, Err(e) => format!("Couldn't do that: {e}") }); self.load_startup(); }
                Msg::Space(r) => { self.space_busy = false; match r { Ok((root, list)) => { self.space_input = root.display().to_string(); self.space_root = Some(root); self.space = Some(list); } Err(e) => self.space_err = Some(e) } }
                Msg::MonGpu(g) => { self.mon_gpu_busy = false; self.mon_live.gpu = g; }
                Msg::Applied(a) => self.applied = a,
                Msg::TweakState(t) => self.tweak_on = t,
                Msg::Deep(r) => {
                    self.deep_busy = false;
                    match r { Ok(x) => self.deep_result = Some(x), Err(e) => { self.deep_result = None; self.error = Some(e); } }
                }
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
                Msg::Watch(ev) => match ev {
                    watch::Event::Started { name, .. } => { self.watching = Some((name, watch::Sample::default())); self.notice = None; }
                    watch::Event::Tick { name, sample } => self.watching = Some((name, sample)),
                    watch::Event::Ended { summary, verdict } => {
                        self.watching = None;
                        self.history = watch::load_history(&watch::history_file());
                        if summary.duration_s >= 30.0 && !verdict.recs.is_empty() {
                            if verdict.slower {
                                self.notice = Some(format!("{} loaded much slower than usual. See Game Doctor for what may have changed.", summary.name));
                            }
                            self.game_query = summary.name.clone();
                            self.last_session = Some((summary, verdict));
                        }
                    }
                },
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

/// One palette per theme. The app follows the PC's light/dark setting.
struct Pal { bg: Color32, nav_bg: Color32, card: Color32, border: Color32, accent: Color32, accent_light: Color32, good: Color32, warn: Color32, bad: Color32,
             info: Color32, muted: Color32, chip_text: Color32, nav_hover: Color32, nav_text: Color32, widget: Color32, widget_hover: Color32 }

const DARK_PAL: Pal = Pal {
    bg: Color32::from_rgb(17, 19, 26), nav_bg: Color32::from_rgb(12, 14, 20), card: Color32::from_rgb(27, 30, 40), border: Color32::from_rgb(44, 48, 62),
    accent: Color32::from_rgb(116, 102, 255), accent_light: Color32::from_rgb(160, 150, 255), good: Color32::from_rgb(80, 200, 120),
    warn: Color32::from_rgb(235, 165, 50), bad: Color32::from_rgb(230, 80, 80), info: Color32::from_rgb(80, 165, 235), muted: Color32::from_rgb(120, 126, 142),
    chip_text: Color32::from_rgb(12, 13, 18), nav_hover: Color32::from_rgb(34, 38, 52), nav_text: Color32::from_rgb(205, 209, 222),
    widget: Color32::from_rgb(40, 44, 58), widget_hover: Color32::from_rgb(54, 59, 78),
};
const LIGHT_PAL: Pal = Pal {
    bg: Color32::from_rgb(244, 245, 249), nav_bg: Color32::from_rgb(232, 234, 241), card: Color32::from_rgb(255, 255, 255), border: Color32::from_rgb(219, 222, 233),
    accent: Color32::from_rgb(98, 84, 240), accent_light: Color32::from_rgb(86, 72, 220), good: Color32::from_rgb(22, 128, 62),
    warn: Color32::from_rgb(176, 100, 0), bad: Color32::from_rgb(200, 38, 38), info: Color32::from_rgb(22, 98, 188), muted: Color32::from_rgb(105, 112, 130),
    chip_text: Color32::WHITE, nav_hover: Color32::from_rgb(220, 223, 236), nav_text: Color32::from_rgb(45, 50, 66),
    widget: Color32::from_rgb(222, 225, 239), widget_hover: Color32::from_rgb(206, 211, 234),
};

static DARK: AtomicBool = AtomicBool::new(true);
fn pal() -> &'static Pal { if DARK.load(Ordering::Relaxed) { &DARK_PAL } else { &LIGHT_PAL } }
fn bg() -> Color32 { pal().bg }
fn nav_bg() -> Color32 { pal().nav_bg }
fn card_fill() -> Color32 { pal().card }
fn border() -> Color32 { pal().border }
fn accent() -> Color32 { pal().accent }
fn accent_light() -> Color32 { pal().accent_light }
fn good() -> Color32 { pal().good }
fn warn() -> Color32 { pal().warn }
fn bad() -> Color32 { pal().bad }
fn info() -> Color32 { pal().info }
fn muted() -> Color32 { pal().muted }

fn sev_color(s: Severity) -> Color32 {
    match s { Severity::Important => bad(), Severity::Warn => warn(), Severity::Tip => info(), Severity::Info => muted() }
}

fn theme(ctx: &egui::Context) {
    for (which, p) in [(egui::Theme::Dark, &DARK_PAL), (egui::Theme::Light, &LIGHT_PAL)] {
        let mut v = if which == egui::Theme::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.card;
        v.extreme_bg_color = if which == egui::Theme::Dark { Color32::from_rgb(12, 13, 18) } else { Color32::WHITE };
        v.faint_bg_color = p.card;
        v.hyperlink_color = p.accent_light;
        v.selection.bg_fill = p.accent;
        v.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
        v.window_stroke = egui::Stroke::new(1.0, p.border);
        v.window_corner_radius = egui::CornerRadius::same(12);
        let r = egui::CornerRadius::same(7);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] { w.corner_radius = r; }
        v.widgets.inactive.bg_fill = p.widget;
        v.widgets.inactive.weak_bg_fill = p.widget;
        v.widgets.hovered.weak_bg_fill = p.widget_hover;
        ctx.set_visuals_of(which, v);
    }
    ctx.all_styles_mut(|st| {
        st.spacing.item_spacing = egui::vec2(10.0, 8.0);
        st.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let r = egui::Frame::new().fill(card_fill()).stroke(egui::Stroke::new(1.0, border())).corner_radius(10).inner_margin(14).show(ui, add);
    ui.add_space(8.0);
    r
}

fn banner_frame(col: Color32) -> egui::Frame {
    let fill = if DARK.load(Ordering::Relaxed) { col.gamma_multiply(0.25) } else { col.lerp_to_gamma(Color32::WHITE, 0.86) };
    egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, col)).inner_margin(10)
}

fn chip(ui: &mut egui::Ui, text: &str, col: Color32) {
    ui.label(RichText::new(format!(" {text} ")).small().strong().color(pal().chip_text).background_color(col));
}

fn nav_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).small().color(muted()));
}

fn stat_card(ui: &mut egui::Ui, title: &str, big: &str, small: &str, bar: Option<(f32, Color32)>, note: Option<Color32>) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(86.0);
        ui.label(RichText::new(title).small().color(muted()));
        let mut big_text = RichText::new(big).size(16.0).strong();
        if let Some(c) = note { big_text = big_text.color(c); }
        ui.label(big_text);
        if let Some((f, c)) = bar { ui.add(egui::ProgressBar::new(f).fill(c).desired_height(8.0)); }
        ui.label(RichText::new(small).weak());
    });
}

fn link_button(ui: &mut egui::Ui, label: &str, url: &str) {
    if ui.link(label).on_hover_text(url).clicked() { util::open_target(url); }
}

fn show_recs(ui: &mut egui::Ui, recs: &[Rec], on: &[String]) -> Option<(Tab, Option<&'static str>)> {
    let mut goto = None;
    for r in recs {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                chip(ui, &format!("{:?}", r.severity).to_uppercase(), sev_color(r.severity));
                ui.label(RichText::new(&r.title).strong());
                let c = match r.confidence { Confidence::High => "high confidence", Confidence::Medium => "medium confidence", Confidence::Low => "low confidence" };
                ui.label(RichText::new(c).weak().small());
            });
            ui.label(&r.detail);
            if let Some(t) = &r.tradeoff { ui.label(RichText::new(format!("Trade-off: {t}")).color(Color32::from_rgb(230, 190, 120))); }
            ui.horizontal(|ui| {
                if let Some(g) = r.guide { if ui.button("Open guide").clicked() { goto = Some((Tab::Guides, Some(g))); } }
                if let Some(t) = r.tweak {
                    if on.iter().any(|x| x == t) { chip(ui, "ALREADY ON", good()); }
                    else if ui.button("Go to tweak").clicked() { goto = Some((Tab::Tweaks, None)); }
                }
            });
        });
    }
    goto
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        DARK.store(root.visuals().dark_mode, Ordering::Relaxed);
        self.poll();

        if let Some(u) = self.update.clone() {
            egui::Panel::top("update").frame(banner_frame(good())).show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("Update available: Pitcrew {} (you have {})", u.version, updater::VERSION)).strong());
                    if ui.add_enabled(!self.update_busy, egui::Button::new("Update now")).clicked() { self.apply_update(); }
                    if !u.page.is_empty() { link_button(ui, "What's new", &u.page); }
                    if u.sha256.is_none() { ui.label(RichText::new("no checksum published, so it can't auto-install").weak()); }
                });
                if let Some(n) = &self.update_note { ui.label(n); }
            });
        }
        if let Some(n) = self.notice.clone() {
            egui::Panel::top("notice").frame(banner_frame(warn())).show_inside(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(n).strong());
                    if ui.button("Open Game Doctor").clicked() { self.tab = Tab::Game; self.notice = None; }
                    if ui.button("Dismiss").clicked() { self.notice = None; }
                });
            });
        }

        egui::Panel::left("nav").resizable(false).default_size(214.0).frame(egui::Frame::new().fill(nav_bg()).inner_margin(14)).show_inside(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Pitcrew").size(26.0).strong().color(accent_light()));
                ui.label(RichText::new(format!("v{}", updater::VERSION)).weak().small());
            });
            ui.label(RichText::new("Honest PC tuning").weak());
            ui.add_space(14.0);
            let bad = |r: &[Rec]| r.iter().filter(|x| x.severity >= Severity::Warn).count();
            let recs_n = bad(&self.recs);
            let health_n = bad(&self.health_recs);
            nav_label(ui, "OVERVIEW");
            self.nav(ui, Tab::Overview, "Home", 0);
            nav_label(ui, "DIAGNOSE");
            self.nav(ui, Tab::Recs, "Recommendations", recs_n);
            self.nav(ui, Tab::Health, "Health", health_n);
            self.nav(ui, Tab::Game, "Game Doctor", 0);
            self.nav(ui, Tab::Live, "Live monitor", 0);
            self.nav(ui, Tab::Space, "Disk space", 0);
            nav_label(ui, "FIX");
            self.nav(ui, Tab::Tweaks, "Safe tweaks", 0);
            self.nav(ui, Tab::Startup, "Startup manager", 0);
            self.nav(ui, Tab::Community, "Community fixes", 0);
            self.nav(ui, Tab::Drivers, "Drivers", 0);
            nav_label(ui, "LEARN");
            self.nav(ui, Tab::Tools, "Tools for your PC", 0);
            self.nav(ui, Tab::Guides, "Guides", 0);

            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.add_space(4.0);
                if self.demo { ui.label(RichText::new("DEMO DATA").color(warn()).small()); }
                if let Some((name, _)) = &self.watching { ui.label(RichText::new(format!("Watching {name}")).color(good()).small()); }
                else if self.watch_settings.auto_watch { ui.label(RichText::new("Waiting for a game").weak().small()); }
                if ui.add_enabled(!self.update_busy, egui::Button::new("Check for updates")).clicked() { self.update_note = None; self.check_update(); }
                if ui.add_enabled(!self.scanning, egui::Button::new("Rescan this PC")).clicked() { self.start_scan(); }
                if self.scanning || self.update_busy { ui.spinner(); }
                if self.update.is_none() { if let Some(n) = &self.update_note { ui.label(RichText::new(n).weak().small()); } }
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(20)).show_inside(root, |ui| {
            if let Some(e) = &self.error { ui.colored_label(bad(), e); }
            let Some(si) = self.info.clone() else {
                if self.scanning { ui.add_space(40.0); ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("Reading your PC...").size(18.0)); }); }
                return;
            };
            let (title, sub) = match self.tab {
                Tab::Overview => ("Your PC".to_string(), format!("{} {}  -  {}", si.manufacturer, si.model, si.os_name())),
                Tab::Recs => ("Recommendations".into(), "What Pitcrew would change on this PC, most important first.".into()),
                Tab::Health => ("Health".into(), "What Windows has actually been logging, plus drive health and what is running.".into()),
                Tab::Game => ("Game Doctor".into(), "Watches your games and works out why one suddenly loads slowly.".into()),
                Tab::Community => ("Community fixes".into(), "Fixes people found on GitHub and forums, matched to your hardware.".into()),
                Tab::Drivers => ("Drivers".into(), "Official sources only. Nothing installs without your confirmation.".into()),
                Tab::Tools => ("Tools for your PC".into(), "Picked for your hardware and for what the checks found.".into()),
                Tab::Tweaks => ("Safe tweaks".into(), "Small, single-purpose changes. Every one can be reverted.".into()),
                Tab::Guides => ("Guides".into(), "Step by step, in plain language.".into()),
                Tab::Startup => ("Startup manager".into(), "What starts with Windows, what each entry really is, and a safe way to turn it off.".into()),
                Tab::Space => ("Disk space".into(), "Which folders are using your space. Read-only: nothing is deleted.".into()),
                Tab::Live => ("Live monitor".into(), "CPU, memory and GPU right now, with throttling warnings.".into()),
            };
            ui.label(RichText::new(title).size(26.0).strong());
            ui.label(RichText::new(sub).weak());
            ui.add_space(10.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Overview => self.overview(ui, &si),
                Tab::Recs => self.recs_tab(ui),
                Tab::Health => self.health_tab(ui, &si),
                Tab::Game => self.game_tab(ui, &si),
                Tab::Tools => self.tools_tab(ui, &si),
                Tab::Startup => self.startup_tab(ui),
                Tab::Space => self.space_tab(ui),
                Tab::Live => self.live_tab(ui),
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
    fn nav(&mut self, ui: &mut egui::Ui, tab: Tab, label: &str, badge: usize) {
        let selected = self.tab == tab;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
        if selected || resp.hovered() {
            ui.painter().rect_filled(rect, 7.0, if selected { accent() } else { pal().nav_hover });
        }
        let col = if selected { Color32::WHITE } else { pal().nav_text };
        ui.painter().text(rect.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(15.0), col);
        if badge > 0 {
            let c = rect.right_center() - egui::vec2(18.0, 0.0);
            ui.painter().circle_filled(c, 10.0, if selected { Color32::WHITE } else { warn() });
            ui.painter().text(c, egui::Align2::CENTER_CENTER, badge.to_string(), egui::FontId::proportional(12.0), if selected { Color32::from_rgb(12, 13, 18) } else { pal().chip_text });
        }
        if resp.clicked() { self.tab = tab; }
    }

    fn watch_status(&mut self, ui: &mut egui::Ui, compact: bool) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Game watching").strong());
                if self.watch_settings.auto_watch { chip(ui, "ON", good()); } else { chip(ui, "OFF", muted()); }
            });
            if let Some((name, sm)) = &self.watching {
                let secs = sm.t as u64;
                ui.label(RichText::new(format!("Watching {name}  -  {}:{:02}", secs / 60, secs % 60)).color(good()).strong());
                ui.label(format!("game {:.1} cores, {:.1} GB RAM, reading {:.0} MB/s, {:.1} GB RAM free", sm.cores, sm.ram_mb / 1024.0, sm.read_mbs, sm.free_ram_mb / 1024.0));
            } else if self.watch_settings.auto_watch {
                ui.label("Waiting for a game to start. Pitcrew measures how each game loads and tells you when it gets slower than your usual.");
            } else {
                ui.label("Turned off. Turn it on in Game Doctor to have loading times tracked automatically.");
            }
            if compact {
                if let Some((s, v)) = &self.last_session {
                    let load = s.load_secs.map(|l| format!("{l:.0} s to load")).unwrap_or_else(|| "no load measured".into());
                    ui.label(RichText::new(format!("Last: {}  -  {load}{}", s.name, if v.slower { "  (slower than usual)" } else { "" })).weak());
                }
                if ui.link("Open Game Doctor").clicked() { self.tab = Tab::Game; }
            }
        });
    }

    fn overview(&mut self, ui: &mut egui::Ui, si: &SystemInfo) {
        let mut all: Vec<Rec> = self.recs.iter().chain(self.health_recs.iter()).cloned().collect();
        all.sort_by(|a, b| b.severity.cmp(&a.severity));
        let count = |s: Severity| all.iter().filter(|r| r.severity == s).count();
        let (imp, warns, tip) = (count(Severity::Important), count(Severity::Warn), count(Severity::Tip));
        let serious = imp + warns;

        card(ui, |ui| {
            ui.set_width(ui.available_width());
            if serious == 0 {
                ui.label(RichText::new("Looking good").size(26.0).strong().color(good()));
                ui.label("No serious problems found.");
            } else {
                let col = if imp > 0 { bad() } else { warn() };
                ui.label(RichText::new(format!("{serious} thing{} worth fixing", if serious == 1 { "" } else { "s" })).size(26.0).strong().color(col));
                ui.label(format!("{imp} important, {warns} warning{}, {tip} tip{}", if warns == 1 { "" } else { "s" }, if tip == 1 { "" } else { "s" }));
            }
            if self.health.is_none() && self.error.is_none() {
                ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("Still reading Windows' logs...").weak()); });
            }
        });

        let top: Vec<Rec> = all.iter().filter(|r| r.severity >= Severity::Warn).take(3).cloned().collect();
        if !top.is_empty() {
            ui.label(RichText::new("Fix these first").size(18.0).strong());
            if let Some((t, g)) = show_recs(ui, &top, &self.tweak_on) { self.tab = t; if let Some(g) = g { self.guide = g; } }
            if all.len() > top.len() && ui.link(format!("See all {} findings", all.len())).clicked() { self.tab = Tab::Recs; }
            ui.add_space(8.0);
        }

        self.watch_status(ui, true);

        ui.label(RichText::new("This PC").size(18.0).strong());
        let gpu = si.gpus.iter().map(|g| g.name.clone()).collect::<Vec<_>>().join(", ");
        let ram_note = if si.ram_rated_mhz > 0 && si.ram_running_mhz > 0 && si.ram_running_mhz + 100 < si.ram_rated_mhz { Some(warn()) } else { None };
        let free_frac = if si.sys_size_gb > 0.0 { (si.sys_free_gb / si.sys_size_gb) as f32 } else { 1.0 };
        let disk_col = if si.sys_free_gb < 5.0 || free_frac < 0.05 { bad() } else if si.sys_free_gb < 20.0 || free_frac < 0.10 { warn() } else { good() };
        ui.columns(3, |c| {
            stat_card(&mut c[0], "PROCESSOR", &si.cpu_name, &format!("{} cores / {} threads", si.cores, si.threads), None, None);
            stat_card(&mut c[1], "MEMORY", &format!("{:.0} GB", si.ram_gb.round()), &format!("running {} MHz, rated {} MHz", si.ram_running_mhz, si.ram_rated_mhz), None, ram_note);
            stat_card(&mut c[2], "GRAPHICS", &gpu, &si.gpus.first().map(|g| format!("driver {}", if g.driver_date.is_empty() { "date unknown" } else { &g.driver_date })).unwrap_or_default(), None, None);
        });
        ui.add_space(8.0);
        ui.columns(3, |c| {
            stat_card(&mut c[0], "WINDOWS DRIVE", &format!("{} - {:.0} GB free", if si.sys_drive_media.is_empty() { "drive" } else { &si.sys_drive_media }, si.sys_free_gb),
                &format!("of {:.0} GB", si.sys_size_gb), Some(((1.0 - free_frac).clamp(0.0, 1.0), disk_col)), None);
            stat_card(&mut c[1], "WINDOWS", si.os_name(), &format!("build {}  -  power plan: {}", si.os_build, si.power_plan_name()), None, None);
            stat_card(&mut c[2], "STARTUP", &format!("{} programs", si.startup.len()), if si.startup.len() > 12 { "more than you likely need" } else { "looks reasonable" }, None, if si.startup.len() > 12 { Some(warn()) } else { None });
        });
        ui.add_space(10.0);
        ui.label(RichText::new("Everything stays on this PC. Driver installs only come from Windows Update or approved vendor packages, and always ask first.").weak().small());
    }

    fn recs_tab(&mut self, ui: &mut egui::Ui) {
        if self.recs.is_empty() { ui.label("Nothing to flag. This PC looks well set up."); }
        if let Some((t, g)) = show_recs(ui, &self.recs, &self.tweak_on) { self.tab = t; if let Some(g) = g { self.guide = g; } }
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
            card(ui, |ui| {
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
        // Show what is already on first-hand, so nothing is offered that is already done.
        let mut order: Vec<&tweaks::Tweak> = tweaks::TWEAKS.iter().collect();
        order.sort_by_key(|t| self.tweak_on.iter().any(|x| x == t.id));
        for t in order {
            let by_us = self.applied.iter().any(|a| a == t.id);
            let already = !by_us && self.tweak_on.iter().any(|a| a == t.id);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t.name).strong());
                    if by_us { chip(ui, "APPLIED BY PITCREW", good()); }
                    else if already { chip(ui, "ALREADY ON", good()); }
                    if !t.reversible { chip(ui, "CANNOT BE UNDONE", bad()); }
                });
                ui.label(t.description);
                if already { ui.label(RichText::new("This PC is already set this way (by you, Windows or another tool), so there is nothing to do. Pitcrew didn't make the change, so it won't undo it either.").weak()); }
                ui.horizontal(|ui| {
                    if !already && ui.add_enabled(!self.busy && !by_us, egui::Button::new(if t.reversible { "Apply" } else { "Run" })).clicked() { action = Some((t.id, true)); }
                    if t.reversible && by_us && ui.add_enabled(!self.busy, egui::Button::new("Revert")).clicked() { action = Some((t.id, false)); }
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
            card(ui, |ui| {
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
                    if let Some(t) = f.tweak { if self.tweak_on.iter().any(|x| x == t) { chip(ui, "ALREADY ON", good()); } else if ui.button("Go to tweak").clicked() { go_tweaks = true; } }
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
            if !self.started_text.trim().is_empty() && self.started_day().is_none() { ui.colored_label(bad(), "use the form 2026-11-25"); }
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
        if let Some((t, g)) = show_recs(ui, &self.health_recs, &self.tweak_on) { self.tab = t; if let Some(g) = g { self.guide = g; } }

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

    fn watch_section(&mut self, ui: &mut egui::Ui) {
        self.watch_status(ui, false);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = false;
            if ui.checkbox(&mut self.watch_settings.auto_watch, "Watch for games automatically while Pitcrew is open").changed() {
                self.watch_shared.enabled.store(self.watch_settings.auto_watch, Ordering::Relaxed);
                changed = true;
            }
            ui.label(RichText::new("Games are recognised by where they are installed (Steam, Epic, GOG, Riot, Xbox, EA, Ubisoft, Nexon). It reads process names, CPU, memory and disk activity. Nothing is recorded outside this PC.").weak().small());
            ui.horizontal(|ui| {
                ui.label("Also watch these programs:");
                let r = ui.add(egui::TextEdit::singleline(&mut self.extra_text).hint_text("e.g. maplestory, blender").desired_width(260.0));
                if r.lost_focus() {
                    self.watch_settings.extra = self.extra_text.split(',').map(|x| x.trim().to_string()).filter(|x| x.len() >= 3).collect();
                    if let Ok(mut e) = self.watch_shared.extra.lock() { *e = self.watch_settings.extra.clone(); }
                    changed = true;
                }
            });
            if changed { watch::save_settings(&self.watch_settings); }
        });

        if let Some((sum, verdict)) = self.last_session.clone() {
            let mut goto = None;
            let mut rerun = false;
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Last session: {}  -  {}", sum.name, util::date_from_unix(sum.start_unix))).size(17.0).strong());
                let load = sum.load_secs.map(|l| format!("loaded in {l:.0} s, reading {:.1} GB", sum.load_read_mb / 1024.0)).unwrap_or_else(|| "no loading phase measured".into());
                ui.label(format!("{load}; ran {:.0} min; peak {:.1} GB RAM", sum.duration_s / 60.0, sum.peak_ram_mb / 1024.0));
                if let Some(b) = verdict.baseline_secs { ui.label(RichText::new(format!("Your usual: about {b:.0} s (from {} earlier sessions)", verdict.previous_sessions)).weak()); }
                ui.add_space(6.0);
                goto = show_recs(ui, &verdict.recs, &self.tweak_on);
                if verdict.slower {
                    ui.add_space(4.0);
                    match (verdict.last_good_unix, &self.health) {
                        (Some(good), Some(h)) => {
                            let day = good.div_euclid(86400);
                            let since = health::changes_since(&h.changes, day);
                            ui.label(RichText::new(format!("What changed since your last normal session ({})", util::date_from_unix(good))).strong());
                            if since.is_empty() {
                                ui.label("Nothing was installed or updated on this PC since then, so the cause may be outside it. For an online game, check whether its servers or a patch are the problem.");
                            }
                            for c in since { ui.label(format!("{}  -  {}  -  {}", c.date, c.kind, c.what)); }
                        }
                        _ => { ui.label(RichText::new("Still reading the recent-changes list...").weak()); }
                    }
                }
                ui.add_space(6.0);
                if ui.add_enabled(!self.game_busy, egui::Button::new(format!("Run the full check on {}", sum.name))).clicked() { rerun = true; }
            });
            if let Some((t, g)) = goto { self.tab = t; if let Some(g) = g { self.guide = g; } }
            if rerun { self.game_query = sum.name.clone(); self.error = None; self.run_game(); }
        }

        if !self.history.is_empty() {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Recent sessions").strong());
                egui::Grid::new("history").num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                    for h in self.history.iter().rev().take(8) {
                        ui.label(util::date_from_unix(h.start_unix));
                        ui.label(&h.name);
                        ui.label(h.load_secs.map(|l| format!("load {l:.0} s")).unwrap_or_else(|| "load not measured".into()));
                        ui.label(format!("ran {:.0} min", h.duration_s / 60.0));
                        ui.end_row();
                    }
                });
            });
        }
        self.deep_section(ui);
        ui.label(RichText::new("Check one program now").size(18.0).strong());
        ui.add_space(4.0);
    }

    fn deep_section(&mut self, ui: &mut egui::Ui) {
        let mut save = false;
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("See what the game itself is doing").size(17.0).strong());
                chip(ui, "EXPERIMENTAL", warn());
            });
            ui.label("Normally Pitcrew can only see what the PC does around a game. This reads Windows' own performance data for the game's process (GPU use, video memory, its busiest CPU thread, disk and memory pressure), names the bottleneck with the numbers that prove it, and can record real frame times. Run it again after a change to get a measured before/after.");
            if ui.checkbox(&mut self.watch_settings.experimental, "Enable experimental deep capture").changed() { save = true; }
            if self.watch_settings.experimental {
                ui.label(RichText::new("Pitcrew never injects code into the game or reads its memory. Even so, some online games' anti-cheat is strict about any monitoring tool. If the game has one, check its rules first. Use at your own risk.").color(warn()).small());
                if ui.checkbox(&mut self.watch_settings.presentmon, "Also record real frame times (FPS, 1% lows, stutters)").changed() { save = true; }
                if self.watch_settings.presentmon {
                    ui.label(RichText::new("Uses PresentMon (Intel, open source, MIT). It is downloaded once from github.com/GameTechDev/PresentMon, checked against the SHA-256 GitHub publishes, and needs 'Run as administrator'.").weak().small());
                }
                let target = self.watching.as_ref().map(|(n, _)| n.clone()).unwrap_or_else(|| self.game_query.trim().to_string());
                ui.horizontal(|ui| {
                    ui.label("Program:");
                    if let Some((n, _)) = &self.watching { ui.label(RichText::new(format!("{n} (running now)")).color(good())); }
                    else { ui.add(egui::TextEdit::singleline(&mut self.game_query).hint_text("e.g. MapleStory").desired_width(200.0)); }
                    let can = !self.deep_busy && target.len() >= 2;
                    if ui.add_enabled(can, egui::Button::new(format!("Capture {} seconds", deep::DEFAULT_SECS))).clicked() { self.run_deep(game::clean_query(&target).unwrap_or(target.clone())); }
                    if self.deep_busy { ui.spinner(); ui.label("Capturing... keep playing normally (about a minute)"); }
                });
                ui.label(RichText::new("Start the game first and capture while the problem is happening, for example on the loading screen or in the laggy area.").weak().small());
            }
        });
        if save { watch::save_settings(&self.watch_settings); }

        if let Some((rep, verdict, cmp)) = self.deep_result.clone() {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                let col = match verdict.kind { deep::Kind::NotThePc => good(), deep::Kind::Unclear => muted(), _ => warn() };
                ui.label(RichText::new(format!("{}: {}", rep.game, verdict.headline)).size(19.0).strong().color(col));
                for e in &verdict.evidence { ui.label(RichText::new(e).weak()); }
                ui.add_space(4.0);
                for a in &verdict.advice { ui.label(format!("-  {a}")); }
                if let Some(fr) = &rep.frames {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Frame times").strong());
                    if !fr.app.is_empty() { ui.label(RichText::new(format!("Measured from {}. If that isn't your game, tell me its name in Game Doctor's extra-games box.", fr.app)).weak().small()); }
                    ui.label(format!("{:.0} FPS average, {:.0} FPS 1% low, {:.0} FPS 0.1% low. Worst frame {:.0} ms. {} stutter{} (frames more than 2.5x the usual) in {} frames.",
                        fr.avg_fps, fr.low1_fps, fr.low01_fps, fr.worst_ms, fr.stutters, if fr.stutters == 1 { "" } else { "s" }, fr.frames));
                } else if let Some(n) = &rep.frame_note { ui.add_space(4.0); ui.label(RichText::new(format!("No frame times: {n}")).color(warn())); }
                if let Some(c) = &rep.counters {
                    ui.add_space(6.0);
                    ui.label(RichText::new("What the game was using").strong());
                    ui.label(format!("GPU {:.0}% busy (peak {:.0}%), video memory {:.1} GB, busiest CPU thread {:.0}% of a core, whole game {:.1} cores, disk {:.0}% busy, {:.1} GB RAM free, {:.0} hard faults/s.",
                        c.gpu_pct, c.gpu_pct_peak, c.vram_mb / 1024.0, c.main_thread_pct, c.cores, c.disk_busy_pct, c.free_ram_mb / 1024.0, c.pages_in_per_s));
                }
                if let Some(t) = &cmp { ui.add_space(6.0); ui.label(RichText::new("Compared with your last capture").strong()); ui.label(t); }
                else if rep.frames.is_some() { ui.add_space(6.0); ui.label(RichText::new("This is your first frame-time capture of this game. Change something, capture again, and Pitcrew shows the measured difference.").weak()); }
            });
        }
    }

    fn game_tab(&mut self, ui: &mut egui::Ui, _si: &SystemInfo) {
        self.watch_section(ui);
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
        if let Some((t, g)) = show_recs(ui, &self.game_recs, &self.tweak_on) { self.tab = t; if let Some(g) = g { self.guide = g; } }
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
            card(ui, |ui| {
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

fn default_root() -> String {
    if cfg!(windows) { format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())) } else { "/".into() }
}

fn spark(ui: &mut egui::Ui, data: &std::collections::VecDeque<f32>, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 6.0, pal().bg);
    if data.len() < 2 { return; }
    let n = monitor::HISTORY as f32 - 1.0;
    let off = monitor::HISTORY - data.len();
    let pts: Vec<egui::Pos2> = data.iter().enumerate().map(|(i, v)| {
        let x = rect.left() + rect.width() * (off + i) as f32 / n;
        let y = rect.bottom() - 3.0 - (rect.height() - 6.0) * (v.clamp(0.0, 100.0) / 100.0);
        egui::pos2(x, y)
    }).collect();
    ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.8, col)));
}

impl App {
    // ---------------- Startup manager ----------------
    fn load_startup(&mut self) {
        self.startup_busy = true;
        let (tx, ctx, demo) = (self.tx.clone(), self.ctx.clone(), self.demo);
        std::thread::spawn(move || { let _ = tx.send(Msg::Startup(startup::scan(demo))); ctx.request_repaint(); });
    }

    fn startup_action(&mut self, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        self.startup_busy = true;
        let (tx, ctx, demo) = (self.tx.clone(), self.ctx.clone(), self.demo);
        std::thread::spawn(move || {
            let r = if demo { Err("this is demo data, so nothing was changed.".to_string()) } else { f() };
            let _ = tx.send(Msg::StartupDone(r));
            ctx.request_repaint();
        });
    }

    fn startup_tab(&mut self, ui: &mut egui::Ui) {
        if self.startup.is_none() && !self.startup_busy { self.load_startup(); }
        let Some(st) = self.startup.clone() else { ui.horizontal(|ui| { ui.spinner(); ui.label("Reading what starts with Windows..."); }); return; };
        ui.label("Turning an entry off uses the same switch as Task Manager, so nothing is deleted and you can turn it back on. Removing an entry is only offered for ones that do nothing, and it is backed up first.");
        if let Some(n) = &self.startup_note { ui.colored_label(info(), n); }
        ui.add_space(6.0);
        let mut order: Vec<(startup::Entry, startup::Verdict)> = st.entries.iter().map(|e| (e.clone(), startup::classify(e))).collect();
        order.sort_by_key(|(e, v)| (matches!(v.kind, startup::Kind::Normal), !e.enabled, e.name.to_lowercase()));
        let (mut todo_toggle, mut todo_remove): (Option<(String, String, bool)>, Option<(String, String)>) = (None, None);
        for (e, v) in &order {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&e.name).strong());
                    match v.kind {
                        startup::Kind::NotACommand => chip(ui, "DATA, NOT A PROGRAM", info()),
                        startup::Kind::Missing => chip(ui, "FILE MISSING", warn()),
                        startup::Kind::Check => chip(ui, "CHECK THIS", bad()),
                        startup::Kind::Normal => {}
                    }
                    if !e.enabled { chip(ui, "OFF", muted()); }
                    ui.label(RichText::new(match e.scope.as_str() { "User" => "this user", "Machine" => "all users", _ => "all users (32-bit)" }).weak().small());
                });
                ui.label(RichText::new(&e.data).monospace().small().weak());
                ui.label(&v.note);
                ui.horizontal(|ui| {
                    let can_toggle = v.kind != startup::Kind::NotACommand;
                    if can_toggle {
                        let label = if e.enabled { "Turn off" } else { "Turn on" };
                        if ui.add_enabled(!self.startup_busy, egui::Button::new(label)).clicked() { todo_toggle = Some((e.scope.clone(), e.name.clone(), !e.enabled)); }
                    }
                    if v.kind != startup::Kind::Normal && ui.add_enabled(!self.startup_busy, egui::Button::new("Remove (backed up)")).clicked() { todo_remove = Some((e.scope.clone(), e.name.clone())); }
                    if e.scope != "User" { ui.label(RichText::new("needs Run as administrator").weak().small()); }
                });
            });
        }
        if let Some((sc, nm, en)) = todo_toggle { self.startup_action(move || startup::set_enabled(&sc, &nm, en)); }
        if let Some((sc, nm)) = todo_remove { self.startup_action(move || startup::remove(&sc, &nm)); }
        if !st.removed.is_empty() {
            ui.add_space(6.0);
            ui.heading("Removed by Pitcrew");
            let mut restore: Option<(String, String)> = None;
            for r in &st.removed {
                card(ui, |ui| { ui.horizontal(|ui| { ui.label(RichText::new(&r.name).strong()); ui.label(RichText::new(&r.data).monospace().small().weak());
                    if ui.add_enabled(!self.startup_busy, egui::Button::new("Restore")).clicked() { restore = Some((r.scope.clone(), r.name.clone())); } }); });
            }
            if let Some((sc, nm)) = restore { self.startup_action(move || startup::restore(&sc, &nm)); }
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Not listed here: programs that start from scheduled tasks, services or the Startup folder. Autoruns from Microsoft shows those too.").weak().small());
    }

    // ---------------- Disk space ----------------
    fn start_space(&mut self, root: PathBuf) {
        if self.space_busy { return; }
        self.space_busy = true;
        self.space_err = None;
        let prog = Arc::new(diskmap::Progress::default());
        self.space_prog = prog.clone();
        let (tx, ctx, demo) = (self.tx.clone(), self.ctx.clone(), self.demo);
        std::thread::spawn(move || {
            let r = if demo { Ok(diskmap::demo()) } else { diskmap::scan(&root, &prog).map(|v| (root, v)) };
            let _ = tx.send(Msg::Space(r));
            ctx.request_repaint();
        });
    }

    fn space_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Pick a drive or folder and Pitcrew adds up what is inside each folder. Click a folder to look inside it. Sizes skip anything Windows denies without administrator rights, so the total can be a little under what Explorer shows.");
        ui.add_space(4.0);
        let mut go: Option<PathBuf> = None;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.space_input).desired_width(360.0));
            if ui.add_enabled(!self.space_busy, egui::Button::new("Scan")).clicked() { go = Some(PathBuf::from(self.space_input.trim())); }
            if let Some(parent) = self.space_root.as_ref().and_then(|r| r.parent()).map(|p| p.to_path_buf()) {
                if ui.add_enabled(!self.space_busy, egui::Button::new("Up one level")).clicked() { go = Some(parent); }
            }
            if self.space_busy {
                ui.spinner();
                ui.label(format!("{} files, {}", self.space_prog.files.load(Ordering::Relaxed), diskmap::human(self.space_prog.bytes.load(Ordering::Relaxed))));
                if ui.button("Cancel").clicked() { self.space_prog.cancel.store(true, Ordering::Relaxed); }
                self.ctx.request_repaint_after(Duration::from_millis(300));
            }
        });
        if let Some(e) = &self.space_err { ui.colored_label(bad(), e); }
        if self.space.is_none() && !self.space_busy && self.space_err.is_none() {
            ui.add_space(8.0);
            ui.label(RichText::new("Start with your Windows drive. A full scan of a big drive can take a minute or two; you can cancel any time.").weak());
            if ui.button(format!("Scan {}", default_root())).clicked() { go = Some(PathBuf::from(default_root())); }
        }
        if let Some(list) = self.space.clone() {
            let total: u64 = list.iter().map(|e| e.bytes).sum();
            let max = list.first().map(|e| e.bytes).unwrap_or(1).max(1);
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{}  -  {} counted", self.space_root.as_ref().map(|p| p.display().to_string()).unwrap_or_default(), diskmap::human(total))).strong());
            for e in list.iter().take(40) {
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(e.bytes as f32 / max as f32).desired_width(160.0).fill(if e.is_dir { accent() } else { muted() }));
                    ui.label(RichText::new(format!("{:>9}", diskmap::human(e.bytes))).monospace());
                    let name = e.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| e.path.display().to_string());
                    if e.is_dir {
                        if ui.add_enabled(!self.space_busy, egui::Link::new(name)).clicked() { go = Some(e.path.clone()); }
                    } else { ui.label(name); }
                    if ui.small_button("Show").on_hover_text("Open in the file manager").clicked() { util::open_target(&e.path.parent().unwrap_or(&e.path).to_string_lossy()); }
                });
            }
            if list.len() > 40 { ui.label(RichText::new(format!("...and {} smaller items", list.len() - 40)).weak().small()); }
        }
        if let Some(p) = go { self.start_space(p); }
    }

    // ---------------- Live monitor ----------------
    fn live_tick(&mut self) {
        let due = self.mon_last.map_or(true, |t| t.elapsed() >= Duration::from_millis(1000));
        if !due { return; }
        self.mon_last = Some(Instant::now());
        self.mon_step += 1;
        if self.demo {
            self.mon_live = monitor::demo_live(self.mon_step);
        } else {
            if self.mon_sys.is_none() { self.mon_sys = sysinfo::System::new().ok(); }
            if let Some(sys) = self.mon_sys.as_mut() {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                self.mon_live.cpu_pct = sys.global_cpu_usage();
                self.mon_live.ram_total_mb = sys.total_memory() as f32 / 1_048_576.0;
                self.mon_live.ram_used_mb = (sys.total_memory() - sys.available_memory()) as f32 / 1_048_576.0;
            }
            let gpu_due = self.mon_gpu_last.map_or(true, |t| t.elapsed() >= Duration::from_secs(2));
            if gpu_due && !self.mon_gpu_busy {
                self.mon_gpu_last = Some(Instant::now());
                self.mon_gpu_busy = true;
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || { let _ = tx.send(Msg::MonGpu(monitor::read_nvidia())); ctx.request_repaint(); });
            }
        }
        let l = self.mon_live.clone();
        self.mon_hist.add(&l);
    }

    fn live_tab(&mut self, ui: &mut egui::Ui) {
        self.live_tick();
        self.ctx.request_repaint_after(Duration::from_millis(1000));
        let l = self.mon_live.clone();
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("CPU  {:.0}%", l.cpu_pct)).strong());
            spark(ui, &self.mon_hist.cpu, accent());
            ui.label(RichText::new("This is the average over all cores. A game limited by one busy core can be slow while this looks low; Game Doctor's deep capture finds that.").weak().small());
        });
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Memory  {:.1} of {:.1} GB used", l.ram_used_mb / 1024.0, l.ram_total_mb / 1024.0)).strong());
            spark(ui, &self.mon_hist.ram, info());
        });
        match &l.gpu {
            Some(g) => card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("GPU  {:.0}%   {}", g.util_pct, g.name)).strong());
                spark(ui, &self.mon_hist.gpu, good());
                let mut bits = vec![];
                if let Some(t) = g.temp_c { bits.push(format!("{t:.0} C")); }
                if let Some(c) = g.clock_mhz { bits.push(format!("{c:.0} MHz")); }
                if let Some(w) = g.power_w { bits.push(format!("{w:.0} W")); }
                if g.vram_total_mb > 0.0 { bits.push(format!("video memory {:.1} of {:.1} GB", g.vram_used_mb / 1024.0, g.vram_total_mb / 1024.0)); }
                ui.label(bits.join("   |   "));
                for r in &g.throttle { ui.colored_label(warn(), r); }
                if g.throttle.is_empty() { ui.label(RichText::new("No throttling reported.").weak().small()); }
                if g.vram_total_mb > 0.0 && g.vram_used_mb / g.vram_total_mb > 0.92 { ui.colored_label(warn(), "Video memory is nearly full. Lower texture quality; spilling into system RAM causes stutter."); }
            }),
            None => card(ui, |ui| { ui.label(RichText::new("GPU").strong()); ui.label(RichText::new("No GPU readings. Pitcrew reads NVIDIA cards through nvidia-smi (installed with the NVIDIA driver). AMD and Intel GPU live stats aren't available to Pitcrew yet.").weak()); }),
        };
        ui.label(RichText::new("CPU temperature isn't shown: Windows doesn't give it to normal programs. Tools like HWiNFO read it with a kernel driver, which Pitcrew deliberately doesn't install.").weak().small());
        ui.add_space(4.0);
        ui.label(RichText::new("How to read it while a game runs: GPU near 100% means the graphics card is the limit (lower resolution or settings). GPU well under 100% with the game still slow points at the CPU, memory or the drive.").small());
    }
}
