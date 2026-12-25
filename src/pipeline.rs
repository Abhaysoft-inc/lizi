//! Hotkey → capture → (voice → STT) → OCR → route → model → island, with timings.

use crate::audio::{self, Recorder};
use crate::config;
use crate::chat;
use crate::llm::Llm;
use crate::memory;
use crate::metrics;
use crate::platform;
use crate::router::{self, AppHint};
use crate::safety;
use crate::stt;
use crate::tasks;
use crate::types::{Action, Captured, HotkeyEvent, Phase, Proposal, Shared, Task, Timings};
use anyhow::Result;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

struct Recording {
    rec: Recorder,
    cap: Captured,
    capture_ms: f64,
    active: Arc<AtomicBool>,
}

/// Lives on the hotkey thread (the mic stream must stay on the thread that made it).
pub struct Controller {
    shared: Arc<Shared>,
    llm: Arc<Llm>,
    ctx: egui::Context,
    recording: Option<Recording>,
}

impl Controller {
    pub fn new(shared: Arc<Shared>, llm: Arc<Llm>, ctx: egui::Context) -> Self {
        Self { shared, llm, ctx, recording: None }
    }

    fn show(&self, p: Phase) {
        self.shared.set(p);
        platform::show_popup();
        self.ctx.request_repaint();
    }

    pub fn on_event(&mut self, ev: HotkeyEvent) {
        match ev {
            HotkeyEvent::Act if self.recording.is_none() => self.act(),
            HotkeyEvent::Voice if self.recording.is_none() => self.voice_start(),
            HotkeyEvent::Voice | HotkeyEvent::VoiceStop if self.recording.is_some() => self.voice_stop(),
            _ => {}
        }
    }

    fn capture(&self) -> Option<(Captured, f64)> {
        // A card still on screen would be captured over the window (it can cover the
        // address bar or the newest messages), so hide it first.
        if platform::popup_visible() {
            platform::hide_popup();
            std::thread::sleep(Duration::from_millis(60));
        }
        let t = Instant::now();
        match platform::capture_foreground() {
            // Hotkey pressed while our own island is focused: ignore.
            Ok(c) if Some(c.hwnd) == platform::own_hwnd() => None,
            Ok(c) => Some((c, ms(t))),
            Err(e) => {
                self.show(Phase::Error(format!("Capture failed: {e}")));
                None
            }
        }
    }

    /// Ctrl+Shift+Space: read the screen and act.
    fn act(&mut self) {
        if self.shared.is_working() {
            return;
        }
        let t0 = Instant::now();
        let Some((cap, capture_ms)) = self.capture() else { return };
        self.show(Phase::Working { since: t0, label: "Reading your screen…" });
        let res = analyze(&cap, &self.llm, t0, capture_ms, None, 0.0);
        self.finish(res);
    }

    /// Ctrl+Alt+Space (1st press): snapshot the window, then listen.
    fn voice_start(&mut self) {
        if self.shared.is_working() {
            return;
        }
        let Some((cap, capture_ms)) = self.capture() else { return };
        let rec = match Recorder::start(self.shared.clone()) {
            Ok(r) => r,
            Err(e) => {
                self.show(Phase::Error(format!("Microphone: {e:#}")));
                return;
            }
        };
        let active = Arc::new(AtomicBool::new(true));
        self.recording = Some(Recording { rec, cap, capture_ms, active: active.clone() });
        self.show(Phase::Listening(Instant::now()));

        // Silence detector: ends recording automatically.
        let (shared, ctx) = (self.shared.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let (silence, max) = (config::voice_silence_secs(), config::voice_max_secs());
            let mut spoke = false;
            let mut last_loud = Instant::now();
            // Background noise estimate: follows quiet moments quickly, loud ones slowly,
            // so the "speech" bar adapts to the mic and the room instead of a fixed level.
            let mut noise: Option<f32> = None;
            while active.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(40));
                ctx.request_repaint();
                let level = shared.level();
                let n = noise.get_or_insert(level);
                *n = if level < *n { *n * 0.7 + level * 0.3 } else { *n * 0.995 + level * 0.005 };
                let threshold = (*n * config::VOICE_OVER_NOISE).clamp(config::VOICE_LEVEL_MIN, config::VOICE_LEVEL_MAX);
                if level > threshold {
                    spoke = true;
                    last_loud = Instant::now();
                }
                let el = start.elapsed().as_secs_f32();
                let quiet = last_loud.elapsed().as_secs_f32();
                if (spoke && quiet > silence)
                    || (!spoke && el > config::VOICE_NO_SPEECH_SECS)
                    || el > max
                {
                    platform::post_voice_stop();
                    break;
                }
            }
        });
    }

    /// 2nd press or silence: transcribe, then run the normal flow with the request.
    fn voice_stop(&mut self) {
        let Some(r) = self.recording.take() else { return };
        r.active.store(false, Ordering::SeqCst);
        let samples = r.rec.stop();
        self.shared.set_level(0.0);

        // The timer starts when you stop speaking.
        let t0 = Instant::now();
        if samples.len() < (audio::TARGET_SR as usize) / 3 {
            self.show(Phase::Error("Didn't hear anything. Try again.".into()));
            return;
        }
        self.show(Phase::Working { since: t0, label: "Transcribing…" });
        let heard = match stt::transcribe(audio::wav_bytes(&samples)) {
            Ok(t) if !t.is_empty() => t,
            Ok(_) => {
                self.show(Phase::Error("Didn't catch that. Try again.".into()));
                return;
            }
            Err(e) => {
                self.show(Phase::Error(crate::llm::friendly(&e)));
                return;
            }
        };
        let stt_ms = ms(t0);
        self.show(Phase::Working { since: t0, label: "Thinking…" });
        let res = analyze(&r.cap, &self.llm, t0, r.capture_ms, Some(&heard), stt_ms).map(|mut p| {
            p.heard = Some(heard);
            p
        });
        self.finish(res);
    }

    fn finish(&self, res: Result<Proposal>) {
        let phase = match res {
            Ok(p) => {
                metrics::append(&p);
                Phase::Ready(Box::new(p))
            }
            Err(e) => Phase::Error(crate::llm::friendly(&e)),
        };
        self.shared.set(phase);
        self.ctx.request_repaint();
    }
}

fn analyze(
    cap: &Captured,
    llm: &Llm,
    t0: Instant,
    capture_ms: f64,
    request: Option<&str>,
    stt_ms: f64,
) -> Result<Proposal> {
    let hint = router::app_hint(&cap.process, &cap.title);
    // Password managers, banking and sign-in windows never go to a cloud API.
    let engine = crate::settings::get().engine;
    if config::is_cloud(&engine) && memory::is_sensitive(&cap.process, &cap.title) {
        anyhow::bail!("This looks like a password, banking or sign-in window, so Lizi won't send it to {}.", config::engine_name(&engine));
    }

    // OCR. Terminals: only the bottom rows (a zero-copy slice of the buffer).
    let t = Instant::now();
    let (pixels, h) = if hint == AppHint::Terminal && request.is_none() {
        let keep = ((cap.height as f32) * config::TERMINAL_CROP_BOTTOM).max(1.0) as u32;
        let start = ((cap.height - keep) * cap.width * 4) as usize;
        (&cap.bgra[start..], keep)
    } else {
        (&cap.bgra[..], cap.height)
    };
    let ocr = platform::ocr(pixels, cap.width, h)?;
    let ocr_ms = ms(t);
    // PDFs in a browser are only recognisable from the address bar.
    let hint = router::refine_hint(hint, &cap.process, &ocr, h as f32);

    let t = Instant::now();
    let text = ocr.text();
    let mut task = router::route(hint, &text, ocr.word_count(), config::min_ocr_words(), request);
    if task == Task::Agent && !crate::settings::get().tasks_enabled {
        task = Task::Generic; // tasks switched off in the Dashboard
    }
    let route_ms = ms(t);

    // Memory: recall what's relevant to this moment.
    let latest = if task == Task::Reply {
        chat::latest_incoming_run(&chat::parse_with_image(&ocr, &cap.bgra, cap.width, cap.height))
    } else {
        None
    };
    let query = match (task, request, &latest) {
        (_, Some(r), _) => format!("{r} {}", cap.title),
        (Task::Reply, _, Some(l)) => l.clone(), // relevance to the new message, not the chat name
        (Task::TerminalFix, _, _) => last_lines(&text, 6),
        (Task::FormFill, _, _) => format!("form profile {}", cap.title),
        (Task::Table | Task::Extract, _, _) => String::new(), // no memory needed
        _ => text.chars().take(400).collect(),
    };
    let kinds = match task {
        Task::Reply => memory::kind::FOR_REPLY,
        Task::TerminalFix => memory::kind::FOR_TERMINAL,
        _ => memory::kind::FOR_OTHER,
    };
    let rec = memory::recall(&query, &cap.title, 4, kinds);
    let mem_block = rec.prompt_block();
    let ctx = tasks::Ctx { request, memory: mem_block.as_deref() };

    let t = Instant::now();
    let (summary, action, model) = match task {
        Task::TerminalFix => tasks::terminal(llm, &text, &ctx)?,
        Task::Reply => tasks::reply_with_mode(llm, &ocr, Some(&cap.bgra), cap.width, cap.height, &text, &ctx, hint == AppHint::Email)?,
        Task::PdfSummary => tasks::pdf_summary(llm, &text, &ctx)?,
        Task::Spreadsheet => tasks::spreadsheet(llm, &text, &ctx)?,
        Task::FormFill => tasks::form_fill(llm, &text, &ctx)?,
        Task::Extract => match tasks::extract_items(&text, request) {
            Some(o) => o,
            None => {
                task = Task::Generic;
                tasks::generic(llm, &text, &ctx)?
            }
        },
        Task::Vision => tasks::vision(llm, cap, &ctx)?,
        Task::Generic => tasks::generic(llm, &text, &ctx)?,
        Task::Agent => tasks::agent(llm, &text, &cap.process, &cap.title, &ocr, &ctx)?,
        Task::Table => match tasks::table(&ocr) {
            Some(o) => o,
            None if hint == AppHint::Pdf => {
                task = Task::PdfSummary; // PDF without a table → offer a summary
                match request {
                    None => tasks::ask_summary(&text), // ask first; Tab summarizes
                    Some(_) => tasks::pdf_summary(llm, &text, &ctx)?,
                }
            }
            None => {
                task = Task::Generic; // no table visible: fall back to a suggestion
                tasks::generic(llm, &text, &ctx)?
            }
        },
    };
    let model_ms = ms(t);

    // Memory: log raw turn for background Tokio idle consolidation (zero LLM calls, <1 ms).
    let assistant_output = match &action {
        Action::Command { cmd, .. } => format!("{summary} | command: {cmd}"),
        Action::Reply { text } | Action::Copy { text } | Action::Summary { text } => {
            format!("{summary} | {text}")
        }
        Action::Plan { steps } => {
            let s = steps.iter().map(|st| st.label()).collect::<Vec<_>>().join("; ");
            format!("{summary} | steps: {s}")
        }
        _ => summary.clone(),
    };
    let user_turn = if query.trim().is_empty() {
        text.chars().take(500).collect::<String>()
    } else {
        query.clone()
    };
    memory::log_turn(&cap.process, &cap.title, &user_turn, &assistant_output);
    let context = match (&latest, task) {
        (Some(l), _) => l.clone(),
        (None, Task::TerminalFix) => last_lines(&text, 4),
        _ => summary.clone(),
    };

    let blocked = match &action {
        Action::Command { cmd, .. } => safety::check(cmd),
        _ => None,
    };

    Ok(Proposal {
        task,
        summary,
        action,
        target_hwnd: cap.hwnd,
        process: cap.process.clone(),
        blocked,
        heard: None,
        memories_used: rec.items.len(),
        title: cap.title.clone(),
        context,
        timings: Timings {
            stt_ms,
            memory_ms: rec.ms,
            capture_ms,
            ocr_ms,
            route_ms,
            model_ms,
            total_ms: ms(t0),
            model,
        },
    })
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}
