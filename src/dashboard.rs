//! Dashboard window (`drishti.exe --dashboard`, opened from the tray menu):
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

// ---------- look (matches the island) ----------
const BG: Color32 = Color32::from_rgb(14, 14, 18);
const SIDE: Color32 = Color32::from_rgb(20, 20, 26);
const CARD: Color32 = Color32::from_rgb(28, 28, 36);
const TEXT: Color32 = Color32::from_rgb(245, 245, 247);
const MUTED: Color32 = Color32::from_rgb(150, 150, 165);
const GREEN: Color32 = Color32::from_rgb(52, 199, 89);
const AMBER: Color32 = Color32::from_rgb(255, 179, 64);
const RED: Color32 = Color32::from_rgb(255, 69, 58);
const BLUE: Color32 = Color32::from_rgb(10, 132, 255);
const TARGET_MS: f64 = 1500.0;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    Shortcuts,
    Models,
    Voice,
    Appearance,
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
    let icon = egui::IconData { rgba: crate::tray::icon_rgba(64), width: 64, height: 64 };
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
}

fn check_port(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// Background poller: Ollama models + whisper port, every 3 s.
fn spawn_status_poller(status: Arc<Mutex<Status>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(1500))
            .no_proxy()
            .build()
            .expect("http client");
        loop {
            let tags: Option<serde_json::Value> = client
                .get(format!("{}/api/tags", config::OLLAMA_URL))
                .send()
                .ok()
                .and_then(|r| r.json().ok());
            let mut models: Vec<String> = tags
                .as_ref()
                .and_then(|v| v["models"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|m| m["name"].as_str().map(String::from))
                .collect();
            models.sort();
            {
                let mut s = status.lock().unwrap();
                s.ollama = Some(tags.is_some());
                s.whisper = Some(check_port(config::WHISPER_PORT));
                if tags.is_some() {
                    s.models = models;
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

fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(b) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), egui::FontData::from_owned(b));
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.override_text_color = Some(TEXT);
    v.extreme_bg_color = Color32::from_rgb(20, 20, 26);
    v.selection.bg_fill = BLUE.linear_multiply(0.5);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(10.0);
    }
    v.widgets.noninteractive.rounding = Rounding::same(10.0);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 40, 50);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 52, 64);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(24.0));
    });
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(16.0))
        .inner_margin(vec2(18.0, 16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn section(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(16.0).strong());
    if !sub.is_empty() {
        ui.label(RichText::new(sub).color(MUTED).size(13.0));
    }
    ui.add_space(4.0);
}

fn status_pill(ui: &mut Ui, label: &str, state: Option<bool>, detail: &str) {
    let (c, t) = match state {
        Some(true) => (GREEN, "Running"),
        Some(false) => (RED, "Not running"),
        None => (MUTED, "Checking…"),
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
        ui.label(RichText::new(detail).color(MUTED).size(12.5));
    });
}

fn stat(ui: &mut Ui, value: String, label: &str, color: Color32) {
    card(ui, |ui| {
        ui.label(RichText::new(value).size(26.0).strong().color(color));
        ui.label(RichText::new(label).color(MUTED).size(12.5));
    });
}

fn primary(ui: &mut Ui, text: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(text).color(Color32::from_rgb(10, 10, 12)).strong())
            .fill(Color32::from_rgb(245, 245, 247))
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
            ui.label(RichText::new("Ollama not reachable: no models listed").color(MUTED));
        }
    });
    if !value.is_empty() && !models.is_empty() && !models.contains(value) {
        ui.label(RichText::new(format!("⚠ '{value}' is not pulled. Run: ollama pull {value}")).color(AMBER).size(12.5));
    }
}

impl Dashboard {
    fn new(ctx: &egui::Context) -> Self {
        style(ctx);
        let status = Arc::new(Mutex::new(Status::default()));
        spawn_status_poller(status.clone(), ctx.clone());
        let s = settings::get();
        // Optional start page, e.g. DRISHTI_DASH_TAB=models (handy for screenshots).
        let tab = match std::env::var("DRISHTI_DASH_TAB").unwrap_or_default().as_str() {
            "shortcuts" => Tab::Shortcuts,
            "models" => Tab::Models,
            "voice" => Tab::Voice,
            "appearance" => Tab::Appearance,
            "history" => Tab::History,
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
                self.toast("Saved. Drishti picked up the changes.", true);
            }
            Err(e) => self.toast(format!("Could not save: {e}"), false),
        }
    }

    // ---------- pages ----------

    fn overview(&mut self, ui: &mut Ui) {
        let st = self.status.lock().unwrap().clone();
        ui.heading("Overview");
        ui.label(RichText::new("Everything runs on this laptop. Nothing is sent to the internet.").color(MUTED));
        ui.add_space(6.0);

        ui.columns(3, |c| {
            status_pill(&mut c[0], "Ollama", st.ollama, &format!("{} models installed", st.models.len()));
            status_pill(&mut c[1], "Whisper (voice)", st.whisper, &format!("127.0.0.1:{}", config::WHISPER_PORT));
            status_pill(&mut c[2], "Drishti", Some(platform::own_hwnd().is_some()), "tray app with shortcuts");
        });

        let totals: Vec<f64> = self.runs.iter().map(|r| r.total_ms).collect();
        let under = totals.iter().filter(|t| **t < TARGET_MS).count();
        let pct = if totals.is_empty() { 0.0 } else { under as f64 * 100.0 / totals.len() as f64 };
        let p50 = percentile(totals.clone(), 0.5);
        let p95 = percentile(totals.clone(), 0.95);
        let col = |ms: f64| if ms < TARGET_MS { GREEN } else { AMBER };

        ui.add_space(4.0);
        ui.columns(4, |c| {
            stat(&mut c[0], format!("{}", totals.len()), "runs", TEXT);
            stat(&mut c[1], format!("{:.2} s", p50 / 1000.0), "median (p50)", col(p50));
            stat(&mut c[2], format!("{:.2} s", p95 / 1000.0), "p95", col(p95));
            stat(&mut c[3], format!("{pct:.0}%"), "under 1.5 s", if pct >= 80.0 { GREEN } else { AMBER });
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
                    ui.label(RichText::new(h).color(MUTED).size(12.5));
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
        p.rect_filled(rect, 10.0, Color32::from_rgb(20, 20, 26));
        if runs.is_empty() {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "No runs yet. Press your shortcut in any app.", egui::FontId::proportional(13.0), MUTED);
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
            let c = if r.total_ms < TARGET_MS { GREEN } else { AMBER };
            let hit = resp.hover_pos().map_or(false, |hp| hp.x >= x - slot * 0.18 && hp.x < x + slot * 0.82);
            p.rect_filled(bar, 4.0, if hit { c } else { c.linear_multiply(0.75) });
            if hit {
                hovered = Some(*r);
            }
        }
        let ty = y_of(TARGET_MS);
        p.line_segment([pos2(inner.left(), ty), pos2(inner.right(), ty)], Stroke::new(1.0_f32, Color32::from_white_alpha(90)));
        p.text(pos2(inner.right(), ty - 3.0), egui::Align2::RIGHT_BOTTOM, "1.5 s", egui::FontId::proportional(11.0), MUTED);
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
                ui.label(RichText::new(sub).color(MUTED).size(12.5));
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
                    ("Press the new keys…".to_string(), BLUE.linear_multiply(0.35))
                } else {
                    (value.clone(), Color32::from_rgb(40, 40, 50))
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
        ui.label(RichText::new("Click Change, then press the new key combination (Esc to cancel).").color(MUTED));
        card(ui, |ui| {
            self.shortcut_row(ui, Recording::Act, "Read screen", "Captures the active window and suggests the next step");
            ui.separator();
            self.shortcut_row(ui, Recording::Voice, "Voice", "Say what you want; stops when you stop talking");
        });
        card(ui, |ui| {
            section(ui, "In the island", "");
            egui::Grid::new("fixedkeys").spacing(vec2(30.0, 8.0)).show(ui, |ui| {
                for (k, d) in [("Ctrl+Enter", "Approve"), ("Esc", "Cancel"), ("Click outside", "Cancel")] {
                    ui.label(RichText::new(k).monospace());
                    ui.label(RichText::new(d).color(MUTED));
                    ui.end_row();
                }
            });
        });
    }

    fn models(&mut self, ui: &mut Ui) {
        let models = self.status.lock().unwrap().models.clone();
        ui.heading("Models");
        ui.label(RichText::new("All models run in Ollama on this laptop. On a 6 GB GPU, keep them small.").color(MUTED));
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
        ui.label(RichText::new("Speech-to-text runs in whisper.cpp on this laptop. Audio is never saved.").color(MUTED));
        status_pill(ui, "Whisper server", whisper, "Started automatically from the drishti-rs\\whisper folder (run setup.bat once).");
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
            ui.label(RichText::new("Language changes apply after restarting Drishti (whisper-server restarts).").color(MUTED).size(12.0));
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
            p.rect_filled(pill, 18.0, Color32::from_rgba_unmultiplied(16, 16, 20, self.edit.glass_alpha));
            p.rect_stroke(pill, 18.0, Stroke::new(1.0_f32, Color32::from_white_alpha(34)));
            p.text(pill.center(), egui::Align2::CENTER_CENTER, "Reading your screen…", egui::FontId::proportional(14.0), TEXT);
        });
        card(ui, |ui| {
            section(ui, "Chat apps", "Share of the window taken by the chat list on the left (ignored when picking the message to reply to).");
            ui.add(egui::Slider::new(&mut self.edit.chat_sidebar, 0.0..=0.5).step_by(0.01).text("chat list width"));
            ui.label(RichText::new("WhatsApp desktop maximised ≈ 0.28. WhatsApp Web in a narrow window: try 0.35–0.40.").color(MUTED).size(12.5));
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
        ui.label(RichText::new("Timings only: screen content and replies are never stored.").color(MUTED));
        card(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("hist").striped(true).num_columns(6).spacing(vec2(22.0, 8.0)).show(ui, |ui| {
                    for h in ["Time", "Task", "App", "OCR", "Model", "Total"] {
                        ui.label(RichText::new(h).color(MUTED).size(12.5));
                    }
                    ui.end_row();
                    for r in self.runs.iter().rev().take(200) {
                        ui.label(RichText::new(&r.time).size(13.0));
                        ui.label(&r.task);
                        ui.label(RichText::new(&r.app).color(MUTED));
                        ui.label(format!("{:.0} ms", r.ocr_ms));
                        ui.label(format!("{:.0} ms", r.model_ms));
                        let c = if r.total_ms < TARGET_MS { GREEN } else { AMBER };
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
            ui.label(RichText::new("Nothing.").size(20.0).strong().color(GREEN));
            for line in [
                "Screenshots are captured into memory, read with Windows OCR, and discarded.",
                "The AI model runs in Ollama at 127.0.0.1:11434 (this computer only).",
                "Voice is transcribed by whisper.cpp at 127.0.0.1:8178 (this computer only). Audio is never saved.",
                "The app's HTTP library is built without HTTPS support, so it cannot reach the internet.",
                "Nothing runs, is pasted, or is saved until you click Approve.",
            ] {
                ui.label(format!("•  {line}"));
            }
        });
        card(ui, |ui| {
            section(ui, "Prove it in the demo", "");
            for line in [
                "Turn on airplane mode and run all tasks: they still work.",
                "Resource Monitor → Network: drishti.exe and ollama.exe send nothing outside.",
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
        self.refresh_runs();
        self.capture_shortcut(ctx);
        ctx.request_repaint_after(Duration::from_secs(2));

        egui::SidePanel::left("nav")
            .exact_width(210.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(SIDE).inner_margin(vec2(14.0, 18.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    let p = ui.painter();
                    p.circle_filled(r.center(), 14.0, Color32::from_rgb(100, 100, 255));
                    p.circle_filled(r.center(), 7.5, Color32::WHITE);
                    p.circle_filled(r.center(), 3.5, Color32::from_rgb(20, 20, 40));
                    ui.label(RichText::new("Drishti").size(20.0).strong());
                });
                ui.add_space(14.0);
                for (t, name) in [
                    (Tab::Overview, "Overview"),
                    (Tab::Shortcuts, "Shortcuts"),
                    (Tab::Models, "Models"),
                    (Tab::Voice, "Voice"),
                    (Tab::Appearance, "Appearance"),
                    (Tab::History, "History"),
                    (Tab::Privacy, "Privacy"),
                ] {
                    let sel = self.tab == t;
                    let b = egui::Button::new(RichText::new(name).size(15.0).color(if sel { TEXT } else { MUTED }))
                        .fill(if sel { Color32::from_rgb(44, 44, 56) } else { Color32::TRANSPARENT })
                        .rounding(Rounding::same(10.0))
                        .min_size(vec2(182.0, 36.0));
                    if ui.add(b).clicked() {
                        self.tab = t;
                        self.recording = None;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(RichText::new("on-device · no network").color(GREEN).size(12.0));
                    ui.label(RichText::new("v0.1 · Kaya PS4").color(MUTED).size(12.0));
                });
            });

        let dirty = self.edit != self.saved;
        let settings_tab = matches!(self.tab, Tab::Shortcuts | Tab::Models | Tab::Voice | Tab::Appearance);
        if settings_tab || self.toast.is_some() {
            egui::TopBottomPanel::bottom("savebar")
                .frame(egui::Frame::none().fill(SIDE).inner_margin(vec2(20.0, 10.0)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some((m, ok, t)) = &self.toast {
                            if t.elapsed() < Duration::from_secs(5) {
                                ui.label(RichText::new(m).color(if *ok { GREEN } else { RED }));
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
                                    ui.label(RichText::new("Unsaved changes").color(AMBER));
                                }
                            });
                        }
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(vec2(26.0, 22.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Overview => self.overview(ui),
                    Tab::Shortcuts => self.shortcuts(ui),
                    Tab::Models => self.models(ui),
                    Tab::Voice => self.voice(ui),
                    Tab::Appearance => self.appearance(ui),
                    Tab::History => self.history(ui),
                    Tab::Privacy => self.privacy(ui),
                });
            });
    }
}
