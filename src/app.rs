use crate::autotune;
use crate::catalog::{self, Cat, Evidence, Risk};
use crate::community;
use crate::gameicons;
use crate::overlay;
use crate::stream;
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
use crate::recipes;
use crate::rules::{self, Confidence, Rec, Severity};
use crate::scan;
use crate::tweaks;
use crate::util;
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::collections::HashMap;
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
    CatState(Vec<String>),
    CatDone(Result<String, String>),
    Admin(bool),
    FirstLook(String, Result<GameReport, String>),
    IconsReady,
    Latency(Result<monitor::Latency, String>),
}

fn tab_from_name(n: Option<&str>) -> Tab {
    match n.unwrap_or("") {
        "recs" => Tab::Recs, "health" => Tab::Health, "game" => Tab::Game, "community" => Tab::Community, "drivers" => Tab::Drivers,
        "tools" => Tab::Tools, "tweaks" => Tab::Tweaks, "guides" => Tab::Guides,
        "startup" => Tab::Startup, "space" => Tab::Space, "live" => Tab::Live, "overview" => Tab::Overview, "catalog" => Tab::Tweaks, _ => Tab::Tune,
    }
}

#[derive(Clone)]
enum Install { WindowsUpdate, Winget(&'static str, &'static str) }

#[derive(PartialEq, Clone, Copy)]
enum Tab { Tune, Overview, Recs, Health, Game, Community, Drivers, Tools, Tweaks, Guides, Startup, Space, Live }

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
    game_pid: Option<u32>,
    game_path: String,
    live: Option<stream::Stream>,
    overlay: Option<overlay::Overlay>,
    overlay_right: bool,
    tuner: Option<autotune::Tuner>,
    tune_secs: f64,
    cat_on: Vec<String>,
    cat_applied: Vec<String>,
    cat_busy: bool,
    cat_filter: Option<Cat>,
    cat_search: String,
    cat_note: Option<String>,
    cat_confirm: Option<String>,
    is_admin: Option<bool>,
    icons: HashMap<String, Option<egui::TextureHandle>>,
    icons_asked: usize,
    first_look: Option<(String, Result<GameReport, String>)>,
    pick_game: Option<String>,
    logo: Option<egui::TextureHandle>,
    cat_inflight: Option<(String, bool)>,
    pending_reboot: Vec<String>,
    pending_game: Vec<String>,
    pending_hidden: bool,
    restart_confirm: bool,
    lat_busy: bool,
    lat: Option<Result<monitor::Latency, String>>,
    gains: HashMap<String, (f64, f64, String)>,
    gains_at: Option<Instant>,
    sort_by_gain: bool,
    for_me: bool,
    welcome_step: u8,
    quick_queue: Vec<String>,
}

impl App {
    pub fn new(demo: bool, no_update_check: bool, start_tab: Option<&str>, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        theme(&ctx);
        let mut settings = watch::load_settings();
        if demo { settings.experimental = true; settings.presentmon = true; settings.onboarded = start_tab != Some("welcome"); }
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
            game_pid: None, game_path: if demo { r"C:\Nexon\Library\maplestory\appdata\MapleStory.exe".into() } else { String::new() },
            live: if demo { Some(stream::Stream::demo()) } else { None },
            overlay: None, overlay_right: true, tuner: None, tune_secs: 10.0,
            cat_on: if demo { vec!["power_high".into(), "g_hags".into(), "wu_activity".into()] } else { vec![] }, cat_applied: if demo { vec!["game_mode".into()] } else { catalog::applied() },
            cat_busy: false, cat_filter: None, cat_search: String::new(), cat_note: None, cat_confirm: None,
            is_admin: if demo { Some(true) } else { None }, icons: HashMap::new(), icons_asked: 0, first_look: None, pick_game: None, logo: None,
            cat_inflight: None, pending_reboot: if demo { vec!["g_hags".into()] } else { load_pending() }, pending_game: vec![], pending_hidden: false, restart_confirm: false, lat_busy: false, lat: None,
            gains: HashMap::new(), gains_at: None, sort_by_gain: true, for_me: false, welcome_step: 0, quick_queue: vec![],
        };
        app.start_scan();
        if !demo {
            let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Admin(install::is_admin()));
                let _ = tx.send(Msg::CatState(catalog::check_all(&catalog::all(), "")));
                ctx.request_repaint();
            });
        } else { app.watching = Some(("MapleStory".into(), watch::Sample::default())); app.run_first_look("MapleStory"); }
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
                Msg::CatState(v) => self.cat_on = v,
                Msg::CatDone(r) => { self.cat_busy = false; self.note_restart(r.is_ok()); self.cat_note = Some(match r { Ok(m) => m, Err(e) => format!("Couldn't do that: {e}") }); self.cat_applied = catalog::applied(); self.refresh_cat_state();
                    if !self.quick_queue.is_empty() { let next = self.quick_queue.remove(0); self.cat_apply(next, false); } }
                Msg::Admin(a) => { self.is_admin = Some(a); if a { self.restart_stream(); } }
                Msg::FirstLook(name, r) => self.first_look = Some((name, r)),
                Msg::Latency(r) => { self.lat_busy = false; self.lat = Some(r); }
                Msg::IconsReady => self.icons.retain(|_, v| v.is_some()),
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
                    watch::Event::Retarget { pid } => { self.game_pid = Some(pid); self.restart_stream(); }
                    watch::Event::Started { name, path, pid } => {
                        self.game_pid = Some(pid); self.game_path = path; self.restart_stream(); self.pending_game.clear();
                        let first_time = !self.history.iter().any(|h| h.name.eq_ignore_ascii_case(&name));
                        if first_time { self.run_first_look(&name); }
                        self.watching = Some((name, watch::Sample::default())); self.notice = None; }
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
            ui.horizontal_wrapped(|ui| {
                chip(ui, &format!("{:?}", r.severity).to_uppercase(), sev_color(r.severity));
                ui.label(RichText::new(&r.title).strong());
                let c = match r.confidence { Confidence::High => "high confidence", Confidence::Medium => "medium confidence", Confidence::Low => "low confidence" };
                ui.label(RichText::new(c).weak().small());
            });
            ui.label(&r.detail);
            if let Some(t) = &r.tradeoff { ui.label(RichText::new(format!("Trade-off: {t}")).color(warn())); }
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
        if let Some(o) = &self.overlay { overlay::show(root.ctx(), o.data.clone(), self.overlay_right); root.ctx().request_repaint_after(Duration::from_millis(1000)); }
        if self.tuner.is_some() { root.ctx().request_repaint_after(Duration::from_millis(400)); }

        if !self.watch_settings.onboarded { self.welcome(root); return; }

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

        if !self.pending_reboot.is_empty() && !self.pending_hidden {
            let names: Vec<String> = self.pending_reboot.iter().filter_map(|id| catalog::find(id).map(|t| t.name)).collect();
            egui::Panel::top("restart").frame(banner_frame(warn())).show_inside(root, |ui| {
                ui.label(RichText::new(format!("Restart the PC to finish {} change{}", names.len(), if names.len() == 1 { "" } else { "s" })).strong());
                ui.label(RichText::new(names.join(", ")).small());
                ui.horizontal(|ui| {
                    if ui.button("Restart now").clicked() { self.restart_confirm = true; }
                    if ui.button("Later").clicked() { self.pending_hidden = true; }
                });
            });
        }
        if self.restart_confirm {
            let ctx = root.ctx().clone();
            let mut open = true;
            egui::Window::new("Restart the PC now?").collapsible(false).resizable(false).open(&mut open).show(&ctx, |ui| {
                ui.label("Save anything you're working on first. Windows restarts 10 seconds after you click Restart.");
                ui.horizontal(|ui| {
                    if ui.button("Restart").clicked() { if !self.demo { util::restart_pc(); } self.restart_confirm = false; }
                    if ui.button("Cancel").clicked() { self.restart_confirm = false; }
                });
            });
            if !open { self.restart_confirm = false; }
        }
        egui::Panel::top("bar").frame(egui::Frame::new().fill(nav_bg()).inner_margin(egui::Margin::symmetric(12, 8))).show_inside(root, |ui| {
            ui.horizontal(|ui| {
                if self.logo.is_none() { self.logo = png_texture(ui.ctx(), "pitcrew-logo", include_bytes!("../assets/pitcrew.png")); }
                if let Some(t) = &self.logo { ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(22.0, 22.0))); }
                ui.label(RichText::new("Pitcrew").size(18.0).strong().color(accent_light()));
                if let Some((name, _)) = &self.watching { chip(ui, &format!("PLAYING {}", name.to_uppercase()), good()); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("...", |ui| {
                        if ui.add_enabled(!self.update_busy, egui::Button::new("Check for updates")).clicked() { self.update_note = None; self.check_update(); ui.close(); }
                        if ui.add_enabled(!self.scanning, egui::Button::new("Rescan this PC")).clicked() { self.start_scan(); ui.close(); }
                        if self.is_admin == Some(false) && ui.button("Restart as administrator").clicked() { util::relaunch_as_admin(); }
                        ui.label(RichText::new(format!("v{}{}", updater::VERSION, if self.demo { "  (demo data)" } else { "" })).weak().small());
                        if let Some(n) = &self.update_note { ui.label(RichText::new(n).weak().small()); }
                    });
                    let on = self.overlay.is_some();
                    if ui.add(egui::Button::selectable(on, "Overlay")).on_hover_text("Small always-on-top FPS/CPU/GPU box while you play (borderless or windowed games)").clicked() { self.toggle_overlay(); }
                    if self.scanning || self.update_busy { ui.spinner(); }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let bad_n = |r: &[Rec]| r.iter().filter(|x| x.severity >= Severity::Warn).count();
                let pc_n = bad_n(&self.recs) + bad_n(&self.health_recs);
                for (t, label) in [(Tab::Tune, "Tune".to_string()), (Tab::Tweaks, "Tweaks".to_string()), (Tab::Overview, if pc_n > 0 { format!("PC  {pc_n}") } else { "PC".into() })] {
                    if ui.add(egui::Button::selectable(self.tab == t, RichText::new(label).size(15.0))).clicked() { self.tab = t; }
                }
                let more = [(Tab::Recs, "Recommendations"), (Tab::Health, "Health"), (Tab::Game, "Game Doctor"), (Tab::Live, "Live monitor"), (Tab::Space, "Disk space"),
                    (Tab::Startup, "Startup manager"), (Tab::Community, "Community fixes"), (Tab::Drivers, "Drivers"), (Tab::Tools, "Tools"), (Tab::Guides, "Guides")];
                let in_more = more.iter().find(|(t, _)| *t == self.tab).map(|(_, l)| *l);
                ui.menu_button(RichText::new(in_more.map(|l| format!("{l} v")).unwrap_or_else(|| "More v".into())).size(15.0), |ui| {
                    for (t, l) in more { if ui.add(egui::Button::selectable(self.tab == t, l)).clicked() { self.tab = t; ui.close(); } }
                });
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(14)).show_inside(root, |ui| {
            if let Some(e) = &self.error { ui.colored_label(bad(), e); }
            let Some(si) = self.info.clone() else {
                if self.scanning { ui.add_space(40.0); ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("Reading your PC...").size(18.0)); }); }
                return;
            };
            let (title, sub) = match self.tab {
                Tab::Tune => ("Tune".to_string(), "Pick a game. Pitcrew checks it, measures it and keeps only the tweaks that make it faster.".into()),
                Tab::Overview => ("Your PC".to_string(), format!("{} {}  -  {}", si.manufacturer, si.model, si.os_name())),
                Tab::Recs => ("Recommendations".into(), "What Pitcrew would change on this PC, most important first.".into()),
                Tab::Health => ("Health".into(), "What Windows has actually been logging, plus drive health and what is running.".into()),
                Tab::Game => ("Game Doctor".into(), "Watches your games and works out why one suddenly loads slowly.".into()),
                Tab::Community => ("Community fixes".into(), "Fixes people found on GitHub and forums, matched to your hardware.".into()),
                Tab::Drivers => ("Drivers".into(), "Official sources only. Nothing installs without your confirmation.".into()),
                Tab::Tools => ("Tools for your PC".into(), "Picked for your hardware and for what the checks found.".into()),
                Tab::Tweaks => ("Tweaks".into(), format!("{} tweaks from Pitcrew and the tuning community. Each one shows what tests say and can be put back.", catalog::all().len())),
                Tab::Guides => ("Guides".into(), "Step by step, in plain language.".into()),
                Tab::Startup => ("Startup manager".into(), "What starts with Windows, what each entry really is, and a safe way to turn it off.".into()),
                Tab::Space => ("Disk space".into(), "Which folders are using your space. Read-only: nothing is deleted.".into()),
                Tab::Live => ("Live monitor".into(), "CPU, memory and GPU right now, with throttling warnings.".into()),
            };
            ui.label(RichText::new(title).size(22.0).strong());
            ui.label(RichText::new(sub).weak());
            ui.add_space(10.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Tune => self.tune_tab(ui, &si),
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
                Tab::Tweaks => self.catalog_tab(ui),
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
        let n = if ui.available_width() < 640.0 { 1 } else { 3 };
        ui.columns(n, |c| {
            stat_card(&mut c[0], "PROCESSOR", &si.cpu_name, &format!("{} cores / {} threads", si.cores, si.threads), None, None);
            stat_card(&mut c[1 % n], "MEMORY", &format!("{:.0} GB", si.ram_gb.round()), &format!("running {} MHz, rated {} MHz", si.ram_running_mhz, si.ram_rated_mhz), None, ram_note);
            stat_card(&mut c[2 % n], "GRAPHICS", &gpu, &si.gpus.first().map(|g| format!("driver {}", if g.driver_date.is_empty() { "date unknown" } else { &g.driver_date })).unwrap_or_default(), None, None);
        });
        ui.add_space(8.0);
        ui.columns(n, |c| {
            stat_card(&mut c[0], "WINDOWS DRIVE", &format!("{} - {:.0} GB free", if si.sys_drive_media.is_empty() { "drive" } else { &si.sys_drive_media }, si.sys_free_gb),
                &format!("of {:.0} GB", si.sys_size_gb), Some(((1.0 - free_frac).clamp(0.0, 1.0), disk_col)), None);
            stat_card(&mut c[1 % n], "WINDOWS", si.os_name(), &format!("build {}  -  power plan: {}", si.os_build, si.power_plan_name()), None, None);
            stat_card(&mut c[2 % n], "STARTUP", &format!("{} programs", si.startup.len()), if si.startup.len() > 12 { "more than you likely need" } else { "looks reasonable" }, None, if si.startup.len() > 12 { Some(warn()) } else { None });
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
                    ui.label(RichText::new(startup::scope_label(&e.scope)).weak().small());
                });
                ui.label(RichText::new(&e.data).monospace().small().weak());
                ui.label(&v.note);
                ui.horizontal(|ui| {
                    let can_toggle = v.kind != startup::Kind::NotACommand;
                    if can_toggle {
                        let label = if e.enabled { "Turn off" } else { "Turn on" };
                        if ui.add_enabled(!self.startup_busy, egui::Button::new(label)).clicked() { todo_toggle = Some((e.scope.clone(), e.name.clone(), !e.enabled)); }
                    }
                    if v.kind != startup::Kind::Normal && startup::is_registry(&e.scope) && ui.add_enabled(!self.startup_busy, egui::Button::new("Remove (backed up)")).clicked() { todo_remove = Some((e.scope.clone(), e.name.clone())); }
                    if !matches!(e.scope.as_str(), "User" | "Folder") { ui.label(RichText::new("needs Run as administrator").weak().small()); }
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
        ui.label(RichText::new("Covers the Run keys, both Startup folders and scheduled tasks that start at sign-in or boot (Microsoft's own tasks are hidden). Services aren't listed.").weak().small());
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
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Driver latency").strong());
            ui.label(RichText::new("Checks whether a driver is hogging the CPU with hardware events, which causes audio crackle and micro-stutter (what LatencyMon measures). Takes 10 seconds; best while the stutter is happening.").weak().small());
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.lat_busy, egui::Button::new("Check now")).clicked() {
                    self.lat_busy = true;
                    let (tx, ctx, demo) = (self.tx.clone(), self.ctx.clone(), self.demo);
                    std::thread::spawn(move || { let _ = tx.send(Msg::Latency(monitor::check_latency(demo))); ctx.request_repaint(); });
                }
                if self.lat_busy { ui.spinner(); }
            });
            match &self.lat {
                Some(Ok(l)) => { let (bad_, text) = monitor::latency_verdict(l); ui.colored_label(if bad_ { warn() } else { good() }, text); }
                Some(Err(e)) => { ui.colored_label(warn(), e); }
                None => {}
            }
        });
        ui.label(RichText::new("CPU temperature isn't shown: Windows doesn't give it to normal programs. Tools like HWiNFO read it with a kernel driver, which Pitcrew deliberately doesn't install.").weak().small());
        ui.add_space(4.0);
        ui.label(RichText::new("How to read it while a game runs: GPU near 100% means the graphics card is the limit (lower resolution or settings). GPU well under 100% with the game still slow points at the CPU, memory or the drive.").small());
    }
}

fn png_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(bytes).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
}

fn cat_icon(c: Cat) -> &'static str {
    match c { Cat::Fps => "⚡", Cat::Latency => "🖱", Cat::Loading => "💾", Cat::Security => "🔒", Cat::Privacy => "👁", Cat::Debloat => "🧹" }
}

fn evidence_col(e: Evidence) -> Color32 { match e { Evidence::Measured => good(), Evidence::Mixed => info(), Evidence::Placebo => muted(), Evidence::NotSpeed => muted() } }

/// A coloured circle with the game's first letter, for games whose icon isn't available.
fn letter_avatar(ui: &mut egui::Ui, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let col = Color32::from_rgb(80 + (h % 120) as u8, 70 + ((h / 7) % 110) as u8, 150 + ((h / 13) % 100) as u8);
    ui.painter().rect_filled(rect, 8.0, col);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, name.chars().next().unwrap_or('?').to_uppercase().to_string(), egui::FontId::proportional(size * 0.55), Color32::WHITE);
}

impl App {
    fn restart_stream(&mut self) {
        if self.demo { return; }
        self.live = None;
        let (Some(pid), Some(true)) = (self.game_pid, self.is_admin) else { self.sync_overlay(); return; };
        match stream::Stream::start(pid) {
            Ok(s) => self.live = Some(s),
            Err(e) => self.cat_note = Some(format!("Live frame capture couldn't start: {e}")),
        }
        self.sync_overlay();
    }

    fn sync_overlay(&self) {
        if let Some(o) = &self.overlay {
            if let Ok(mut src) = o.source.lock() { *src = self.live.as_ref().map(|l| l.shared.clone()); }
            if let Ok(mut d) = o.data.lock() {
                d.game = self.watching.as_ref().map(|w| w.0.clone()).unwrap_or_default();
                if self.live.is_none() && self.game_pid.is_some() && self.is_admin == Some(false) { d.note = Some("FPS needs Run as administrator".into()); }
            }
        }
    }

    fn toggle_overlay(&mut self) {
        if self.overlay.take().is_none() { self.overlay = Some(overlay::Overlay::start(self.demo)); self.sync_overlay(); }
    }

    fn refresh_cat_state(&mut self) {
        if self.demo { return; }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let dir = self.game_dir();
        std::thread::spawn(move || { let _ = tx.send(Msg::CatState(catalog::check_all(&catalog::all(), &dir))); ctx.request_repaint(); });
    }

    fn game_dir(&self) -> String { std::path::Path::new(&self.game_path).parent().map(|p| p.display().to_string()).unwrap_or_default() }

    fn run_first_look(&mut self, name: &str) {
        let (tx, ctx, demo, n) = (self.tx.clone(), self.ctx.clone(), self.demo, name.to_string());
        std::thread::spawn(move || { let r = game::investigate(&n, demo); let _ = tx.send(Msg::FirstLook(n, r)); ctx.request_repaint(); });
    }

    /// Safe changes that are worth making on any PC, found without needing any history. Never needs a restart.
    fn quick_fixes(&self) -> Vec<catalog::Tw> {
        let cats = catalog::goal_cats(&self.watch_settings.goals);
        catalog::all_ref().iter().filter(|t| t.auto && t.risk == Risk::Low && t.cat != Cat::Security && t.effect != catalog::Effect::Reboot && !t.needs_game_dir
            && t.evidence != Evidence::Placebo && t.evidence != Evidence::NotSpeed
            && (if cats.is_empty() { matches!(t.cat, Cat::Fps | Cat::Latency) } else { cats.contains(&t.cat) })
            && !self.cat_on.contains(&t.id) && !self.cat_applied.contains(&t.id)).cloned().collect()
    }

    /// Community launch options and flags for the picked game, with a Copy button and the source of each.
    fn recipe_card(&mut self, ui: &mut egui::Ui, name: &str, path: &str) {
        let list = recipes::for_game(name, path);
        if list.is_empty() { return; }
        for r in list {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Community recipes: {}", r.game)).size(16.0).strong());
                ui.label(RichText::new(&r.intro).weak().small());
                for i in &r.items {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&i.label).strong());
                    ui.label(RichText::new(format!("Where: {}", i.where_)).small());
                    egui::Frame::new().fill(bg()).corner_radius(6).inner_margin(6).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let shown = if i.text.chars().count() > 160 { format!("{}...", i.text.chars().take(160).collect::<String>()) } else { i.text.clone() };
                        ui.label(RichText::new(shown).monospace().small());
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy").clicked() { ui.ctx().copy_text(i.text.clone()); self.cat_note = Some(format!("Copied: {}", i.label)); }
                        link_button(ui, &i.source.0, &i.source.1);
                    });
                    if !i.note.is_empty() { ui.label(RichText::new(&i.note).small()); }
                    if !i.evidence.is_empty() { ui.label(RichText::new(format!("Evidence: {}", i.evidence)).color(info()).small()); }
                }
                if !r.links.is_empty() { ui.add_space(4.0); ui.label(RichText::new("More from the community (not reviewed by Pitcrew):").weak().small()); }
                for (l, u) in &r.links { link_button(ui, l, u); }
            });
            ui.add_space(6.0);
        }
    }

    /// One button that fixes a PC Pitcrew has never seen before: no learning period, no earlier runs needed.
    fn quick_fix_card(&mut self, ui: &mut egui::Ui) {
        let list = self.quick_fixes();
        let working = !self.quick_queue.is_empty() || (self.cat_busy && self.cat_inflight.is_some());
        if list.is_empty() && !working { return; }
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Quick fix for this PC").size(16.0).strong());
            ui.label(RichText::new("Works right away, with no history needed. Only safe changes that are not on yet, none need a restart, and each can be turned off again in Tweaks.").weak().small());
            for t in list.iter().take(6) { ui.label(RichText::new(format!("  {}", t.name)).small()); }
            if list.len() > 6 { ui.label(RichText::new(format!("  and {} more", list.len() - 6)).weak().small()); }
            if self.is_admin == Some(false) { ui.label(RichText::new("Needs administrator rights.").color(warn()).small()); if ui.small_button("Restart as administrator").clicked() { util::relaunch_as_admin(); } }
            else if working { ui.label(RichText::new(format!("Applying... {} left", self.quick_queue.len() + 1)).color(info()).small()); }
            else if ui.add(egui::Button::new(RichText::new(format!("Fix {} thing{}", list.len(), if list.len() == 1 { "" } else { "s" })).strong())).clicked() {
                let mut ids: Vec<String> = list.iter().map(|t| t.id.clone()).collect();
                let first = ids.remove(0);
                self.quick_queue = ids;
                self.cat_apply(first, false);
            }
        });
        ui.add_space(6.0);
    }

    fn cat_apply(&mut self, id: String, revert: bool) {
        let Some(t) = catalog::find(&id) else { return };
        self.cat_inflight = Some((id.clone(), revert));
        self.cat_busy = true;
        self.cat_note = None;
        let (tx, ctx, demo, dir) = (self.tx.clone(), self.ctx.clone(), self.demo, self.game_dir());
        std::thread::spawn(move || {
            let r = if demo { Err("this is demo data, so nothing was changed.".to_string()) } else if revert { catalog::revert(&t) } else { catalog::apply(&t, &dir) };
            let _ = tx.send(Msg::CatDone(r));
            ctx.request_repaint();
        });
    }

    /// Games Pitcrew knows: the one running now, then ones it has watched before.
    fn games(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![];
        if let Some((n, _)) = &self.watching { v.push((n.clone(), self.game_path.clone())); }
        for h in self.history.iter().rev() { if !v.iter().any(|x| x.0.eq_ignore_ascii_case(&h.name)) { v.push((h.name.clone(), h.path.clone())); } }
        if self.demo && v.len() < 3 { for (n, p) in [("Counter-Strike 2", r"C:\Steam\cs2.exe"), ("Elden Ring", r"D:\Games\eldenring.exe")] { v.push((n.into(), p.into())); } }
        v
    }

    fn game_icon(&mut self, ui: &mut egui::Ui, name: &str, path: &str, size: f32) {
        if !path.is_empty() && !self.icons.contains_key(path) {
            let f = gameicons::icon_file(path);
            let tex = std::fs::read(&f).ok().and_then(|b| png_texture(ui.ctx(), path, &b));
            self.icons.insert(path.to_string(), tex);
        }
        match self.icons.get(path).and_then(|t| t.clone()) {
            Some(t) => { ui.add(egui::Image::new(&t).fit_to_exact_size(egui::vec2(size, size))); }
            None => letter_avatar(ui, name, size),
        }
    }

    fn ensure_icons(&mut self) {
        let games = self.games();
        if self.demo || games.len() == self.icons_asked { return; }
        self.icons_asked = games.len();
        let exes: Vec<String> = games.into_iter().map(|g| g.1).filter(|p| !p.is_empty()).collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || { gameicons::extract(&exes); let _ = tx.send(Msg::IconsReady); ctx.request_repaint(); });
    }

    // ---------------- Tune ----------------
    fn tune_tab(&mut self, ui: &mut egui::Ui, si: &SystemInfo) {
        self.ensure_icons();
        let games = self.games();
        if self.pick_game.is_none() { self.pick_game = games.first().map(|g| g.0.clone()); }
        // Game picker with real icons
        if games.is_empty() {
            card(ui, |ui| { ui.set_width(ui.available_width()); ui.label(RichText::new("Start a game").strong());
                ui.label("Pitcrew spots games when they start (Steam, Epic, Battle.net, Riot, Nexon and more). Start one and it appears here, with its icon."); });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (n, p) in &games {
                    let sel = self.pick_game.as_deref() == Some(n.as_str());
                    let r = egui::Frame::new().fill(if sel { accent().gamma_multiply(0.25) } else { card_fill() }).stroke(egui::Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { accent() } else { border() }))
                        .corner_radius(10).inner_margin(8).show(ui, |ui| {
                            ui.set_width(92.0);
                            ui.vertical_centered(|ui| { self.game_icon(ui, n, p, 40.0); ui.label(RichText::new(n).small().strong()); });
                        }).response.interact(egui::Sense::click());
                    if r.clicked() { self.pick_game = Some(n.clone()); if let Some(g) = games.iter().find(|g| &g.0 == n) { if self.watching.is_none() { self.game_path = g.1.clone(); } } }
                }
            });
        }
        let picked = self.pick_game.clone().unwrap_or_default();
        let running = self.watching.as_ref().map_or(false, |w| w.0 == picked);
        ui.add_space(6.0);

        self.quick_fix_card(ui);
        let gpath = games.iter().find(|g| g.0 == picked).map(|g| g.1.clone()).unwrap_or_default();
        self.recipe_card(ui, &picked, &gpath);

        // First look: fixes for a game Pitcrew has never seen, available on its first run
        if let Some((name, r)) = self.first_look.clone() {
            if name == picked {
                let n = match &r { Ok(rep) => game::findings(rep, si).iter().filter(|x| x.severity >= Severity::Warn).count(), Err(_) => 0 };
                let head = if n == 0 { format!("First look at {name}: nothing serious") } else { format!("First look at {name}: {n} thing{} to fix", if n == 1 { "" } else { "s" }) };
                egui::CollapsingHeader::new(RichText::new(head).size(16.0).strong()).id_salt("firstlook").default_open(n > 0).show(ui, |ui| {
                    match r {
                        Err(e) => { ui.label(RichText::new(e).color(warn())); }
                        Ok(rep) => {
                            let recs = game::findings(&rep, si);
                            ui.label(RichText::new("Checked on its first run, so you don't have to wait for Pitcrew to learn its loading times.").weak().small());
                            if let Some((t, g)) = show_recs(ui, &recs, &self.cat_on) { self.tab = t; if let Some(g) = g { self.guide = g; } }
                            let excl = rep.defender_on == Some(true) && rep.defender_excluded == Some(false);
                            if excl && !self.cat_on.iter().any(|x| x == "g_defender_exclusion") {
                                ui.label(RichText::new("Defender scans every file this game loads. Excluding its folder usually shortens loading on slower drives (the folder is then not scanned).").small());
                                if ui.add_enabled(!self.cat_busy, egui::Button::new(format!("Exclude {} from Defender", self.game_dir()))).clicked() { self.cat_apply("g_defender_exclusion".into(), false); }
                            }
                            if recs.is_empty() && !excl { ui.label(RichText::new("Nothing about where or how this game is installed is holding it back.").color(good())); }
                        }
                    }
                });
            }
        } else if running && !self.demo {
            if ui.button(format!("Check {picked} now")).clicked() { self.run_first_look(&picked); }
        }

        // Live numbers
        if let Some(l) = &self.live {
            let sh = l.shared.clone();
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(sh.fps_now().map(|f| format!("{f:.0} FPS")).unwrap_or_else(|| "-- FPS".into())).size(24.0).strong().color(good()));
                    if let Some(st) = sh.recent(10.0) { ui.label(RichText::new(format!("1% low {:.0}  -  {} stutters in the last 10 s", st.low1_fps, st.stutters)).weak()); }
                });
                if let Some(e) = sh.error.lock().ok().and_then(|e| e.clone()) { ui.colored_label(warn(), e); }
            });
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        } else if running {
            card(ui, |ui| { ui.set_width(ui.available_width());
                ui.label(if self.is_admin == Some(false) { "Live FPS and auto-tune need Pitcrew running as administrator (Windows only lets admins read frame timings)." } else { "Starting live frame capture..." });
                if self.is_admin == Some(false) && ui.button("Restart as administrator").clicked() { util::relaunch_as_admin(); } });
        }

        if running && !self.pending_game.is_empty() {
            let names: Vec<String> = self.pending_game.iter().filter_map(|id| catalog::find(id).map(|t| t.name)).collect();
            ui.colored_label(warn(), format!("Restart {picked} to use: {}", names.join(", ")));
        }
        // Auto-tune
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Auto-tune").size(17.0).strong());
            let busy = self.tuner.as_ref().map_or(false, |t| !t.status.lock().map(|s| s.done).unwrap_or(true));
            if let Some(t) = &self.tuner {
                let st = t.status.lock().map(|s| s.clone()).unwrap_or_default();
                ui.add(egui::ProgressBar::new(st.progress).show_percentage());
                ui.label(RichText::new(if st.seconds_left > 0.5 { format!("{}  -  {:.0} s, keep playing the same spot", st.phase, st.seconds_left) } else { st.phase.clone() }).strong());
                if let Some(b) = st.baseline { ui.label(RichText::new(format!("Before tuning: {:.0} FPS average, {:.0} FPS 1% low", b.0, b.1)).weak().small()); }
                if let Some(c) = st.capped { ui.label(RichText::new(format!("{} is held at {c:.0} FPS by V-Sync or a frame limit, so tweaks can only improve the 1% lows and stutter. Turn the limit off in the game's settings to test the average too.", st.game)).color(info()).small()); }
                for step in &st.steps {
                    ui.horizontal_wrapped(|ui| {
                        match step.kept { Some(true) => chip(ui, "KEPT", good()), Some(false) => chip(ui, "PUT BACK", muted()), None => { ui.spinner(); } }
                        ui.label(RichText::new(&step.name).strong());
                    });
                    if !step.note.is_empty() { ui.label(RichText::new(&step.note).small()); }
                }
                if let Some(e) = &st.error { ui.colored_label(warn(), e); }
                if busy { if ui.button("Stop (puts back the tweak being tested)").clicked() { t.cancel.store(true, Ordering::Relaxed); } }
                else if ui.button("Close").clicked() { self.tuner = None; self.cat_applied = catalog::applied(); self.refresh_cat_state(); }
            } else {
                let dir = self.game_dir();
                let todo: Vec<catalog::Tw> = autotune::candidates(&dir).into_iter().filter(|t| !self.cat_on.contains(&t.id)).collect();
                let n = todo.len();
                ui.label(format!("Tests each tweak below in {} alternating rounds (without it, with it, with it, without it...) and keeps it only if {picked} is faster in every round. Online games swing a lot from moment to moment, and this way those swings cancel out. Anything not kept is put back.", autotune::ROUNDS));
                for t in &todo { ui.label(RichText::new(format!("-  {}", t.name)).small()); }
                if n == 0 { ui.label(RichText::new("Every auto-testable tweak is already on.").color(good())); }
                ui.label(RichText::new("Never tried automatically: tweaks that need a restart, and anything that costs security or changes privacy/debloat settings.").weak().small());
                ui.horizontal(|ui| { ui.label("Seconds per round"); ui.add(egui::Slider::new(&mut self.tune_secs, 5.0..=30.0).step_by(5.0)); });
                let mins = ((n * autotune::ROUNDS * 2 + 1) as f64 * (self.tune_secs + 3.0)) / 60.0;
                ui.label(RichText::new(format!("Takes about {mins:.0} minutes. Keep playing normally in one area (or loop the game's benchmark), with the game in front.")).weak().small());
                let ready = running && self.live.is_some();
                if ui.add_enabled(ready && n > 0, egui::Button::new(RichText::new(format!("Auto-tune {picked}")).strong())).clicked() {
                    let src = self.live.as_ref().map(|l| l.shared.clone()).unwrap();
                    self.tuner = Some(autotune::start(picked.clone(), dir.clone(), src, todo.clone(), self.tune_secs, self.demo));
                }
                if !running { ui.label(RichText::new(format!("Start {picked} to auto-tune it.")).weak().small()); }
            }
        });

        // Restart batch: tweaks that can only be measured after a game or PC restart
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Needs a restart (not tested automatically)").strong());
            ui.label(RichText::new("These only take effect after restarting the game or the PC, so auto-tune can't try them one by one. Apply the ones you want here, restart, then auto-tune again to compare with your saved numbers.").weak().small());
            for t in catalog::all().into_iter().filter(|t| !t.auto && t.id != "mpo_off" && matches!(t.cat, Cat::Fps | Cat::Latency) && t.risk < Risk::High && matches!(t.evidence, Evidence::Measured | Evidence::Mixed) && matches!(t.effect, catalog::Effect::Reboot | catalog::Effect::GameRestart)) {
                self.tweak_row(ui, &t);
            }
        });
        if let Some(n) = &self.cat_note { ui.colored_label(info(), n); }
    }

    // ---------------- Tweaks catalog ----------------
    fn tweak_row(&mut self, ui: &mut egui::Ui, t: &catalog::Tw) {
        let on = self.cat_on.contains(&t.id);
        let mine = self.cat_applied.contains(&t.id);
        ui.horizontal(|ui| {
            ui.label(RichText::new(cat_icon(t.cat)).size(15.0));
            let head = ui.label(RichText::new(&t.name).strong());
            head.on_hover_text(format!("{}\n\nCost: {}\nSource: {}", t.what, if t.cost.is_empty() { "-" } else { &t.cost }, t.source.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if mine && !t.one_way {
                    if ui.add_enabled(!self.cat_busy, egui::Button::new("Disable")).clicked() { self.cat_apply(t.id.clone(), true); }
                } else if on {
                    chip(ui, "ALREADY ON", good());
                } else if ui.add_enabled(!self.cat_busy, egui::Button::new(if t.one_way { "Run once" } else { "Enable" })).clicked() {
                    if t.risk == Risk::High { self.cat_confirm = Some(t.id.clone()); } else { self.cat_apply(t.id.clone(), false); }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            chip(ui, &t.evidence.label().to_uppercase(), evidence_col(t.evidence));
            match t.effect {
                catalog::Effect::Reboot => chip(ui, "RESTART PC", warn()),
                catalog::Effect::GameRestart => chip(ui, "RESTART GAME", info()),
                catalog::Effect::SignOut => chip(ui, "SIGN OUT", info()),
                catalog::Effect::Now => { ui.label(RichText::new("instant").weak().small()); }
            }
            if self.pending_reboot.contains(&t.id) { chip(ui, "WAITING FOR RESTART", warn()); }
            if t.risk == Risk::High { chip(ui, "SECURITY COST", bad()); } else if t.risk == Risk::Medium { chip(ui, "TRADE-OFF", warn()); }
            if mine { chip(ui, "APPLIED BY PITCREW", accent()); }
        });
        match catalog::gain_label(t, &self.gains) {
            Some((text, catalog::GainKind::Measured)) => { ui.label(RichText::new(format!("FPS: {text}")).color(good()).small().strong()); }
            Some((text, catalog::GainKind::Claimed)) => { ui.label(RichText::new(format!("FPS: {text}. Not measured on your PC.")).color(info()).small()); }
            None if t.cat == Cat::Fps || t.cat == Cat::Latency => { ui.label(RichText::new("FPS: no number yet. Auto-tune can measure it on your game.").weak().small()); }
            None => {}
        }
        ui.add_space(4.0);
    }

    fn catalog_tab(&mut self, ui: &mut egui::Ui) {
        if let Some(n) = &self.cat_note { ui.colored_label(info(), n); }
        if self.is_admin == Some(false) {
            ui.horizontal_wrapped(|ui| { ui.label(RichText::new("Most tweaks change system settings and need administrator rights.").color(warn()).small());
                if ui.small_button("Restart as administrator").clicked() { util::relaunch_as_admin(); } });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::selectable(self.cat_filter.is_none(), "All")).clicked() { self.cat_filter = None; }
            for c in Cat::ALL { if ui.add(egui::Button::selectable(self.cat_filter == Some(c), format!("{} {}", cat_icon(c), c.label()))).clicked() { self.cat_filter = Some(c); } }
        });
        ui.add(egui::TextEdit::singleline(&mut self.cat_search).hint_text("Search tweaks").desired_width(f32::INFINITY));
        if self.gains_at.map_or(true, |t| t.elapsed() > Duration::from_secs(5)) { self.gains = if self.demo { HashMap::from([("g_hags".to_string(), (0.06, 0.09, "MapleStory".to_string()))]) } else { autotune::measured() }; self.gains_at = Some(Instant::now()); }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Order:").weak().small());
            if ui.add(egui::Button::selectable(self.sort_by_gain, "Biggest FPS gain first")).clicked() { self.sort_by_gain = true; }
            if ui.add(egui::Button::selectable(!self.sort_by_gain, "By group")).clicked() { self.sort_by_gain = false; }
            ui.separator();
            ui.label(RichText::new("Show:").weak().small());
            let mut lvl = self.watch_settings.level.clone();
            for (k, label) in [("safe", "Safe only"), ("balanced", "+ trade-offs"), ("all", "Everything")] { if ui.add(egui::Button::selectable(lvl == k, label)).clicked() { lvl = k.to_string(); } }
            if lvl != self.watch_settings.level { self.watch_settings.level = lvl; watch::save_settings(&self.watch_settings); }
            if !self.watch_settings.goals.is_empty() { ui.checkbox(&mut self.for_me, "Only what I asked for"); }
        });
        ui.label(RichText::new("Green = measured gains in tests, blue = depends on the PC, grey = tests found no speed effect (included because people ask for them). Hover a name for details and the source.").weak().small());
        ui.add_space(4.0);
        let q = self.cat_search.to_lowercase();
        let all = catalog::all_ref();
        let goal_cats = catalog::goal_cats(&self.watch_settings.goals);
        let level = self.watch_settings.level.clone();
        let (on_now, mine_now, for_me) = (self.cat_on.clone(), self.cat_applied.clone(), self.for_me);
        let visible = |t: &&catalog::Tw| -> bool {
            (q.is_empty() || t.name.to_lowercase().contains(&q) || t.what.to_lowercase().contains(&q))
                && (catalog::allowed_at(t, &level) || on_now.contains(&t.id) || mine_now.contains(&t.id))
                && (!for_me || goal_cats.is_empty() || goal_cats.contains(&t.cat))
        };
        if self.sort_by_gain {
            let mut list: Vec<&catalog::Tw> = all.iter().filter(|t| self.cat_filter.map_or(true, |f| f == t.cat)).filter(visible).collect();
            list.sort_by(|a, b| catalog::gain_percent(b, &self.gains).partial_cmp(&catalog::gain_percent(a, &self.gains)).unwrap_or(std::cmp::Ordering::Equal));
            if list.is_empty() { ui.label(RichText::new("Nothing matches. Try 'Everything' above or clear the search.").weak()); }
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Ranked by FPS gain  ({})", list.len())).size(16.0).strong());
                ui.add_space(4.0);
                for t in list { self.tweak_row(ui, t); }
            });
        }
        for c in Cat::ALL {
            if self.sort_by_gain { break; }
            if self.cat_filter.map_or(false, |f| f != c) { continue; }
            let list: Vec<&catalog::Tw> = all.iter().filter(|t| t.cat == c).filter(visible).collect();
            if list.is_empty() { continue; }
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("{} {}  ({})", cat_icon(c), c.label(), list.len())).size(16.0).strong());
                ui.add_space(4.0);
                for t in list { self.tweak_row(ui, t); }
            });
        }
        if let Some(id) = self.cat_confirm.clone() {
            if let Some(t) = catalog::find(&id) {
                let mut open = true;
                egui::Window::new(format!("Apply: {}?", t.name)).collapsible(false).resizable(false).open(&mut open).show(ui.ctx(), |ui| {
                    ui.label(&t.what);
                    ui.colored_label(bad(), &t.cost);
                    ui.label(RichText::new("You can undo it from this list. It takes effect after a restart.").weak());
                    ui.horizontal(|ui| {
                        if ui.button("Apply anyway").clicked() { self.cat_confirm = None; self.cat_apply(id.clone(), false); }
                        if ui.button("Cancel").clicked() { self.cat_confirm = None; }
                    });
                });
                if !open { self.cat_confirm = None; }
            } else { self.cat_confirm = None; }
        }
    }
}

impl App {
    /// First launch: why Pitcrew exists, what the person wants out of it, how far tweaks may go.
    fn welcome(&mut self, root: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(24)).show_inside(root, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(560.0));
                ui.label(RichText::new("Welcome to Pitcrew").size(26.0).strong());
                ui.label(RichText::new(format!("Step {} of 3", self.welcome_step + 1)).weak().small());
                ui.add_space(10.0);
                match self.welcome_step {
                    0 => {
                        ui.label(RichText::new("Why use this?").size(18.0).strong());
                        ui.add_space(4.0);
                        ui.label("Games that ran fine start to lag, stutter or load slowly, and most 'speed up your PC' advice online is wrong or only helps in some cases. Pitcrew looks at your actual PC and your actual games, finds what is really holding them back, and only suggests changes that can be shown to help.");
                        ui.add_space(8.0);
                        for (head, body) in [
                            ("It measures, it doesn't guess", "Auto-tune tries each change on your game and keeps it only if frame rate really improves, run after run."),
                            ("Every change can be undone", "Pitcrew remembers what each setting was before. Press Disable and it goes back."),
                            ("No fake tweaks", "Things that tests show do nothing are labelled as such. Numbers from other sites are shown as claims, not promises."),
                            ("Stays on your PC", "Nothing is uploaded. No drivers are installed. It only changes normal Windows settings."),
                        ] {
                            card(ui, |ui| { ui.set_width(ui.available_width()); ui.label(RichText::new(head).strong()); ui.label(RichText::new(body).small()); });
                        }
                    }
                    1 => {
                        ui.label(RichText::new("What do you want out of it?").size(18.0).strong());
                        ui.label(RichText::new("Pick any. This only decides what Pitcrew shows you first.").weak().small());
                        ui.add_space(6.0);
                        for (k, label, hint) in [
                            ("fps", "More FPS in games", "Higher frame rate and better 1% lows"),
                            ("stutter", "Fix stutter and lag", "Smoother games, lower input delay"),
                            ("loading", "Faster loading", "Game and Windows start-up times"),
                            ("privacy", "Less clutter and tracking", "Turn off telemetry, ads and background junk"),
                            ("slow", "Something specific got slow", "A game ran great before and now doesn't. Pitcrew will compare against how it used to run"),
                        ] {
                            let mut on = self.watch_settings.goals.iter().any(|g| g == k);
                            if ui.checkbox(&mut on, RichText::new(label).strong()).changed() {
                                self.watch_settings.goals.retain(|g| g != k);
                                if on { self.watch_settings.goals.push(k.to_string()); }
                            }
                            ui.label(RichText::new(hint).weak().small());
                            ui.add_space(4.0);
                        }
                    }
                    _ => {
                        ui.label(RichText::new("How far may Pitcrew go?").size(18.0).strong());
                        ui.label(RichText::new("You can change this any time in Tweaks.").weak().small());
                        ui.add_space(6.0);
                        for (k, label, hint) in [
                            ("safe", "Safe (recommended)", "Only changes with no real downside. Nothing that lowers security."),
                            ("balanced", "Balanced", "Also changes with a small trade-off, which is always explained first."),
                            ("all", "Everything", "All tweaks, including ones that lower security for speed. Each one asks you first."),
                        ] {
                            if ui.add(egui::Button::selectable(self.watch_settings.level == k, RichText::new(label).strong())).clicked() { self.watch_settings.level = k.to_string(); }
                            ui.label(RichText::new(hint).weak().small());
                            ui.add_space(4.0);
                        }
                        ui.add_space(4.0);
                        ui.checkbox(&mut self.watch_settings.auto_watch, "Notice when I start a game, so it can be measured");
                    }
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if self.welcome_step > 0 && ui.button("Back").clicked() { self.welcome_step -= 1; }
                    if self.welcome_step < 2 {
                        if ui.add(egui::Button::new(RichText::new("Next").strong())).clicked() { self.welcome_step += 1; }
                    } else if ui.add(egui::Button::new(RichText::new("Start using Pitcrew").strong())).clicked() {
                        self.watch_settings.onboarded = true;
                        self.watch_shared.enabled.store(self.watch_settings.auto_watch, Ordering::Relaxed);
                        if !self.demo { watch::save_settings(&self.watch_settings); }
                        // Where to land: a specific slowdown goes to the game tools, tweaks-only goals to Tweaks.
                        let g = &self.watch_settings.goals;
                        self.for_me = !g.is_empty();
                        self.tab = if g.iter().any(|x| x == "slow") { Tab::Tune } else if !g.is_empty() && g.iter().all(|x| x == "privacy" || x == "loading") { Tab::Tweaks } else { Tab::Tune };
                    }
                    if self.welcome_step == 0 && ui.link("Skip").clicked() { self.watch_settings.onboarded = true; if !self.demo { watch::save_settings(&self.watch_settings); } }
                });
            });
        });
    }
}

fn pending_file() -> PathBuf { watch::data_dir().join("pending_restart.json") }
fn boot_time() -> u64 { sysinfo::System::boot_time().unwrap_or(0) }

/// Tweaks applied since the last restart that only take effect after one. Forgotten once the PC has restarted.
fn load_pending() -> Vec<String> {
    let v: serde_json::Value = std::fs::read_to_string(pending_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let boot = v.get("boot").and_then(|b| b.as_u64()).unwrap_or(0);
    if boot.abs_diff(boot_time()) > 120 { return vec![]; }
    v.get("ids").and_then(|i| i.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}
fn save_pending(ids: &[String]) {
    if let Some(d) = pending_file().parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(pending_file(), serde_json::json!({"boot": boot_time(), "ids": ids}).to_string());
}

impl App {
    fn note_restart(&mut self, ok: bool) {
        let Some((id, _)) = self.cat_inflight.take() else { return };
        if !ok { return; }
        let Some(t) = catalog::find(&id) else { return };
        match t.effect {
            catalog::Effect::Reboot => { if !self.pending_reboot.contains(&id) { self.pending_reboot.push(id); } self.pending_hidden = false; if !self.demo { save_pending(&self.pending_reboot); } }
            catalog::Effect::GameRestart if self.watching.is_some() => { if !self.pending_game.contains(&id) { self.pending_game.push(id); } }
            _ => {}
        }
    }
}
