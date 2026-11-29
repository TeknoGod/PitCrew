//! Small always-on-top overlay: FPS, 1% low, CPU and GPU load while you play. Opens instantly; its numbers come from
//! the live frame stream and sysinfo/nvidia-smi on a background thread, never from PowerShell.
//! Honest limit: overlays can't draw over games in exclusive fullscreen; use borderless/windowed to see it.
use crate::stream::Shared;
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Data { pub game: String, pub fps: Option<f64>, pub low1: Option<f64>, pub cpu: f32, pub gpu: Option<f32>, pub gpu_temp: Option<f32>, pub note: Option<String> }

pub struct Overlay {
    pub data: Arc<Mutex<Data>>,
    pub running: Arc<AtomicBool>,
    pub source: Arc<Mutex<Option<Arc<Shared>>>>,
}

impl Overlay {
    pub fn start(demo: bool) -> Overlay {
        let data = Arc::new(Mutex::new(Data::default()));
        let running = Arc::new(AtomicBool::new(true));
        let source: Arc<Mutex<Option<Arc<Shared>>>> = Arc::new(Mutex::new(None));
        let (d, r, src) = (data.clone(), running.clone(), source.clone());
        std::thread::spawn(move || {
            let mut sys = sysinfo::System::new().ok();
            let mut last_gpu = Instant::now() - Duration::from_secs(10);
            let mut step = 0usize;
            while r.load(Ordering::Relaxed) {
                step += 1;
                let mut cpu = 0.0;
                if demo { cpu = 41.0 + (step % 7) as f32; } else if let Some(s) = sys.as_mut() { s.refresh_cpu_usage(); cpu = s.global_cpu_usage(); }
                let (mut gpu, mut temp) = (None, None);
                if demo { gpu = Some(93.0); temp = Some(70.0); }
                else if last_gpu.elapsed() >= Duration::from_secs(2) {
                    last_gpu = Instant::now();
                    if let Some(g) = crate::monitor::read_nvidia() { gpu = Some(g.util_pct); temp = g.temp_c; }
                }
                let s = src.lock().ok().and_then(|x| x.clone());
                let (fps, low, note) = match &s {
                    Some(sh) => {
                        let err = sh.error.lock().ok().and_then(|e| e.clone());
                        (sh.fps_now(), sh.recent(10.0).map(|f| f.low1_fps), err)
                    }
                    None => (None, None, Some("Start a game".to_string())),
                };
                if let Ok(mut x) = d.lock() {
                    x.cpu = cpu; x.fps = fps; x.low1 = low; x.note = note;
                    if gpu.is_some() { x.gpu = gpu; x.gpu_temp = temp; }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Overlay { data, running, source }
    }
    pub fn stop(&self) { self.running.store(false, Ordering::Relaxed); }
}

impl Drop for Overlay { fn drop(&mut self) { self.stop(); } }

/// Call every frame of the main window while the overlay is on.
pub fn show(ctx: &egui::Context, data: Arc<Mutex<Data>>, right: bool) {
    let size = egui::vec2(214.0, 74.0);
    let mon = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
    let pos = if right { egui::pos2(mon.x - size.x - 16.0, 16.0) } else { egui::pos2(16.0, 16.0) };
    let builder = egui::ViewportBuilder::default()
        .with_title("Pitcrew overlay").with_inner_size(size).with_position(pos)
        .with_decorations(false).with_transparent(true).with_always_on_top().with_mouse_passthrough(true)
        .with_resizable(false).with_taskbar(false);
    ctx.show_viewport_deferred(egui::ViewportId::from_hash_of("pitcrew_overlay"), builder, move |ui, _class| {
        let d = data.lock().map(|x| x.clone()).unwrap_or_default();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::from_black_alpha(185)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 6))).show_inside(ui, |ui| {
            let white = Color32::from_rgb(240, 240, 245);
            ui.horizontal(|ui| {
                let fps = d.fps.map(|f| format!("{f:.0}")).unwrap_or_else(|| "--".into());
                ui.label(RichText::new(fps).size(26.0).strong().color(Color32::from_rgb(140, 230, 160)));
                ui.vertical(|ui| {
                    ui.label(RichText::new("FPS").size(11.0).color(white));
                    ui.label(RichText::new(d.low1.map(|l| format!("1% low {l:.0}")).unwrap_or_default()).size(11.0).color(white));
                });
            });
            let gpu = d.gpu.map(|g| format!("GPU {g:.0}%{}", d.gpu_temp.map(|t| format!(" {t:.0}C")).unwrap_or_default())).unwrap_or_default();
            ui.label(RichText::new(format!("CPU {:.0}%   {gpu}", d.cpu)).size(11.0).color(white));
            if d.fps.is_none() { if let Some(n) = &d.note { ui.label(RichText::new(n).size(10.0).color(Color32::from_rgb(255, 200, 120))); } }
        });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    });
}
