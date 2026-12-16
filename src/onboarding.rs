//! First-run setup (`lizi.exe --onboarding`), also reachable from
//! Dashboard → Overview → "Run setup again".
//!
//! Four quiet screens: Welcome → Engine → Model → Ready. Only what Lizi needs to
//! work is asked; voice, memory, theme and the rest keep their defaults and live in
//! the Dashboard.

use crate::config;
use crate::dashboard::style;
use crate::hotkey;
use crate::kit::{self, Size, Variant};
use crate::platform;
use crate::settings::{self, Settings};
use crate::theme::pal;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Key, Layout, Rect, RichText, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STEPS: usize = 4;
const W: f32 = 520.0;
const H: f32 = 500.0;
const PAD: f32 = 40.0;

#[derive(Clone)]
enum Conn {
    Checking,
    Ok(Vec<String>),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Rec {
    Act,
    Voice,
}

pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(config::SETUP_TITLE)
            .with_inner_size([W, H])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(crate::icons::app_icon(256)),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(config::SETUP_TITLE, options, Box::new(|cc| Ok(Box::new(Wizard::new(&cc.egui_ctx)))))
}

/// NVIDIA GPU name and memory (MB), if `nvidia-smi` is available.
fn detect_gpu() -> Option<(String, u32)> {
    let mut c = std::process::Command::new("nvidia-smi");
    c.args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().ok()?;
    let line = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
    let (name, mb) = line.rsplit_once(',')?;
    Some((name.trim().to_string(), mb.trim().parse().ok()?))
}

/// Recommended Ollama models for this GPU: (text, vision, one-line why).
fn recommend(gpu: &Option<(String, u32)>) -> (&'static str, &'static str, String) {
    let short = |n: &str| n.replace("NVIDIA ", "").replace("GeForce ", "").replace(" Laptop GPU", "");
    match gpu {
        Some((n, mb)) if *mb >= 10_000 => ("qwen3:4b", "qwen3-vl:8b", format!("{} · {} GB", short(n), mb / 1024)),
        Some((n, mb)) if *mb >= 5_500 => ("qwen3:1.7b", "qwen3-vl:4b-instruct", format!("{} · {} GB", short(n), (mb + 512) / 1024)),
        Some((n, mb)) => ("qwen3:1.7b", "qwen3-vl:2b", format!("{} · {} GB", short(n), (mb + 512) / 1024)),
        None => ("qwen3:1.7b", "qwen3-vl:2b", "No GPU found, small models run best".into()),
    }
}

pub struct Wizard {
    step: usize,
    s: Settings,
    saved: Settings,
    conn: Arc<Mutex<Conn>>,
    pulls: Arc<Mutex<HashMap<String, String>>>,
    gpu: Option<(String, u32)>,
    rec: Option<Rec>,
    error: Option<String>,
    logo: egui::TextureHandle,
}

impl Wizard {
    fn new(ctx: &egui::Context) -> Self {
        style(ctx);
        let saved = settings::get();
        let w = Self {
            // LIZI_SETUP_STEP=0..3 opens a given screen (handy for screenshots).
            step: std::env::var("LIZI_SETUP_STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(STEPS - 1),
            s: saved.clone(),
            saved,
            conn: Arc::new(Mutex::new(Conn::Checking)),
            pulls: Arc::new(Mutex::new(HashMap::new())),
            gpu: detect_gpu(),
            rec: None,
            error: None,
            logo: crate::icons::logo_texture(ctx),
        };
        w.test_connection(ctx);
        w
    }

    fn test_connection(&self, ctx: &egui::Context) {
        *self.conn.lock().unwrap() = Conn::Checking;
        let (engine, url, conn, ctx) = (self.s.engine.clone(), self.s.llm_url.clone(), self.conn.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = match crate::llm::list_models(&engine, &url, 2500) {
                Ok(m) => Conn::Ok(m),
                Err(e) => Conn::Failed(format!("{e}")),
            };
            *conn.lock().unwrap() = r;
            ctx.request_repaint();
        });
    }

    fn pull(&self, model: &str, ctx: &egui::Context) {
        let (url, m, pulls, ctx) = (self.s.llm_url.clone(), model.to_string(), self.pulls.clone(), ctx.clone());
        pulls.lock().unwrap().insert(m.clone(), "Downloading…".into());
        let conn = self.conn.clone();
        std::thread::spawn(move || {
            let r = crate::llm::pull_model(&url, &m);
            pulls.lock().unwrap().insert(m.clone(), match r {
                Ok(()) => "Downloaded".into(),
                Err(e) => format!("Failed: {e}"),
            });
            if let Ok(list) = crate::llm::list_models("ollama", &url, 2500) {
                *conn.lock().unwrap() = Conn::Ok(list);
            }
            ctx.request_repaint();
        });
    }

    fn models(&self) -> Vec<String> {
        match &*self.conn.lock().unwrap() {
            Conn::Ok(m) => m.clone(),
            _ => vec![],
        }
    }

    fn finish(&mut self, ctx: &egui::Context) {
        for combo in [&mut self.s.act_hotkey, &mut self.s.voice_hotkey] {
            if let Some(n) = hotkey::normalize(combo) {
                *combo = n;
            }
        }
        if self.s.act_hotkey == self.s.voice_hotkey {
            self.error = Some("The two shortcuts must be different".into());
            return;
        }
        for (old, new) in [(self.saved.act_hotkey.clone(), self.s.act_hotkey.clone()), (self.saved.voice_hotkey.clone(), self.s.voice_hotkey.clone())] {
            if old != new && !platform::hotkey_available(&new) {
                self.error = Some(format!("{new} is taken by another app"));
                return;
            }
        }
        // Use the memory model if it's there; otherwise memory falls back to keywords.
        if !self.models().iter().any(|m| m.starts_with(&self.s.embed_model)) && self.s.engine != "ollama" {
            self.s.embed_model = String::new();
        }
        self.s.code_model = String::new(); // one model in memory = no reload delays
        self.s.onboarded = true;
        match settings::save(&self.s) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.error = Some(format!("Couldn't save: {e}")),
        }
    }

    // ---------- small pieces ----------

    fn title(ui: &mut Ui, t: &str, sub: &str) {
        ui.label(RichText::new(t).size(22.0).strong().color(pal().text));
        ui.add_space(2.0);
        ui.label(RichText::new(sub).size(14.0).color(pal().muted));
        ui.add_space(26.0);
    }

    fn field_label(ui: &mut Ui, t: &str) {
        ui.label(RichText::new(t).size(12.5).color(pal().muted));
        ui.add_space(2.0);
    }

    /// Coloured dot + short text on one line.
    fn status(ui: &mut Ui, color: Color32, text: &str) -> egui::Response {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.5, color);
            ui.add_space(2.0);
            ui.label(RichText::new(text).size(13.0).color(pal().muted))
        })
        .inner
    }

    /// "Ctrl+Shift+Space" as key caps; the whole thing is clickable.
    fn keys(ui: &mut Ui, combo: &str, recording: bool) -> egui::Response {
        let p = pal();
        let font = FontId::monospace(12.0);
        let parts: Vec<String> = if recording { vec!["Press keys…".into()] } else { combo.split('+').map(|s| s.trim().to_string()).collect() };
        let widths: Vec<f32> = parts.iter().map(|k| ui.painter().layout_no_wrap(k.clone(), font.clone(), p.text).size().x + 14.0).collect();
        let total = widths.iter().sum::<f32>() + 4.0 * (parts.len() as f32 - 1.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(total, 26.0), Sense::click());
        let mut x = rect.left();
        for (k, w) in parts.iter().zip(widths) {
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
            let (fill, stroke) = if recording {
                (p.blue.gamma_multiply(0.25), Stroke::new(1.0_f32, p.blue))
            } else if resp.hovered() {
                (p.accent, Stroke::new(1.0_f32, p.muted.gamma_multiply(0.6)))
            } else {
                (p.secondary, Stroke::new(1.0_f32, p.border))
            };
            ui.painter().rect(r, 6.0, fill, stroke);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, k, font.clone(), p.text);
            x += w + 4.0;
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click, then press new keys")
    }

    fn row(ui: &mut Ui, label: &str, right: impl FnOnce(&mut Ui)) {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.label(RichText::new(label).size(14.5).color(pal().text));
            ui.with_layout(Layout::right_to_left(Align::Center), right);
        });
    }

    fn model_combo(&mut self, ui: &mut Ui, id: &str, value: &mut String, models: &[String], none: &str, recommended: &str, ctx: &egui::Context) {
        let shown = if value.is_empty() { none.to_string() } else { value.clone() };
        egui::ComboBox::from_id_salt(id).width(ui.available_width()).height(260.0).selected_text(shown).show_ui(ui, |ui| {
            if !none.is_empty() {
                ui.selectable_value(value, String::new(), none);
            }
            if !recommended.is_empty() && !models.iter().any(|m| m == recommended) {
                ui.selectable_value(value, recommended.to_string(), format!("{recommended}   recommended"));
            }
            for m in models {
                let l = if m == recommended { format!("{m}   recommended") } else { m.clone() };
                ui.selectable_value(value, m.clone(), l);
            }
        });
        // A picked model that isn't on the server yet.
        if !value.is_empty() && !models.contains(value) {
            ui.add_space(6.0);
            if self.s.engine == "ollama" {
                let st = self.pulls.lock().unwrap().get(value.as_str()).cloned();
                match st.as_deref() {
                    Some("Downloading…") => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(12.0));
                            ui.label(RichText::new(format!("Downloading {value}… this can take a few minutes")).size(13.0).color(pal().muted));
                        });
                    }
                    Some(s) if s.starts_with("Failed") => {
                        Self::status(ui, pal().red, "Download failed, check your internet").on_hover_text(s);
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            Self::status(ui, pal().amber, "Not downloaded yet");
                            ui.add_space(6.0);
                            if kit::button_ex(ui, "Download", Variant::Secondary, Size::Sm, true).clicked() {
                                self.pull(value, ctx);
                            }
                        });
                    }
                }
            } else {
                Self::status(ui, pal().amber, &format!("Not loaded in {}", config::engine_name(&self.s.engine)));
            }
        }
    }

    // ---------- screens ----------

    fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(46.0);
            let (r, _) = ui.allocate_exact_size(vec2(112.0, 112.0), Sense::hover());
            ui.painter().image(self.logo.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(22.0);
            ui.label(RichText::new("Hi, I'm Lizi").size(28.0).strong().color(pal().text));
            ui.add_space(6.0);
            ui.label(RichText::new("Press a shortcut and I'll help with what's on your screen.").size(14.5).color(pal().muted));
            ui.label(RichText::new("Everything runs on this computer.").size(14.5).color(pal().muted));
        });
    }

    fn engine(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        Self::title(ui, "Where do your models run?", "Not sure? Pick Ollama.");
        let mut changed = false;
        let items: Vec<(String, &str)> = config::ENGINES
            .iter()
            .map(|(k, _, _)| {
                let short = match *k {
                    "ollama" => "Ollama",
                    "lmstudio" => "LM Studio",
                    "llamacpp" => "llama.cpp",
                    _ => "Other",
                };
                (k.to_string(), short)
            })
            .collect();
        let before = self.s.engine.clone();
        if kit::tabs(ui, &mut self.s.engine, &items) && before != self.s.engine {
            if let Some((_, _, url)) = config::ENGINES.iter().find(|(k, _, _)| *k == self.s.engine) {
                self.s.llm_url = url.to_string();
            }
            changed = true;
        }
        ui.add_space(22.0);
        Self::field_label(ui, "Address");
        let r = ui.add(egui::TextEdit::singleline(&mut self.s.llm_url).desired_width(ui.available_width()).margin(vec2(10.0, 7.0)).font(egui::TextStyle::Monospace));
        if r.lost_focus() {
            changed = true;
        }
        ui.add_space(10.0);
        match self.conn.lock().unwrap().clone() {
            Conn::Checking => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(RichText::new("Connecting…").size(13.0).color(pal().muted));
                });
            }
            Conn::Ok(m) => {
                Self::status(ui, pal().green, &format!("Connected · {} model{}", m.len(), if m.len() == 1 { "" } else { "s" }));
            }
            Conn::Failed(e) => {
                let hint = match self.s.engine.as_str() {
                    "ollama" => "Ollama isn't running. Get it at ollama.com and open it.",
                    "lmstudio" => "LM Studio's server is off. Developer → Start server.",
                    _ => "Nothing is answering at this address.",
                };
                ui.horizontal(|ui| {
                    Self::status(ui, pal().red, hint).on_hover_text(e);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if kit::button_ex(ui, "Retry", Variant::Ghost, Size::Sm, true).clicked() {
                            changed = true;
                        }
                    });
                });
            }
        }
        if let Some(p) = config::url_problem(&self.s.llm_url) {
            ui.add_space(4.0);
            Self::status(ui, pal().amber, &p.to_string());
        }
        if changed {
            self.test_connection(ctx);
        }
    }

    fn models_step(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let models = self.models();
        let ollama = self.s.engine == "ollama";
        let (rec_text, rec_vision, gpu) = recommend(&self.gpu);
        let (rec_text, rec_vision) = if ollama { (rec_text, rec_vision) } else { ("", "") };
        let sub = if ollama { format!("Picked for your {gpu}.") } else { format!("From what's loaded in {}.", config::engine_name(&self.s.engine)) };
        let sub = if self.gpu.is_none() && ollama { gpu } else { sub };
        Self::title(ui, "Pick a model", &sub);

        if ollama && (self.s.text_model.is_empty() || (!models.is_empty() && !models.contains(&self.s.text_model) && models.iter().all(|m| m != rec_text) && self.s.text_model != rec_text)) {
            self.s.text_model = rec_text.into();
        }
        let mut text = self.s.text_model.clone();
        let mut vision = self.s.vision_model.clone();

        Self::field_label(ui, "Main model");
        if !ollama && models.is_empty() {
            ui.add(egui::TextEdit::singleline(&mut text).hint_text("model name").desired_width(ui.available_width()).margin(vec2(10.0, 7.0)));
        } else {
            self.model_combo(ui, "text", &mut text, &models, "", rec_text, ctx);
        }
        ui.add_space(22.0);
        Self::field_label(ui, "For images (optional)");
        self.model_combo(ui, "vision", &mut vision, &models, "None", rec_vision, ctx);

        self.s.text_model = text;
        self.s.vision_model = vision;
    }

    fn ready(&mut self, ui: &mut Ui) {
        Self::title(ui, "You're all set", "I'll sit at the top of your screen. Press a shortcut anytime.");
        let act = self.s.act_hotkey.clone();
        let voice = self.s.voice_hotkey.clone();
        let rec = self.rec;
        let mut clicked: Option<Rec> = None;
        Self::row(ui, "Read my screen", |ui| {
            if Self::keys(ui, &act, rec == Some(Rec::Act)).clicked() {
                clicked = Some(Rec::Act);
            }
        });
        Self::row(ui, "Talk to me", |ui| {
            let on = self.s.voice_enabled;
            kit::switch(ui, &mut self.s.voice_enabled);
            if on {
                ui.add_space(10.0);
                if Self::keys(ui, &voice, rec == Some(Rec::Voice)).clicked() {
                    clicked = Some(Rec::Voice);
                }
            }
        });
        Self::row(ui, "Approve / cancel", |ui| {
            Self::keys(ui, "Esc", false);
            ui.add_space(4.0);
            Self::keys(ui, "Tab", false);
        });
        if let Some(c) = clicked {
            self.rec = if self.rec == Some(c) { None } else { Some(c) };
        }
        ui.add_space(14.0);
        ui.label(RichText::new("Voice, memory and the rest are in the Dashboard (tray icon).").size(12.5).color(pal().muted));
    }

    fn capture_keys(&mut self, ctx: &egui::Context) {
        let Some(which) = self.rec else { return };
        let ev = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = ev else { return };
        if key == Key::Escape {
            self.rec = None;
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
            self.error = Some("Hold Ctrl, Alt or Shift too".into());
            return;
        }
        if let Some(n) = hotkey::normalize(&format!("{}+{}", parts.join("+"), key.name())) {
            match which {
                Rec::Act => self.s.act_hotkey = n,
                Rec::Voice => self.s.voice_hotkey = n,
            }
            self.rec = None;
            self.error = None;
        }
    }

    /// Progress: four small dots, the current one a short pill.
    fn dots(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
        let mut x = rect.left();
        for i in 0..STEPS {
            let w = if i == self.step { 18.0 } else { 6.0 };
            let r = Rect::from_min_size(pos2(x, rect.center().y - 3.0), vec2(w, 6.0));
            let c = if i <= self.step { pal().text } else { pal().muted.gamma_multiply(0.45) };
            ui.painter().rect_filled(r, 3.0, c);
            x += w + 6.0;
        }
    }
}

impl eframe::App for Wizard {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.capture_keys(ctx);
        let busy = matches!(*self.conn.lock().unwrap(), Conn::Checking) || self.pulls.lock().unwrap().values().any(|v| v == "Downloading…");
        if busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        // Enter = next (not while typing a shortcut).
        let enter = self.rec.is_none() && ctx.input(|i| i.key_pressed(Key::Enter));

        egui::TopBottomPanel::bottom("nav")
            .frame(egui::Frame::none().fill(pal().bg).inner_margin(egui::Margin { left: PAD, right: PAD, top: 8.0, bottom: 26.0 }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(e) = &self.error {
                        ui.label(RichText::new(e).size(13.0).color(pal().red));
                    } else {
                        self.dots(ui);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let last = self.step == STEPS - 1;
                        let label = match self.step {
                            0 => "Get started",
                            s if s == STEPS - 1 => "Start Lizi",
                            _ => "Continue",
                        };
                        let can_next = self.step != 2 || !self.s.text_model.trim().is_empty();
                        if kit::button_ex(ui, label, Variant::Default, Size::Lg, can_next).clicked() || (enter && can_next) {
                            self.error = None;
                            if last {
                                self.finish(ctx);
                            } else {
                                self.step += 1;
                                self.rec = None;
                            }
                        }
                        if self.step > 0 && kit::button_ex(ui, "Back", Variant::Ghost, Size::Lg, true).clicked() {
                            self.step -= 1;
                            self.rec = None;
                            self.error = None;
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal().bg).inner_margin(egui::Margin { left: PAD, right: PAD, top: 40.0, bottom: 0.0 }))
            .show(ctx, |ui| match self.step {
                0 => self.welcome(ui),
                1 => self.engine(ui, ctx),
                2 => self.models_step(ui, ctx),
                _ => self.ready(ui),
            });
    }
}
