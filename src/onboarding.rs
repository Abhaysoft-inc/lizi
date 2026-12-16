//! First-run setup wizard (`lizi.exe --onboarding`). Also reachable later from
//! Dashboard → Overview → "Run setup again". Everything asked here can be changed
//! afterwards in the Dashboard.
//!
//! Steps: Welcome → AI engine → Models → Voice → Shortcuts → Preferences → Done.

use crate::config;
use crate::dashboard::{card, primary, section, style, switch_row};
use crate::hotkey;
use crate::platform;
use crate::settings::{self, Settings};
use crate::theme::pal;
use eframe::egui::{self, pos2, vec2, Align, Color32, Key, Layout, Rect, RichText, Rounding, Sense, Ui};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STEPS: [&str; 7] = ["Welcome", "AI engine", "Models", "Voice", "Shortcuts", "Preferences", "Done"];

#[derive(Clone)]
enum Conn {
    Idle,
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
            .with_inner_size([780.0, 600.0])
            .with_resizable(false)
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

/// Recommended Ollama models for this GPU: (text, vision, why).
fn recommend(gpu: &Option<(String, u32)>) -> (&'static str, &'static str, String) {
    match gpu {
        Some((name, mb)) if *mb >= 10_000 => ("qwen3:4b", "qwen3-vl:8b", format!("{name} ({} GB): room for bigger models", mb / 1024)),
        Some((name, mb)) if *mb >= 5_500 => (
            "qwen3:1.7b",
            "qwen3-vl:4b-instruct",
            format!("{name} ({} GB): fast small models keep replies under 1.5 s", (mb + 512) / 1024),
        ),
        Some((name, mb)) => ("qwen3:1.7b", "qwen3-vl:2b", format!("{name} ({} GB): the smallest models fit best", (mb + 512) / 1024)),
        None => ("qwen3:1.7b", "qwen3-vl:2b", "No NVIDIA GPU found: small models run best on CPU".into()),
    }
}

pub struct Wizard {
    step: usize,
    s: Settings,
    saved: Settings,
    conn: Arc<Mutex<Conn>>,
    pulls: Arc<Mutex<HashMap<String, String>>>,
    whisper_ok: Arc<Mutex<Option<bool>>>,
    gpu: Option<(String, u32)>,
    rec: Option<Rec>,
    error: Option<String>,
    avatar: egui::TextureHandle,
    custom_model: String,
}

impl Wizard {
    fn new(ctx: &egui::Context) -> Self {
        style(ctx);
        let saved = settings::get();
        let w = Self {
            // LIZI_SETUP_STEP=0..6 opens a given step (handy for screenshots).
            step: std::env::var("LIZI_SETUP_STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(STEPS.len() - 1),
            s: saved.clone(),
            saved,
            conn: Arc::new(Mutex::new(Conn::Idle)),
            pulls: Arc::new(Mutex::new(HashMap::new())),
            whisper_ok: Arc::new(Mutex::new(None)),
            gpu: detect_gpu(),
            rec: None,
            error: None,
            avatar: crate::icons::face_texture(ctx),
            custom_model: String::new(),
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

    fn test_whisper(&self, ctx: &egui::Context) {
        *self.whisper_ok.lock().unwrap() = None;
        let (url, out, ctx) = (self.s.whisper_url.clone(), self.whisper_ok.clone(), ctx.clone());
        std::thread::spawn(move || {
            use std::net::ToSocketAddrs;
            let (h, p) = config::host_port(&url, 8178);
            let ok = format!("{h}:{p}")
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.next())
                .map_or(false, |a| std::net::TcpStream::connect_timeout(&a, Duration::from_millis(400)).is_ok());
            *out.lock().unwrap() = Some(ok);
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
            self.error = Some("The two shortcuts must be different.".into());
            self.step = 4;
            return;
        }
        for (old, new) in [(self.saved.act_hotkey.clone(), self.s.act_hotkey.clone()), (self.saved.voice_hotkey.clone(), self.s.voice_hotkey.clone())] {
            if old != new && !platform::hotkey_available(&new) {
                self.error = Some(format!("{new} is already used by another app. Pick another."));
                self.step = 4;
                return;
            }
        }
        self.s.onboarded = true;
        match settings::save(&self.s) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.error = Some(format!("Could not save settings: {e}")),
        }
    }

    // ---------- widgets ----------

    fn steps_bar(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, name) in STEPS.iter().enumerate() {
                let (c, t) = if i == self.step {
                    (pal().primary, pal().text)
                } else if i < self.step {
                    (pal().green, pal().muted)
                } else {
                    (pal().frost(60), pal().muted)
                };
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, c);
                ui.label(RichText::new(*name).size(12.5).color(t));
                ui.add_space(4.0);
            }
        });
    }

    fn model_picker(&mut self, ui: &mut Ui, id: &str, value: &mut String, models: &[String], allow_none: &str, recommended: &str, ctx: &egui::Context) {
        let shown = if value.is_empty() { allow_none.to_string() } else { value.clone() };
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(id).width(300.0).selected_text(shown).show_ui(ui, |ui| {
                if !allow_none.is_empty() {
                    ui.selectable_value(value, String::new(), allow_none);
                }
                for m in models {
                    let label = if m == recommended { format!("{m}  (recommended)") } else { m.clone() };
                    ui.selectable_value(value, m.clone(), label);
                }
                if !recommended.is_empty() && !models.iter().any(|m| m == recommended) {
                    ui.selectable_value(value, recommended.to_string(), format!("{recommended}  (recommended, not downloaded)"));
                }
            });
            // Ollama: one-click download for a model that isn't there yet.
            let missing = !value.is_empty() && !models.contains(value);
            if self.s.engine == "ollama" && missing {
                let st = self.pulls.lock().unwrap().get(value.as_str()).cloned();
                match st.as_deref() {
                    Some("Downloading…") => {
                        ui.spinner();
                        ui.label(RichText::new("Downloading…").color(pal().muted));
                    }
                    Some(s) if s.starts_with("Failed") => {
                        ui.label(RichText::new(s).color(pal().red).size(12.5));
                    }
                    _ => {
                        if ui.button(format!("Download {value}")).clicked() {
                            self.pull(value, ctx);
                        }
                    }
                }
            } else if missing {
                ui.label(RichText::new("Not loaded on the server").color(pal().amber).size(12.5));
            }
        });
    }

    // ---------- steps ----------

    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::hover());
            ui.painter().image(self.avatar.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(10.0);
            ui.label(RichText::new("Hi, I'm Lizi").size(30.0).strong());
            ui.add_space(4.0);
            ui.label(RichText::new("I read your screen when you press a shortcut and do the obvious next step:\nfix a terminal error, turn a PDF table into Excel, draft a chat reply, or run a voice task.").color(pal().muted).size(15.0));
            ui.add_space(16.0);
            card(ui, |ui| {
                ui.label(RichText::new("Everything stays on this computer").strong().color(pal().green));
                ui.label(RichText::new("I use an AI engine running locally (like Ollama). Screenshots stay in memory, nothing goes to the cloud, and nothing runs until you press Tab.").color(pal().muted));
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Setup takes about a minute. You can change everything later in the Dashboard.").color(pal().muted).size(13.0));
        });
    }

    fn engine(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.heading("Which AI engine should I use?");
        ui.label(RichText::new("Pick the app that runs your local models. Not sure? Choose Ollama (free, ollama.com).").color(pal().muted));
        ui.add_space(6.0);
        let mut changed = false;
        card(ui, |ui| {
            for (key, name, default_url) in config::ENGINES {
                let sel = self.s.engine == *key;
                let sub = match *key {
                    "ollama" => "Recommended. Can download models for you.",
                    "lmstudio" => "In LM Studio: Developer > Start server.",
                    "llamacpp" => "llama-server -m model.gguf --port 8080",
                    _ => "vLLM, LocalAI, Jan… anything with /v1/chat/completions.",
                };
                ui.horizontal(|ui| {
                    if ui.radio(sel, RichText::new(*name).strong()).clicked() && !sel {
                        self.s.engine = key.to_string();
                        self.s.llm_url = default_url.to_string();
                        changed = true;
                    }
                    ui.label(RichText::new(sub).color(pal().muted).size(12.5));
                });
            }
        });
        card(ui, |ui| {
            section(ui, "Server address", "Where the engine is running (host and port).");
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.s.llm_url).desired_width(340.0).font(egui::TextStyle::Monospace));
                if r.lost_focus() {
                    changed = true;
                }
                if ui.button("Test connection").clicked() {
                    changed = true;
                }
            });
            if let Some(p) = config::url_problem(&self.s.llm_url) {
                ui.label(RichText::new(p.to_string()).color(pal().amber).size(12.5));
            }
            ui.add_space(4.0);
            match self.conn.lock().unwrap().clone() {
                Conn::Idle => {}
                Conn::Checking => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Connecting…");
                    });
                }
                Conn::Ok(m) => {
                    ui.label(RichText::new(format!("Connected · {} model{} available", m.len(), if m.len() == 1 { "" } else { "s" })).color(pal().green));
                }
                Conn::Failed(e) => {
                    ui.label(RichText::new(format!("Couldn't connect: {e}")).color(pal().red).size(12.5));
                    let hint = match self.s.engine.as_str() {
                        "ollama" => "Install Ollama from ollama.com and open it (it runs in the tray), then test again.",
                        "lmstudio" => "In LM Studio open Developer > Start server, and load a model.",
                        _ => "Start the server, check the port, then test again.",
                    };
                    ui.label(RichText::new(hint).color(pal().muted).size(12.5));
                }
            }
        });
        if changed {
            self.test_connection(ctx);
        }
    }

    fn models_step(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let models = self.models();
        let ollama = self.s.engine == "ollama";
        let (rec_text, rec_vision, why) = recommend(&self.gpu);
        let (rec_text, rec_vision) = if ollama { (rec_text, rec_vision) } else { ("", "") };
        ui.heading("Choose your models");
        ui.label(RichText::new(if ollama { why } else { format!("Pick from the models loaded in {}.", config::engine_name(&self.s.engine)) }).color(pal().muted));
        ui.add_space(6.0);
        if models.is_empty() && !matches!(*self.conn.lock().unwrap(), Conn::Checking) {
            card(ui, |ui| {
                ui.label(RichText::new("No models found on the server yet.").color(pal().amber));
                ui.label(RichText::new(if ollama { "Pick the recommended ones below and press Download." } else { "Load a model in your engine, then go Back and test the connection, or type its name below." }).color(pal().muted).size(12.5));
                if !ollama {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.custom_model).hint_text("model name").desired_width(260.0));
                        if ui.button("Use as text model").clicked() && !self.custom_model.trim().is_empty() {
                            self.s.text_model = self.custom_model.trim().to_string();
                        }
                    });
                }
            });
        }
        // Default picks: keep the current choice if it exists on the server, else recommend.
        if ollama && self.s.text_model.is_empty() {
            self.s.text_model = rec_text.into();
        }
        let mut text = self.s.text_model.clone();
        let mut vision = self.s.vision_model.clone();
        let mut embed = self.s.embed_model.clone();
        card(ui, |ui| {
            section(ui, "Main model", "Terminal fixes, chat replies, suggestions and voice tasks. Small = fast.");
            self.model_picker(ui, "text", &mut text, &models, "", rec_text, ctx);
        });
        card(ui, |ui| {
            section(ui, "Vision model (optional)", "Only used when the screen has little readable text (images, charts).");
            self.model_picker(ui, "vision", &mut vision, &models, "None", rec_vision, ctx);
        });
        card(ui, |ui| {
            section(ui, "Memory search model (optional)", "A tiny embedding model that helps me remember by meaning, not just keywords.");
            self.model_picker(ui, "embed", &mut embed, &models, "None (keyword search only)", if ollama { "nomic-embed-text" } else { "" }, ctx);
        });
        self.s.text_model = text;
        self.s.vision_model = vision;
        self.s.embed_model = embed;
        self.s.code_model = String::new(); // one model in memory = no reload delays
    }

    fn voice(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.heading("Voice");
        ui.label(RichText::new("Talk to me with a shortcut. Speech is turned into text locally by whisper.cpp; audio is never saved.").color(pal().muted));
        ui.add_space(6.0);
        card(ui, |ui| {
            switch_row(ui, &mut self.s.voice_enabled, "Use voice", "Ask or command: \"reply saying I'm late\", \"open YouTube and play lofi\"");
        });
        if self.s.voice_enabled {
            card(ui, |ui| {
                section(ui, "Speech server address", "Run setup.bat once to download whisper.cpp; I start the server myself when it's local.");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.s.whisper_url).desired_width(300.0).font(egui::TextStyle::Monospace));
                    if ui.button("Check").clicked() {
                        self.test_whisper(ctx);
                    }
                });
                if let Some(p) = config::url_problem(&self.s.whisper_url) {
                    ui.label(RichText::new(p.to_string()).color(pal().amber).size(12.5));
                }
                match *self.whisper_ok.lock().unwrap() {
                    Some(true) => {
                        ui.label(RichText::new("Speech server is running").color(pal().green));
                    }
                    Some(false) => {
                        let has_folder = config::whisper_dir().is_some();
                        ui.label(RichText::new(if has_folder {
                            "Not running right now. That's fine: I'll start it when Lizi starts."
                        } else {
                            "Not found. Run setup.bat to download whisper.cpp, or start your own server at this address."
                        }).color(if has_folder { pal().muted } else { pal().amber }).size(12.5));
                    }
                    None => {}
                }
            });
            card(ui, |ui| {
                section(ui, "Language", "Auto handles English, Hindi and Hinglish.");
                ui.horizontal(|ui| {
                    for (k, n) in [("auto", "Auto-detect"), ("en", "English"), ("hi", "Hindi")] {
                        ui.radio_value(&mut self.s.whisper_lang, k.to_string(), n);
                    }
                });
            });
        }
    }

    fn shortcut_row(&mut self, ui: &mut Ui, which: Rec, title: &str, sub: &str) {
        let rec = self.rec == Some(which);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(sub).color(pal().muted).size(12.5));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(if rec { "Cancel" } else { "Change" }).clicked() {
                    self.rec = if rec { None } else { Some(which) };
                }
                let v = match which {
                    Rec::Act => self.s.act_hotkey.clone(),
                    Rec::Voice => self.s.voice_hotkey.clone(),
                };
                let (t, fill) = if rec { ("Press the new keys…".to_string(), pal().blue.linear_multiply(0.35)) } else { (v, pal().field) };
                egui::Frame::none().fill(fill).rounding(Rounding::same(10.0)).inner_margin(vec2(14.0, 7.0)).show(ui, |ui| {
                    ui.label(RichText::new(t).monospace().strong());
                });
            });
        });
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
            self.error = Some("Use at least one of Ctrl / Alt / Shift.".into());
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

    fn shortcuts(&mut self, ui: &mut Ui) {
        ui.heading("Shortcuts");
        ui.label(RichText::new("Click Change, then press the keys you want (Esc to cancel).").color(pal().muted));
        ui.add_space(6.0);
        card(ui, |ui| {
            self.shortcut_row(ui, Rec::Act, "Read my screen", "Looks at the active window and suggests the next step");
            if self.s.voice_enabled {
                ui.separator();
                self.shortcut_row(ui, Rec::Voice, "Voice", "Start talking; I stop when you stop");
            }
        });
        card(ui, |ui| {
            section(ui, "In the card", "");
            ui.label(RichText::new("Tab = approve   ·   Esc or click outside = cancel").color(pal().muted));
        });
    }

    fn preferences(&mut self, ui: &mut Ui) {
        ui.heading("A few preferences");
        ui.add_space(6.0);
        card(ui, |ui| {
            switch_row(ui, &mut self.s.memory_enabled, "Memory", "Remember what I see and what you approve, so answers fit your context (stored only here)");
            ui.separator();
            switch_row(ui, &mut self.s.tasks_enabled, "Tasks", "Let voice commands do things: open apps, files, volume, timers (always shown first)");
            ui.separator();
            switch_row(ui, &mut self.s.explain_replies, "Explain before replying", "More accurate chat replies, about 0.2 s slower");
        });
        card(ui, |ui| {
            section(ui, "Look", "");
            ui.horizontal(|ui| {
                for (k, n) in [("dark", "Night"), ("light", "Day")] {
                    if ui.selectable_label(self.s.theme == k, n).clicked() {
                        self.s.theme = k.into();
                    }
                }
            });
        });
    }

    fn done(&mut self, ui: &mut Ui) {
        ui.heading("All set!");
        ui.label(RichText::new("Here's your setup. Press Start and I'll wait in the tray (the cat under ^).").color(pal().muted));
        ui.add_space(6.0);
        let connected = matches!(*self.conn.lock().unwrap(), Conn::Ok(_));
        card(ui, |ui| {
            egui::Grid::new("summary").num_columns(2).spacing(vec2(24.0, 8.0)).show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.label(RichText::new(k).color(pal().muted));
                    ui.label(v);
                    ui.end_row();
                };
                row("AI engine", format!("{} · {}{}", config::engine_name(&self.s.engine), self.s.llm_url, if connected { "" } else { "  (not connected yet)" }));
                row("Main model", self.s.text_model.clone());
                row("Vision model", if self.s.vision_model.is_empty() { "None".into() } else { self.s.vision_model.clone() });
                row("Memory", if self.s.memory_enabled { format!("On · {}", if self.s.embed_model.is_empty() { "keyword search" } else { &self.s.embed_model }) } else { "Off".into() });
                row("Voice", if self.s.voice_enabled { format!("On · {} · {}", self.s.voice_hotkey, self.s.whisper_url) } else { "Off".into() });
                row("Read screen", self.s.act_hotkey.clone());
                row("Tasks", if self.s.tasks_enabled { "On".into() } else { "Off".into() });
            });
        });
        ui.label(RichText::new(format!("Try it: open any app and press {}.", self.s.act_hotkey)).color(pal().green));
    }
}

impl eframe::App for Wizard {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.capture_keys(ctx);
        let busy = matches!(*self.conn.lock().unwrap(), Conn::Checking) || self.pulls.lock().unwrap().values().any(|v| v == "Downloading…");
        if busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        egui::TopBottomPanel::bottom("nav")
            .frame(egui::Frame::none().fill(pal().side).inner_margin(vec2(24.0, 12.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(e) = &self.error {
                        ui.label(RichText::new(e).color(pal().red));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let last = self.step == STEPS.len() - 1;
                        let label = match self.step {
                            0 => "Get started",
                            s if s == STEPS.len() - 1 => "Start Lizi",
                            _ => "Next",
                        };
                        let can_next = self.step != 2 || !self.s.text_model.trim().is_empty();
                        ui.add_enabled_ui(can_next, |ui| {
                            if primary(ui, label) {
                                if last {
                                    self.finish(ctx);
                                } else {
                                    self.step += 1;
                                    self.rec = None;
                                    if self.step == 3 && self.s.voice_enabled {
                                        self.test_whisper(ctx);
                                    }
                                }
                            }
                        });
                        if self.step > 0 && ui.button("Back").clicked() {
                            self.step -= 1;
                            self.rec = None;
                        }
                        if self.step == 1 || self.step == 2 {
                            ui.label(RichText::new("You can change this later in the Dashboard").color(pal().muted).size(12.0));
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal().bg).inner_margin(vec2(28.0, 20.0)))
            .show(ctx, |ui| {
                if self.step > 0 {
                    self.steps_bar(ui);
                    ui.add_space(10.0);
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.step {
                    0 => self.welcome(ui),
                    1 => self.engine(ui, ctx),
                    2 => self.models_step(ui, ctx),
                    3 => self.voice(ui, ctx),
                    4 => self.shortcuts(ui),
                    5 => self.preferences(ui),
                    _ => self.done(ui),
                });
            });
    }
}
