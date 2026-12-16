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
            let models = crate::llm::list_models(&st.engine, &config::llm_url(), 1500);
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
            std::thread::sleep(Duration::from_secs(3));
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
    v.window_fill = pal().bg;
    v.override_text_color = Some(pal().text);
    v.extreme_bg_color = pal().field;
    v.selection.bg_fill = pal().blue.linear_multiply(0.5);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(10.0);
    }
    v.widgets.noninteractive.rounding = Rounding::same(10.0);
    v.widgets.inactive.weak_bg_fill = pal().field;
    v.widgets.hovered.weak_bg_fill = pal().frost(60);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(24.0));
    });
}

pub(crate) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(pal().card)
        .rounding(Rounding::same(16.0))
        .inner_margin(vec2(18.0, 16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub(crate) fn section(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(16.0).strong());
    if !sub.is_empty() {
        ui.label(RichText::new(sub).color(pal().muted).size(13.0));
    }
    ui.add_space(4.0);
}

fn status_pill(ui: &mut Ui, label: &str, state: Option<bool>, detail: &str) {
    let (c, t) = match state {
        Some(true) => (pal().green, "Running"),
        Some(false) => (pal().red, "Not running"),
        None => (pal().muted, "Checking…"),
    };
    card(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, c);
            ui.label(RichText::new(label).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(t).color(c));
            });
        });
        ui.label(RichText::new(detail).color(pal().muted).size(12.5));
    });
}

fn stat(ui: &mut Ui, value: String, label: &str, color: Color32) {
    card(ui, |ui| {
        ui.label(RichText::new(value).size(26.0).strong().color(color));
        ui.label(RichText::new(label).color(pal().muted).size(12.5));
    });
}

/// iOS-style switch. Returns true when flipped.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let p = ui.painter();
    let bg = if *on { pal().green } else { pal().frost(70) };
    p.rect_filled(rect, 12.0, bg);
    let x = egui::lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    p.circle_filled(pos2(x, rect.center().y), 9.5, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A labelled switch row. Returns true when flipped.
pub(crate) fn switch_row(ui: &mut Ui, on: &mut bool, title: &str, sub: &str) -> bool {
    let mut flipped = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).strong());
            ui.label(RichText::new(sub).color(pal().muted).size(12.5));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            flipped = switch(ui, on);
        });
    });
    flipped
}

pub(crate) fn primary(ui: &mut Ui, text: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(text).color(pal().on_primary).strong())
            .fill(pal().primary)
            .rounding(Rounding::same(999.0)),
    )
    .clicked()
}

fn model_combo(ui: &mut Ui, id: &str, value: &mut String, models: &[String], allow_same: bool) {
    let shown = if value.is_empty() { "Same as text model".to_string() } else { value.clone() };
    egui::ComboBox::from_id_salt(id).width(280.0).selected_text(shown).show_ui(ui, |ui| {
        if allow_same {
            ui.selectable_value(value, String::new(), "Same as text model");
        }
        for m in models {
            ui.selectable_value(value, m.clone(), m);
        }
        if models.is_empty() {
            ui.label(RichText::new("Ollama not reachable: no models listed").color(pal().muted));
        }
    });
    if !value.is_empty() && !models.is_empty() && !models.contains(value) {
        ui.label(RichText::new(format!("'{value}' is not downloaded. Run: ollama pull {value}")).color(pal().amber).size(12.5));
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

    fn features(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            section(ui, "Features", "Switch things on or off. Changes apply instantly.");
            let mut changed = false;
            changed |= switch_row(ui, &mut self.edit.memory_enabled, "Memory",
                "Remember what Lizi sees and what you approve, for more relevant answers");
            ui.separator();
            changed |= switch_row(ui, &mut self.edit.voice_enabled, "Voice",
                &format!("{} to talk to Lizi (restart Lizi to start/stop the speech engine)", self.saved.voice_hotkey));
            ui.separator();
            changed |= switch_row(ui, &mut self.edit.tasks_enabled, "Tasks",
                "Voice commands that do things: open apps, files, volume, timers…");
            ui.separator();
            changed |= switch_row(ui, &mut self.edit.explain_replies, "Explain before replying",
                "Shows \"They: …\" so replies are more accurate (≈0.2 s slower)");
            if changed {
                self.save_switches();
            }
        });
    }

    fn memory_page(&mut self, ui: &mut Ui) {
        if self.mem_loaded.map_or(true, |t| t.elapsed() > Duration::from_secs(3)) {
            let kind = (!self.mem_kind.is_empty()).then_some(self.mem_kind.as_str());
            self.mem_items = crate::memory::list(&self.mem_filter, kind, 300);
            self.mem_loaded = Some(Instant::now());
        }
        ui.horizontal(|ui| {
            ui.heading("Memory");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.confirm_clear {
                    if ui.button(RichText::new("Yes, delete all").color(pal().red)).clicked() {
                        match crate::memory::clear() {
                            Ok(()) => self.toast("Memory cleared", true),
                            Err(e) => self.toast(format!("Could not clear: {e}"), false),
                        }
                        self.confirm_clear = false;
                        self.mem_loaded = None;
                    }
                    if ui.button("Keep").clicked() {
                        self.confirm_clear = false;
                    }
                } else if ui.button("Clear all").clicked() {
                    self.confirm_clear = true;
                }
                if ui.button("Open folder").clicked() {
                    if let Some(d) = crate::memory::path().parent() {
                        let _ = platform::open_file(d);
                    }
                }
            });
        });
        ui.label(RichText::new(format!("{} items · {}", crate::memory::count(), crate::memory::path().display())).color(pal().muted).size(12.5));

        card(ui, |ui| {
            if switch_row(ui, &mut self.edit.memory_enabled, "Remember things",
                "Off = Lizi stops saving and stops using memories") {
                self.save_switches();
            }
        });

        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.mem_filter).hint_text("Search memories…").desired_width(220.0));
            if r.changed() {
                self.mem_loaded = None;
            }
            for (k, name) in [("", "All"), ("reply", "Replies"), ("chat", "Chats"), ("screen", "Screens"), ("fix", "Fixes"), ("task", "Tasks")] {
                if ui.selectable_label(self.mem_kind == k, name).clicked() {
                    self.mem_kind = k.to_string();
                    self.mem_loaded = None;
                }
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
        for it in &self.mem_items {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (c, name) = match it.kind.as_str() {
                        "reply" => (pal().green, "Reply"),
                        "chat" => (pal().blue, "Chat"),
                        "fix" => (pal().amber, "Fix"),
                        "task" => (pal().amber, "Task"),
                        _ => (pal().muted, "Screen"),
                    };
                    egui::Frame::none().fill(c.linear_multiply(0.25)).rounding(Rounding::same(999.0)).inner_margin(vec2(9.0, 2.0))
                        .show(ui, |ui| ui.label(RichText::new(name).color(c).size(12.0).strong()));
                    let age = (now - it.ts).max(0);
                    let ago = if age < 3600 { format!("{} min ago", age / 60) } else if age < 86_400 { format!("{} h ago", age / 3600) } else { format!("{} d ago", age / 86_400) };
                    ui.label(RichText::new(format!("{ago} · {} · {}", it.app, it.title)).color(pal().muted).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            delete = Some(it.id);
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
        if let Some(id) = delete {
            let _ = crate::memory::delete(id);
            self.mem_loaded = None;
        }
    }

    // ---------- pages ----------

    fn overview(&mut self, ui: &mut Ui) {
        let st = self.status.lock().unwrap().clone();
        ui.heading("Overview");
        ui.label(RichText::new("Everything runs on this laptop. Nothing is sent to the internet.").color(pal().muted));
        ui.add_space(6.0);

        self.features(ui);
        ui.horizontal(|ui| {
            if ui.button("Run setup again").clicked() {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--onboarding").spawn();
                }
            }
            ui.label(RichText::new("Walks through engine, models, voice and shortcuts again.").color(pal().muted).size(12.5));
        });
        ui.columns(3, |c| {
            status_pill(&mut c[0], config::engine_name(&self.saved.engine), st.ollama, &format!("{} models · {}", st.models.len(), config::llm_url()));
            status_pill(&mut c[1], "Whisper (voice)", st.whisper, &config::whisper_url());
            status_pill(&mut c[2], "Lizi", Some(platform::own_hwnd().is_some()), "tray app with shortcuts");
        });

        let totals: Vec<f64> = self.runs.iter().map(|r| r.total_ms).collect();
        let under = totals.iter().filter(|t| **t < TARGET_MS).count();
        let pct = if totals.is_empty() { 0.0 } else { under as f64 * 100.0 / totals.len() as f64 };
        let p50 = percentile(totals.clone(), 0.5);
        let p95 = percentile(totals.clone(), 0.95);
        let col = |ms: f64| if ms < TARGET_MS { pal().green } else { pal().amber };

        ui.add_space(4.0);
        ui.columns(4, |c| {
            stat(&mut c[0], format!("{}", totals.len()), "runs", pal().text);
            stat(&mut c[1], format!("{:.2} s", p50 / 1000.0), "median (p50)", col(p50));
            stat(&mut c[2], format!("{:.2} s", p95 / 1000.0), "p95", col(p95));
            stat(&mut c[3], format!("{pct:.0}%"), "under 1.5 s", if pct >= 80.0 { pal().green } else { pal().amber });
        });

        ui.add_space(4.0);
        card(ui, |ui| {
            section(ui, "Last 40 runs", "Total time per run. The line is the 1.5 s target.");
            self.chart(ui);
        });

        ui.add_space(4.0);
        card(ui, |ui| {
            section(ui, "By task", "");
            let mut tasks: Vec<String> = self.runs.iter().map(|r| r.task.clone()).collect();
            tasks.sort();
            tasks.dedup();
            egui::Grid::new("bytask").num_columns(4).spacing(vec2(28.0, 8.0)).show(ui, |ui| {
                for h in ["Task", "Runs", "Median", "Fastest"] {
                    ui.label(RichText::new(h).color(pal().muted).size(12.5));
                }
                ui.end_row();
                for t in tasks {
                    let v: Vec<f64> = self.runs.iter().filter(|r| r.task == t).map(|r| r.total_ms).collect();
                    let med = percentile(v.clone(), 0.5);
                    let min = v.iter().cloned().fold(f64::MAX, f64::min);
                    ui.label(&t);
                    ui.label(v.len().to_string());
                    ui.label(RichText::new(format!("{:.2} s", med / 1000.0)).color(col(med)));
                    ui.label(format!("{:.2} s", min / 1000.0));
                    ui.end_row();
                }
            });
        });
    }

    fn chart(&self, ui: &mut Ui) {
        let runs: Vec<&Run> = self.runs.iter().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 10.0, pal().field);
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
            ui.vertical(|ui| {
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(sub).color(pal().muted).size(12.5));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if rec { "Cancel" } else { "Change" };
                if ui.button(label).clicked() {
                    self.recording = if rec { None } else { Some(which) };
                }
                let value = match which {
                    Recording::Act => &self.edit.act_hotkey,
                    Recording::Voice => &self.edit.voice_hotkey,
                };
                let (text, fill) = if rec {
                    ("Press the new keys…".to_string(), pal().blue.linear_multiply(0.35))
                } else {
                    (value.clone(), pal().field)
                };
                egui::Frame::none().fill(fill).rounding(Rounding::same(10.0)).inner_margin(vec2(14.0, 7.0)).show(ui, |ui| {
                    ui.label(RichText::new(text).monospace().strong());
                });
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
        ui.label(RichText::new("Click Change, then press the new key combination (Esc to cancel).").color(pal().muted));
        card(ui, |ui| {
            self.shortcut_row(ui, Recording::Act, "Read screen", "Captures the active window and suggests the next step");
            ui.separator();
            self.shortcut_row(ui, Recording::Voice, "Voice", "Say what you want; stops when you stop talking");
        });
        card(ui, |ui| {
            section(ui, "In the island", "");
            egui::Grid::new("fixedkeys").spacing(vec2(30.0, 8.0)).show(ui, |ui| {
                for (k, d) in [("Tab", "Approve"), ("Esc", "Cancel"), ("Click outside", "Cancel")] {
                    ui.label(RichText::new(k).monospace());
                    ui.label(RichText::new(d).color(pal().muted));
                    ui.end_row();
                }
            });
        });
    }

    fn models(&mut self, ui: &mut Ui) {
        let models = self.status.lock().unwrap().models.clone();
        ui.heading("Models");
        ui.label(RichText::new("Models run in your local AI engine. On a 6 GB GPU, keep them small.").color(pal().muted));
        card(ui, |ui| {
            section(ui, "AI engine", "Which app runs your models, and where (host:port).");
            ui.horizontal(|ui| {
                for (key, name, default_url) in config::ENGINES {
                    if ui.selectable_label(self.edit.engine == *key, *name).clicked() && self.edit.engine != *key {
                        self.edit.engine = key.to_string();
                        self.edit.llm_url = default_url.to_string();
                    }
                }
            });
            ui.add(egui::TextEdit::singleline(&mut self.edit.llm_url).desired_width(340.0).font(egui::TextStyle::Monospace));
            if let Some(p) = config::url_problem(&self.edit.llm_url) {
                ui.label(RichText::new(p.to_string()).color(pal().amber).size(12.5));
            }
            if self.edit.engine != self.saved.engine || self.edit.llm_url != self.saved.llm_url {
                ui.label(RichText::new("Save & apply, then the model lists below refresh from the new engine.").color(pal().muted).size(12.5));
            }
        });
        card(ui, |ui| {
            section(ui, "Text model", "Terminal fixes, replies and suggestions. Fastest on your RTX 3050: qwen3:1.7b (≈1.0 s).");
            model_combo(ui, "text", &mut self.edit.text_model, &models, false);
        });
        card(ui, |ui| {
            section(ui, "Terminal-fix model", "Optional. A separate model means a reload (seconds) when switching.");
            model_combo(ui, "code", &mut self.edit.code_model, &models, true);
        });
        card(ui, |ui| {
            section(ui, "Vision model", "Used when the screen has little text (images, charts).");
            model_combo(ui, "vision", &mut self.edit.vision_model, &models, false);
            ui.add_space(6.0);
            ui.add(egui::Slider::new(&mut self.edit.min_ocr_words, 5..=80).text("use vision below this many words"));
        });
    }

    fn voice(&mut self, ui: &mut Ui) {
        let whisper = self.status.lock().unwrap().whisper;
        ui.heading("Voice");
        ui.label(RichText::new("Speech-to-text runs in whisper.cpp on this laptop. Audio is never saved.").color(pal().muted));
        status_pill(ui, "Whisper server", whisper, "Started automatically from the whisper folder when the address is local (run setup.bat once).");
        card(ui, |ui| {
            section(ui, "Speech server address", "whisper.cpp server (host:port). Restart Lizi after changing it.");
            ui.add(egui::TextEdit::singleline(&mut self.edit.whisper_url).desired_width(300.0).font(egui::TextStyle::Monospace));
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
            ui.add(egui::Slider::new(&mut self.edit.voice_silence_secs, 0.5..=3.0).step_by(0.1).suffix(" s").text("stop after this much silence"));
            ui.add(egui::Slider::new(&mut self.edit.voice_max_secs, 4.0..=30.0).step_by(1.0).suffix(" s").text("maximum recording length"));
        });
    }

    fn appearance(&mut self, ui: &mut Ui) {
        ui.heading("Appearance");
        card(ui, |ui| {
            section(ui, "Theme", "Night matches the Lizi website: a black island on a night-sky card.");
            ui.horizontal(|ui| {
                for (key, name) in [("dark", "Night"), ("light", "Day")] {
                    if ui.selectable_label(self.edit.theme == key, name).clicked() && self.edit.theme != key {
                        self.edit.theme = key.into();
                        let mut s = self.saved.clone();
                        s.theme = key.into();
                        if settings::save(&s).is_ok() {
                            self.saved.theme = key.into();
                            self.toast("Theme applied", true);
                        }
                    }
                }
            });
        });
        card(ui, |ui| {
            section(ui, "Island glass", "Lower = more see-through (harder to read over busy wallpapers).");
            let mut a = self.edit.glass_alpha as f32;
            ui.add(egui::Slider::new(&mut a, 120.0..=255.0).text("opacity"));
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
            ui.add(egui::Slider::new(&mut self.edit.chat_sidebar, 0.0..=0.5).step_by(0.01).text("chat list width"));
            ui.label(RichText::new("WhatsApp desktop maximised ≈ 0.28. WhatsApp Web in a narrow window: try 0.35–0.40.").color(pal().muted).size(12.5));
        });
    }

    fn history(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("History");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Open metrics.csv").clicked() {
                    let _ = platform::open_file(&metrics::path());
                }
            });
        });
        ui.label(RichText::new("Timings only: screen content and replies are never stored.").color(pal().muted));
        card(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("hist").striped(true).num_columns(6).spacing(vec2(22.0, 8.0)).show(ui, |ui| {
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
            if ui.button("Open Memory page").clicked() {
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
                if ui.button("Open settings.json").clicked() {
                    let _ = platform::open_file(&settings::path());
                }
                if ui.button("Open metrics.csv").clicked() {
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
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(pal().side).inner_margin(vec2(14.0, 18.0)))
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
                    let sel = self.tab == t;
                    let b = egui::Button::new(RichText::new(name).size(15.0).color(if sel { pal().text } else { pal().muted }))
                        .fill(if sel { pal().frost(22) } else { Color32::TRANSPARENT })
                        .rounding(Rounding::same(10.0))
                        .min_size(vec2(182.0, 36.0));
                    if ui.add(b).clicked() {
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
                .frame(egui::Frame::none().fill(pal().side).inner_margin(vec2(20.0, 10.0)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some((m, ok, t)) = &self.toast {
                            if t.elapsed() < Duration::from_secs(5) {
                                ui.label(RichText::new(m).color(if *ok { pal().green } else { pal().red }));
                            }
                        }
                        if settings_tab {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_enabled_ui(dirty, |ui| {
                                    if primary(ui, "Save & apply") {
                                        self.save();
                                    }
                                });
                                if dirty && ui.button("Discard").clicked() {
                                    self.edit = self.saved.clone();
                                }
                                if ui.button("Reset to defaults").clicked() {
                                    self.edit = Settings::default();
                                }
                                if dirty {
                                    ui.label(RichText::new("Unsaved changes").color(pal().amber));
                                }
                            });
                        }
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal().bg).inner_margin(vec2(26.0, 22.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Overview => self.overview(ui),
                    Tab::Shortcuts => self.shortcuts(ui),
                    Tab::Models => self.models(ui),
                    Tab::Voice => self.voice(ui),
                    Tab::Appearance => self.appearance(ui),
                    Tab::Memory => self.memory_page(ui),
                    Tab::History => self.history(ui),
                    Tab::Privacy => self.privacy(ui),
                });
            });
    }
}
