//! Dashboard window (`lizi.exe --dashboard`, opened from the tray menu):
//! live status, timing stats, run history, and settings that apply instantly.

use crate::config;
use crate::hotkey;
use crate::metrics;
use crate::platform;
use crate::settings::{self, Settings};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Key, Layout, Rect, RichText, Rounding, Sense, Stroke, Ui,
};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::theme::pal;

const TARGET_MS: f64 = 1500.0;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    Shortcuts,
    Models,
    Voice,
    Appearance,
    Memory,
    History,
    Privacy,
}

#[derive(Clone, Copy, PartialEq)]
enum Recording {
    Act,
    Voice,
}

#[derive(Default, Clone)]
struct Status {
    ollama: Option<bool>,
    whisper: Option<bool>,
    models: Vec<String>,
}

#[derive(Clone)]
struct Run {
    time: String,
    task: String,
    app: String,
    total_ms: f64,
    model_ms: f64,
    ocr_ms: f64,
    model: String,
}

pub fn run() -> eframe::Result<()> {
    let icon = crate::icons::app_icon(256);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(config::DASHBOARD_TITLE)
            .with_inner_size([1000.0, 660.0])
            .with_min_inner_size([820.0, 520.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        config::DASHBOARD_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(Dashboard::new(&cc.egui_ctx)))),
    )
}

pub struct Dashboard {
    tab: Tab,
    edit: Settings,
    saved: Settings,
    status: Arc<Mutex<Status>>,
    runs: Vec<Run>,
    runs_mtime: Option<SystemTime>,
    runs_checked: Instant,
    recording: Option<Recording>,
    toast: Option<(String, bool, Instant)>,
    mem_filter: String,
    mem_kind: String,
    mem_items: Vec<crate::memory::Item>,
    mem_loaded: Option<Instant>,
    confirm_clear: bool,
    avatar: egui::TextureHandle,
    styled_dark: bool,
}

fn check_host(host: &str, port: u16) -> bool {
    use std::net::ToSocketAddrs;
    format!("{host}:{port}")
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .map_or(false, |a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
}

fn check_port(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// Background poller: Ollama models + whisper port, every 3 s.
fn spawn_status_poller(status: Arc<Mutex<Status>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        loop {
            let st = settings::get();
            let models = crate::llm::list_models(&st.engine, &config::llm_url(), &config::api_key(), 1500);
            let (wh, wp) = config::host_port(&config::whisper_url(), 8178);
            let whisper_up = if config::is_local(&config::whisper_url()) { check_port(wp) } else { check_host(&wh, wp) };
            {
                let mut s = status.lock().unwrap();
                s.ollama = Some(models.is_ok());
                s.whisper = Some(whisper_up);
                if let Ok(m) = models {
                    s.models = m;
                }
            }
            ctx.request_repaint();
            // Cloud model lists barely change, and each check is a request to the provider.
            std::thread::sleep(Duration::from_secs(if config::is_cloud(&st.engine) { 60 } else { 3 }));
        }
    });
}

fn load_runs() -> Vec<Run> {
    let Ok(text) = std::fs::read_to_string(metrics::path()) else { return vec![] };
    let mut lines = text.lines();
    let Some(header) = lines.next() else { return vec![] };
    let cols: Vec<&str> = header.split(',').collect();
    let idx = |name: &str| cols.iter().position(|c| *c == name);
    let (it, ik, ia, itot, imod, iocr, imodel) = (
        idx("timestamp"),
        idx("task"),
        idx("process"),
        idx("total_ms"),
        idx("model_ms"),
        idx("ocr_ms"),
        idx("model"),
    );
    lines
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            let g = |i: Option<usize>| i.and_then(|i| f.get(i)).map(|s| s.to_string()).unwrap_or_default();
            let n = |i: Option<usize>| g(i).parse::<f64>().ok();
            Some(Run {
                time: g(it),
                task: g(ik),
                app: g(ia),
                total_ms: n(itot)?,
                model_ms: n(imod).unwrap_or(0.0),
                ocr_ms: n(iocr).unwrap_or(0.0),
                model: g(imodel),
            })
        })
        .collect()
}

fn percentile(mut v: Vec<f64>, p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

pub(crate) fn style(ctx: &egui::Context) {
    crate::fonts::install(ctx);
    let mut v = if pal().dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = pal().bg;
    v.override_text_color = Some(pal().text);
    crate::kit::apply_visuals(&mut v);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.spacing.interact_size.y = 32.0;
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(22.0));
        s.spacing.slider_width = 220.0;
    });
}

/// A page section: no box, just space above it (the setup wizard's look).
pub(crate) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(26.0);
    add(ui)
}

/// One memory: a hairline above it, no box.
fn mem_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(10.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal().border);
    ui.add_space(8.0);
    add(ui);
}

/// Section title + one muted line.
pub(crate) fn section(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(15.0).color(pal().text));
    if !sub.is_empty() {
        ui.add_space(-4.0);
        ui.label(RichText::new(sub).size(13.0).color(pal().muted));
    }
    ui.add_space(8.0);
}

/// A slider with a small handle (egui sizes the handle from the row height).
fn slider(ui: &mut Ui, s: egui::Slider) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.add(s)
    })
    .inner
}

fn status_pill(ui: &mut Ui, label: &str, state: Option<bool>, detail: &str) {
    ui.add_space(18.0);
    dot_label(ui, state, label);
    ui.add_space(-4.0);
    ui.label(RichText::new(detail).color(pal().muted).size(12.5));
}

/// Status dot + label on one line (green running, red not running, grey unknown/off).
fn dot_label(ui: &mut Ui, state: Option<bool>, label: &str) {
    let c = match state {
        Some(true) => pal().green,
        Some(false) => pal().red,
        None => pal().muted.gamma_multiply(0.6),
    };
    let tip = match state {
        Some(true) => "Running",
        Some(false) => "Not running",
        None => "Off or checking",
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, c);
        ui.label(RichText::new(label).size(14.0).color(pal().text));
    })
    .response
    .on_hover_text(tip);
}

fn small_heading(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(13.0).color(pal().muted));
    ui.add_space(8.0);
}

fn big_number(ui: &mut Ui, value: String, label: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(value).size(26.0).color(color));
        ui.label(RichText::new(label).color(pal().muted).size(12.5));
    });
}

/// Rust/UI switch. Returns true when flipped.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool) -> bool {
    crate::kit::switch(ui, on).clicked()
}

/// A labelled switch row. Returns true when flipped.
pub(crate) fn switch_row(ui: &mut Ui, on: &mut bool, title: &str, sub: &str) -> bool {
    let mut flipped = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(14.5));
            ui.add_space(-6.0);
            ui.label(RichText::new(sub).color(pal().muted).size(12.5));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            flipped = switch(ui, on);
        });
    });
    flipped
}

/// Outline button (Rust/UI `ButtonVariant::Outline`).
pub(crate) fn outline(ui: &mut Ui, text: &str) -> bool {
    crate::kit::button(ui, text, crate::kit::Variant::Outline)
}

fn model_combo(ui: &mut Ui, id: &str, value: &mut String, models: &[String], allow_same: bool, ollama: bool) {
    let shown = if value.is_empty() { "Same as text model".to_string() } else { value.clone() };
    egui::ComboBox::from_id_salt(id).width(316.0).selected_text(shown).show_ui(ui, |ui| {
        if allow_same {
            ui.selectable_value(value, String::new(), "Same as text model");
        }
        for m in models {
            ui.selectable_value(value, m.clone(), m);
        }
        if models.is_empty() {
            ui.label(RichText::new("AI engine not reachable: no models listed").color(pal().muted));
        }
    });
    if !value.is_empty() && !models.is_empty() && !models.contains(value) {
        let msg = if ollama { format!("'{value}' is not downloaded. Run: ollama pull {value}") } else { format!("'{value}' isn't offered by this engine. Pick another.") };
        ui.label(RichText::new(msg).color(pal().amber).size(12.5));
    }
}

impl Dashboard {
    fn new(ctx: &egui::Context) -> Self {
        style(ctx);
        let status = Arc::new(Mutex::new(Status::default()));
        spawn_status_poller(status.clone(), ctx.clone());
        let s = settings::get();
        // Optional start page, e.g. LIZI_DASH_TAB=models (handy for screenshots).
        let tab = match std::env::var("LIZI_DASH_TAB").unwrap_or_default().as_str() {
            "shortcuts" => Tab::Shortcuts,
            "models" => Tab::Models,
            "voice" => Tab::Voice,
            "appearance" => Tab::Appearance,
            "history" => Tab::History,
            "memory" => Tab::Memory,
            "privacy" => Tab::Privacy,
            _ => Tab::Overview,
        };
        Self {
            tab,
            edit: s.clone(),
            saved: s,
            status,
            runs: load_runs(),
            runs_mtime: std::fs::metadata(metrics::path()).and_then(|m| m.modified()).ok(),
            runs_checked: Instant::now(),
            recording: None,
            toast: None,
            mem_filter: String::new(),
            mem_kind: String::new(),
            mem_items: vec![],
            mem_loaded: None,
            confirm_clear: false,
            avatar: crate::icons::face_texture(ctx),
            styled_dark: pal().dark,
        }
    }

    fn toast(&mut self, msg: impl Into<String>, ok: bool) {
        self.toast = Some((msg.into(), ok, Instant::now()));
    }

    fn refresh_runs(&mut self) {
        if self.runs_checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.runs_checked = Instant::now();
        let m = std::fs::metadata(metrics::path()).and_then(|m| m.modified()).ok();
        if m != self.runs_mtime {
            self.runs_mtime = m;
            self.runs = load_runs();
        }
    }

    fn save(&mut self) {
        let mut s = self.edit.clone();
        for (name, combo) in [("Read screen", &mut s.act_hotkey), ("Voice", &mut s.voice_hotkey)] {
            match hotkey::normalize(combo) {
                Some(n) => *combo = n,
                None => return self.toast(format!("{name} shortcut '{combo}' is not valid"), false),
            }
        }
        if s.act_hotkey == s.voice_hotkey {
            return self.toast("The two shortcuts must be different", false);
        }
        let pairs = [
            (self.saved.act_hotkey.clone(), s.act_hotkey.clone()),
            (self.saved.voice_hotkey.clone(), s.voice_hotkey.clone()),
        ];
        for (old, new) in pairs {
            if old != new && !platform::hotkey_available(&new) {
                return self.toast(format!("{new} is already used by another app"), false);
            }
        }
        match settings::save(&s) {
            Ok(()) => {
                self.edit = s.clone();
                self.saved = s;
                self.toast("Saved. Lizi picked up the changes.", true);
            }
            Err(e) => self.toast(format!("Could not save: {e}"), false),
        }
    }

    /// Saves feature switches immediately (other unsaved edits stay unsaved).
    fn save_switches(&mut self) {
        let mut s = self.saved.clone();
        s.memory_enabled = self.edit.memory_enabled;
        s.voice_enabled = self.edit.voice_enabled;
        s.tasks_enabled = self.edit.tasks_enabled;
        s.explain_replies = self.edit.explain_replies;
        match settings::save(&s) {
            Ok(()) => {
                self.saved = s;
                self.toast("Saved. Lizi picked up the change.", true);
            }
            Err(e) => self.toast(format!("Could not save: {e}"), false),
        }
    }

    fn memory_page(&mut self, ui: &mut Ui) {
        if self.mem_loaded.map_or(true, |t| t.elapsed() > Duration::from_secs(3)) {
            let kind = (!self.mem_kind.is_empty()).then_some(self.mem_kind.as_str());
            self.mem_items = crate::memory::list(&self.mem_filter, kind, 300);
            self.mem_loaded = Some(Instant::now());
        }
        let pending = crate::memory::pending_count();
        ui.horizontal(|ui| {
            ui.heading("Memory");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.confirm_clear {
                    if crate::kit::button(ui, "Yes, delete all", crate::kit::Variant::Destructive) {
                        match crate::memory::clear() {
                            Ok(()) => self.toast("Memory cleared", true),
                            Err(e) => self.toast(format!("Could not clear: {e}"), false),
                        }
                        self.confirm_clear = false;
                        self.mem_loaded = None;
                    }
                    if outline(ui, "Keep") {
                        self.confirm_clear = false;
                    }
                } else if outline(ui, "Clear all") {
                    self.confirm_clear = true;
                }
                if outline(ui, "Open folder") {
                    if let Some(d) = crate::memory::path().parent() {
                        let _ = platform::open_file(d);
                    }
                }
                if pending > 0 && outline(ui, &format!("Consolidate now ({pending})")) {
                    std::thread::spawn(|| {
                        let _ = crate::memory::consolidate_now();
                    });
                    self.toast("Consolidating queued turns…", true);
                    self.mem_loaded = None;
                }
            });
        });
        ui.label(
            RichText::new(format!(
                "{} memories · {} queued · {}",
                crate::memory::count(),
                pending,
                crate::memory::path().display()
            ))
            .color(pal().muted)
            .size(12.5),
        );

        card(ui, |ui| {
            if switch_row(ui, &mut self.edit.memory_enabled, "Remember things",
                "Off = Lizi stops saving and stops using memories") {
                self.save_switches();
            }
        });

        ui.add_space(22.0);
        ui.horizontal(|ui| {
            let r = crate::kit::input(ui, "mem_search", &mut self.mem_filter, "Search memories…", 240.0);
            if r.changed() {
                self.mem_loaded = None;
            }
            let items = [("", "All"), ("fix", "Fixes"), ("preference", "Preferences"), ("fact", "Facts")]
                .map(|(k, n)| (k.to_string(), n));
            if crate::kit::tabs(ui, &mut self.mem_kind, &items) {
                self.mem_loaded = None;
            }
        });

        if self.mem_items.is_empty() {
            card(ui, |ui| {
                ui.label(RichText::new("Nothing here yet. Use Lizi for a bit and memories will show up.").color(pal().muted));
            });
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let mut delete = None;
        let mut promote = None;
        for it in &self.mem_items {
            mem_row(ui, |ui| {
                ui.horizontal(|ui| {
                    let (c, name) = match it.kind.as_str() {
                        "fact" => (pal().blue, "Fact"),
                        "preference" => (pal().green, "Preference"),
                        "fix" => (pal().amber, "Fix"),
                        _ => (pal().muted, "Memory"),
                    };
                    egui::Frame::none().fill(c.linear_multiply(0.25)).rounding(Rounding::same(999.0)).inner_margin(vec2(9.0, 2.0))
                        .show(ui, |ui| ui.label(RichText::new(name).color(c).size(12.0).strong()));
                    let age = (now - it.ts).max(0);
                    let ago = if age < 3600 { format!("{} min ago", age / 60) } else if age < 86_400 { format!("{} h ago", age / 3600) } else { format!("{} d ago", age / 86_400) };
                    let meta = if it.title.is_empty() {
                        format!("{ago} · {}", it.app)
                    } else {
                        format!("{ago} · {} · {}", it.app, it.title)
                    };
                    ui.label(RichText::new(meta).color(pal().muted).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::kit::button_ex(ui, "Delete", crate::kit::Variant::Ghost, crate::kit::Size::Sm, true).clicked() {
                            delete = Some(it.id);
                        }
                        if it.app == "quarantine"
                            && crate::kit::button_ex(ui, "Approve", crate::kit::Variant::Ghost, crate::kit::Size::Sm, true).clicked()
                        {
                            promote = Some(it.id);
                        }
                    });
                });
                let short: String = it.text.chars().take(240).collect();
                let more = it.text.chars().count() > 240;
                let r = ui.label(if more { format!("{short}…") } else { short });
                if more {
                    r.on_hover_text(&it.text);
                }
            });
        }
        if let Some(id) = promote {
            let _ = crate::memory::promote(id);
            self.mem_loaded = None;
        }
        if let Some(id) = delete {
            let _ = crate::memory::delete(id);
            self.mem_loaded = None;
        }
    }

    // ---------- pages ----------

    fn overview(&mut self, ui: &mut Ui) {
        let st = self.status.lock().unwrap().clone();
        ui.set_max_width(640.0);
        ui.heading("Overview");
        let privacy = if config::is_cloud(&self.saved.engine) {
            format!("Screen text goes to {} when you ask. Voice and memory storage stay on this laptop.", config::engine_name(&self.saved.engine))
        } else {
            "Everything runs on this laptop.".to_string()
        };
        ui.label(RichText::new(privacy).color(pal().muted));
        ui.add_space(18.0);

        // Status: one quiet line of dots.
        ui.horizontal(|ui| {
            let n = st.models.len();
            dot_label(ui, st.ollama, &format!("{} · {n} model{}", config::engine_name(&self.saved.engine), if n == 1 { "" } else { "s" }));
            ui.add_space(22.0);
            dot_label(ui, if self.saved.voice_enabled { st.whisper } else { None }, if self.saved.voice_enabled { "Voice" } else { "Voice off" });
            ui.add_space(22.0);
            dot_label(ui, Some(platform::own_hwnd().is_some()), "Lizi");
        });
        ui.add_space(28.0);

        // Speed: three numbers and the chart.
        let totals: Vec<f64> = self.runs.iter().map(|r| r.total_ms).collect();
        let under = totals.iter().filter(|t| **t < TARGET_MS).count();
        let pct = if totals.is_empty() { 0.0 } else { under as f64 * 100.0 / totals.len() as f64 };
        let p50 = percentile(totals.clone(), 0.5);
        let col = |ms: f64| if ms < TARGET_MS { pal().green } else { pal().amber };
        small_heading(ui, "Speed");
        ui.horizontal(|ui| {
            let empty = totals.is_empty();
            big_number(ui, if empty { "–".into() } else { format!("{:.2} s", p50 / 1000.0) }, "typical reply", if empty { pal().muted } else { col(p50) });
            ui.add_space(44.0);
            big_number(ui, if empty { "–".into() } else { format!("{pct:.0}%") }, "under 1.5 s", if empty { pal().muted } else if pct >= 80.0 { pal().green } else { pal().amber });
            ui.add_space(44.0);
            big_number(ui, totals.len().to_string(), "runs", pal().text);
        });
        ui.add_space(12.0);
        self.chart(ui);
        ui.add_space(30.0);

        // Features: one line each; details on hover.
        small_heading(ui, "Features");
        let mut changed = false;
        let voice_tip = format!("{} to talk to Lizi. Restart Lizi to start or stop the speech engine.", self.saved.voice_hotkey);
        for (on, name, tip) in [
            (&mut self.edit.memory_enabled, "Memory", "Remember what Lizi sees and what you approve, for more relevant answers"),
            (&mut self.edit.voice_enabled, "Voice", voice_tip.as_str()),
            (&mut self.edit.tasks_enabled, "Tasks", "Voice commands that do things: open apps, files, volume, timers"),
            (&mut self.edit.explain_replies, "Explain before replying", "Shows \"They: …\" so replies are more accurate (about 0.2 s slower)"),
        ] {
            ui.horizontal(|ui| {
                ui.set_min_height(38.0);
                ui.label(RichText::new(name).size(14.5)).on_hover_text(tip);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    changed |= switch(ui, on);
                });
            });
        }
        if changed {
            self.save_switches();
        }
        ui.add_space(24.0);
        if crate::kit::button_ex(ui, "Run setup again", crate::kit::Variant::Ghost, crate::kit::Size::Sm, true).clicked() {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg("--onboarding").spawn();
            }
        }
    }

    fn chart(&self, ui: &mut Ui) {
        let runs: Vec<&Run> = self.runs.iter().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 10.0, pal().field.gamma_multiply(0.6));
        if runs.is_empty() {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "No runs yet. Press your shortcut in any app.", egui::FontId::proportional(13.0), pal().muted);
            return;
        }
        let max = runs.iter().map(|r| r.total_ms).fold(2000.0, f64::max);
        let inner = rect.shrink2(vec2(12.0, 14.0));
        let n = runs.len() as f32;
        let slot = inner.width() / n.max(1.0);
        let y_of = |ms: f64| inner.bottom() - (ms / max) as f32 * inner.height();
        let mut hovered = None;
        for (i, r) in runs.iter().enumerate() {
            let x = inner.left() + slot * i as f32 + slot * 0.18;
            let bar = Rect::from_min_max(pos2(x, y_of(r.total_ms)), pos2(x + slot * 0.64, inner.bottom()));
            let c = if r.total_ms < TARGET_MS { pal().green } else { pal().amber };
            let hit = resp.hover_pos().map_or(false, |hp| hp.x >= x - slot * 0.18 && hp.x < x + slot * 0.82);
            p.rect_filled(bar, 4.0, if hit { c } else { c.linear_multiply(0.75) });
            if hit {
                hovered = Some(*r);
            }
        }
        let ty = y_of(TARGET_MS);
        p.line_segment([pos2(inner.left(), ty), pos2(inner.right(), ty)], Stroke::new(1.0_f32, pal().frost(110)));
        p.text(pos2(inner.right(), ty - 3.0), egui::Align2::RIGHT_BOTTOM, "1.5 s", egui::FontId::proportional(11.0), pal().muted);
        if let Some(r) = hovered {
            resp.on_hover_text(format!(
                "{}  ·  {}  ·  {}\ntotal {:.2} s  (ocr {:.0} ms, model {:.0} ms)\nmodel: {}",
                r.time, r.task, r.app, r.total_ms / 1000.0, r.ocr_ms, r.model_ms, r.model
            ));
        }
    }

    fn shortcut_row(&mut self, ui: &mut Ui, which: Recording, title: &str, sub: &str) {
        let rec = self.recording == Some(which);
        ui.horizontal(|ui| {
            ui.set_min_height(44.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(14.5));
                ui.add_space(-6.0);
                ui.label(RichText::new(sub).color(pal().muted).size(12.5));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let value = match which {
                    Recording::Act => self.edit.act_hotkey.clone(),
                    Recording::Voice => self.edit.voice_hotkey.clone(),
                };
                if crate::kit::key_combo(ui, &value, rec).clicked() {
                    self.recording = if rec { None } else { Some(which) };
                }
            });
        });
    }

    fn capture_shortcut(&mut self, ctx: &egui::Context) {
        let Some(which) = self.recording else { return };
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = pressed else { return };
        if key == Key::Escape {
            self.recording = None;
            return;
        }
        let mut parts = vec![];
        if m.ctrl {
            parts.push("Ctrl");
        }
        if m.alt {
            parts.push("Alt");
        }
        if m.shift {
            parts.push("Shift");
        }
        if parts.is_empty() {
            self.toast("Use at least one of Ctrl / Alt / Shift", false);
            return;
        }
        let combo = format!("{}+{}", parts.join("+"), key.name());
        match hotkey::normalize(&combo) {
            Some(n) => {
                match which {
                    Recording::Act => self.edit.act_hotkey = n,
                    Recording::Voice => self.edit.voice_hotkey = n,
                }
                self.recording = None;
            }
            None => self.toast(format!("{combo} can't be used as a shortcut"), false),
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        ui.heading("Shortcuts");
        ui.label(RichText::new("Click a shortcut, then press the new keys. Esc cancels.").color(pal().muted));
        card(ui, |ui| {
            self.shortcut_row(ui, Recording::Act, "Read my screen", "Looks at the active window and suggests the next step");
            ui.add_space(6.0);
            self.shortcut_row(ui, Recording::Voice, "Talk to me", "Say what you want; I stop when you stop talking");
        });
        card(ui, |ui| {
            section(ui, "In the island", "");
            for (k, d) in [("Tab", "Approve"), ("Esc", "Cancel (or click outside)")] {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    ui.label(RichText::new(d).size(14.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        crate::kit::key_combo(ui, k, false);
                    });
                });
            }
        });
    }

    fn models(&mut self, ui: &mut Ui) {
        let models = self.status.lock().unwrap().models.clone();
        ui.heading("Models");
        let cloud = config::is_cloud(&self.edit.engine);
        let sub = if cloud {
            format!("Models run on {}'s servers, with your API key.", config::engine_name(&self.edit.engine))
        } else {
            "Models run in your local AI engine. On a 6 GB GPU, keep them small.".to_string()
        };
        ui.label(RichText::new(sub).color(pal().muted));
        card(ui, |ui| {
            section(ui, "AI engine", "On this computer (private, free), or a cloud API with your own key.");
            if crate::kit::engine_picker(ui, &mut self.edit.engine) {
                self.edit.llm_url = config::engine_url(&self.edit.engine).to_string();
            }
            ui.add_space(10.0);
            crate::kit::input(ui, "llm_url", &mut self.edit.llm_url, config::engine_url(&self.edit.engine), 340.0);
            if let Some(p) = config::engine_url_problem(&self.edit.engine, &self.edit.llm_url) {
                ui.label(RichText::new(p.to_string()).color(pal().amber).size(12.5));
            }
            if cloud {
                ui.add_space(10.0);
                let engine = self.edit.engine.clone();
                let mut key = self.edit.api_keys.get(&engine).cloned().unwrap_or_default();
                crate::kit::secret_input(ui, "api_key", &mut key, "API key", 340.0);
                let key = key.trim().to_string();
                if key.is_empty() {
                    self.edit.api_keys.remove(&engine);
                } else {
                    self.edit.api_keys.insert(engine.clone(), key);
                }
                ui.label(RichText::new(format!("Get a key at {}. It's saved only in settings.json on this PC.", config::api_key_help(&engine))).color(pal().muted).size(12.5));
                ui.label(
                    RichText::new(format!(
                        "Screen text you send, and the notes Lizi keeps for memory, go to {}. Password and banking windows are never sent.",
                        config::engine_name(&engine)
                    ))
                    .color(pal().muted)
                    .size(12.5),
                );
            }
            if self.edit.engine != self.saved.engine || self.edit.llm_url != self.saved.llm_url || self.edit.api_keys != self.saved.api_keys {
                ui.label(RichText::new("Save & apply, then the model lists below refresh from the new engine.").color(pal().muted).size(12.5));
            }
        });
        let ollama = self.saved.engine == "ollama";
        let text_hint = if cloud {
            "Terminal fixes, replies and suggestions. Pick a fast, small model for snappy replies."
        } else {
            "Terminal fixes, replies and suggestions. Fastest on your RTX 3050: qwen3:1.7b (≈1.0 s)."
        };
        card(ui, |ui| {
            section(ui, "Text model", text_hint);
            model_combo(ui, "text", &mut self.edit.text_model, &models, false, ollama);
        });
        card(ui, |ui| {
            section(ui, "Terminal-fix model", "Optional. A separate model means a reload (seconds) when switching.");
            model_combo(ui, "code", &mut self.edit.code_model, &models, true, ollama);
        });
        card(ui, |ui| {
            section(ui, "Vision model", "Used when the screen has little text (images, charts).");
            model_combo(ui, "vision", &mut self.edit.vision_model, &models, false, ollama);
            ui.add_space(6.0);
            slider(ui, egui::Slider::new(&mut self.edit.min_ocr_words, 5..=80).text("use vision below this many words"));
        });
    }

    fn voice(&mut self, ui: &mut Ui) {
        let whisper = self.status.lock().unwrap().whisper;
        ui.heading("Voice");
        ui.label(RichText::new("Speech-to-text runs in whisper.cpp on this laptop. Audio is never saved.").color(pal().muted));
        status_pill(ui, "Whisper server", whisper, "Started automatically from the whisper folder when the address is local (run setup.bat once).");
        card(ui, |ui| {
            section(ui, "Speech server address", "whisper.cpp server (host:port). Restart Lizi after changing it.");
            crate::kit::input(ui, "whisper_url", &mut self.edit.whisper_url, "http://127.0.0.1:8178", 340.0);
            if let Some(p) = config::url_problem(&self.edit.whisper_url) {
                ui.label(RichText::new(p.to_string()).color(pal().amber).size(12.5));
            }
        });
        card(ui, |ui| {
            section(ui, "Language", "Auto handles English, Hindi and Hinglish. A fixed language is slightly faster.");
            egui::ComboBox::from_id_salt("lang").width(200.0).selected_text(match self.edit.whisper_lang.as_str() {
                "en" => "English",
                "hi" => "Hindi",
                _ => "Auto-detect",
            }).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.edit.whisper_lang, "auto".into(), "Auto-detect");
                ui.selectable_value(&mut self.edit.whisper_lang, "en".into(), "English");
                ui.selectable_value(&mut self.edit.whisper_lang, "hi".into(), "Hindi");
            });
            ui.label(RichText::new("Language changes apply after restarting Lizi (whisper-server restarts).").color(pal().muted).size(12.0));
        });
        card(ui, |ui| {
            section(ui, "Listening", "");
            slider(ui, egui::Slider::new(&mut self.edit.voice_silence_secs, 1.0..=4.0).step_by(0.1).suffix(" s").text("stop after this much silence"));
            slider(ui, egui::Slider::new(&mut self.edit.voice_max_secs, 10.0..=60.0).step_by(1.0).suffix(" s").text("maximum recording length"));
        });
    }

    fn appearance(&mut self, ui: &mut Ui) {
        ui.heading("Appearance");
        card(ui, |ui| {
            section(ui, "Theme", "Night matches the Lizi website: a black island on a night-sky card.");
            let items = [("dark".to_string(), "Night"), ("light".to_string(), "Day")];
            if crate::kit::tabs(ui, &mut self.edit.theme, &items) {
                let mut s = self.saved.clone();
                s.theme = self.edit.theme.clone();
                if settings::save(&s).is_ok() {
                    self.saved.theme = s.theme;
                    self.toast("Theme applied", true);
                }
            }
        });
        card(ui, |ui| {
            section(ui, "Hide replies automatically", "The card closes after this many seconds without you touching it. Hovering or typing restarts the count.");
            ui.horizontal(|ui| {
                let mut v = self.edit.auto_hide_secs as f32;
                slider(ui, egui::Slider::new(&mut v, 0.0..=60.0).step_by(1.0).show_value(false));
                self.edit.auto_hide_secs = v as u32;
                let t = if self.edit.auto_hide_secs == 0 { "Never".to_string() } else { format!("{} s", self.edit.auto_hide_secs) };
                ui.label(RichText::new(t).strong());
            });
        });
        card(ui, |ui| {
            section(ui, "Island glass", "Lower = more see-through (harder to read over busy wallpapers).");
            let mut a = self.edit.glass_alpha as f32;
            slider(ui, egui::Slider::new(&mut a, 120.0..=255.0).text("opacity"));
            self.edit.glass_alpha = a as u8;
            // Live preview pill.
            let (r, _) = ui.allocate_exact_size(vec2(360.0, 46.0), Sense::hover());
            let p = ui.painter();
            for (i, c) in [Color32::from_rgb(40, 60, 140), Color32::from_rgb(200, 80, 120), Color32::from_rgb(240, 170, 60)].iter().enumerate() {
                p.rect_filled(Rect::from_min_size(pos2(r.left() + i as f32 * 120.0, r.top()), vec2(120.0, 46.0)), 0.0, *c);
            }
            let pill = r.shrink2(vec2(30.0, 5.0));
            p.rect_filled(pill, 18.0, pal().glass(self.edit.glass_alpha));
            p.rect_stroke(pill, 18.0, Stroke::new(1.0_f32, Color32::from_white_alpha(34)));
            p.text(pill.center(), egui::Align2::CENTER_CENTER, "Reading your screen…", egui::FontId::proportional(14.0), pal().text);
        });
        card(ui, |ui| {
            section(ui, "Chat apps", "Share of the window taken by the chat list on the left (ignored when picking the message to reply to).");
            slider(ui, egui::Slider::new(&mut self.edit.chat_sidebar, 0.0..=0.5).step_by(0.01).text("chat list width"));
            ui.label(RichText::new("WhatsApp desktop maximised ≈ 0.28. WhatsApp Web in a narrow window: try 0.35–0.40.").color(pal().muted).size(12.5));
        });
    }

    fn history(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("History");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outline(ui, "Open metrics.csv") {
                    let _ = platform::open_file(&metrics::path());
                }
            });
        });
        ui.label(RichText::new("Timings only: screen content and replies are never stored.").color(pal().muted));
        card(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("hist").striped(false).num_columns(6).spacing(vec2(22.0, 8.0)).show(ui, |ui| {
                    for h in ["Time", "Task", "App", "OCR", "Model", "Total"] {
                        ui.label(RichText::new(h).color(pal().muted).size(12.5));
                    }
                    ui.end_row();
                    for r in self.runs.iter().rev().take(200) {
                        ui.label(RichText::new(&r.time).size(13.0));
                        ui.label(&r.task);
                        ui.label(RichText::new(&r.app).color(pal().muted));
                        ui.label(format!("{:.0} ms", r.ocr_ms));
                        ui.label(format!("{:.0} ms", r.model_ms));
                        let c = if r.total_ms < TARGET_MS { pal().green } else { pal().amber };
                        ui.label(RichText::new(format!("{:.2} s", r.total_ms / 1000.0)).color(c).strong());
                        ui.end_row();
                    }
                });
            });
        });
    }

    fn privacy(&mut self, ui: &mut Ui) {
        ui.heading("Privacy");
        card(ui, |ui| {
            section(ui, "What leaves this laptop", "");
            ui.label(RichText::new("Nothing.").size(20.0).strong().color(pal().green));
            for line in [
                "Screenshots are captured into memory, read with Windows OCR, and discarded.",
                "The AI model runs in Ollama at 127.0.0.1:11434 (this computer only).",
                "Voice is transcribed by whisper.cpp at 127.0.0.1:8178 (this computer only). Audio is never saved.",
                "The app's HTTP library is built without HTTPS support, so it cannot reach the internet.",
                "Nothing runs, is pasted, or is saved until you click Approve.",
                "Memory lives in %APPDATA%\\Lizi\\memory.db on this laptop. You can clear it any time.",
            ] {
                ui.label(format!("•  {line}"));
            }
        });
        card(ui, |ui| {
            section(ui, "Memory", "Stored only on this laptop. See, search and delete it on the Memory page.");
            ui.label(RichText::new("Never stored: password managers, banking / UPI apps, private windows. Long numbers (OTPs, phones, cards) are removed.").color(pal().muted).size(12.5));
            if outline(ui, "Open Memory page") {
                self.tab = Tab::Memory;
            }
        });
        card(ui, |ui| {
            section(ui, "Prove it in the demo", "");
            for line in [
                "Turn on airplane mode and run all tasks: they still work.",
                "Resource Monitor > Network: lizi.exe and ollama.exe send nothing outside.",
                "netstat -ano | findstr 11434 shows Ollama on 127.0.0.1 only.",
            ] {
                ui.label(format!("•  {line}"));
            }
        });
        card(ui, |ui| {
            section(ui, "Files", "");
            ui.horizontal(|ui| {
                if outline(ui, "Open settings.json") {
                    let _ = platform::open_file(&settings::path());
                }
                if outline(ui, "Open metrics.csv") {
                    let _ = platform::open_file(&metrics::path());
                }
            });
        });
    }
}

impl eframe::App for Dashboard {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if pal().dark != self.styled_dark {
            self.styled_dark = pal().dark;
            style(ctx);
        }
        self.refresh_runs();
        self.capture_shortcut(ctx);
        ctx.request_repaint_after(Duration::from_secs(2));

        egui::SidePanel::left("nav")
            .show_separator_line(false)
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(pal().side).inner_margin(egui::Margin { left: 14.0, right: 14.0, top: 26.0, bottom: 18.0 }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(self.avatar.id(), r, uv, Color32::WHITE);
                    ui.label(RichText::new("Lizi").size(22.0).strong());
                });
                ui.add_space(14.0);
                for (t, name) in [
                    (Tab::Overview, "Overview"),
                    (Tab::Shortcuts, "Shortcuts"),
                    (Tab::Models, "Models"),
                    (Tab::Voice, "Voice"),
                    (Tab::Appearance, "Appearance"),
                    (Tab::Memory, "Memory"),
                    (Tab::History, "History"),
                    (Tab::Privacy, "Privacy"),
                ] {
                    if crate::kit::nav_item(ui, name, self.tab == t) {
                        self.tab = t;
                        self.recording = None;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(RichText::new("on-device · no network").color(pal().green).size(12.0));
                    ui.label(RichText::new("v0.1 · Kaya PS4").color(pal().muted).size(12.0));
                });
            });

        let dirty = self.edit != self.saved;
        let settings_tab = matches!(self.tab, Tab::Shortcuts | Tab::Models | Tab::Voice | Tab::Appearance);
        if settings_tab || self.toast.is_some() {
            egui::TopBottomPanel::bottom("savebar")
                .frame(egui::Frame::none().fill(pal().bg).inner_margin(egui::Margin { left: 48.0, right: 40.0, top: 10.0, bottom: 22.0 }))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some((m, ok, t)) = &self.toast {
                            if t.elapsed() < Duration::from_secs(5) {
                                ui.label(RichText::new(m).color(if *ok { pal().green } else { pal().red }));
                            }
                        }
                        if settings_tab {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                use crate::kit::{button_ex, Size, Variant};
                                if button_ex(ui, "Save", Variant::Default, Size::Lg, dirty).clicked() {
                                    self.save();
                                }
                                if dirty && button_ex(ui, "Discard", Variant::Ghost, Size::Lg, true).clicked() {
                                    self.edit = self.saved.clone();
                                }
                                if !dirty && button_ex(ui, "Reset to defaults", Variant::Ghost, Size::Lg, true).clicked() {
                                    self.edit = Settings::default();
                                }
                                if dirty {
                                    ui.label(RichText::new("Unsaved changes").size(13.0).color(pal().muted));
                                }
                            });
                        }
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal().bg).inner_margin(egui::Margin { left: 48.0, right: 20.0, top: 40.0, bottom: 0.0 }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(640.0);
                    match self.tab {
                    Tab::Overview => self.overview(ui),
                    Tab::Shortcuts => self.shortcuts(ui),
                    Tab::Models => self.models(ui),
                    Tab::Voice => self.voice(ui),
                    Tab::Appearance => self.appearance(ui),
                    Tab::Memory => self.memory_page(ui),
                    Tab::History => self.history(ui),
                    Tab::Privacy => self.privacy(ui),
                    }
                    ui.add_space(30.0);
                });
            });
    }
}
