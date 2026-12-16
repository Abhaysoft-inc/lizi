use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// One captured window.
pub struct Captured {
    pub hwnd: isize,
    pub title: String,
    /// Lower-case exe name, e.g. "windowsterminal.exe".
    pub process: String,
    pub width: u32,
    pub height: u32,
    /// Top-down BGRA pixels, alpha forced to 255.
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct OcrWord {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct OcrLine {
    pub text: String,
    pub words: Vec<OcrWord>,
}

#[derive(Clone, Debug, Default)]
pub struct OcrOutput {
    pub lines: Vec<OcrLine>,
}

impl OcrOutput {
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
    pub fn word_count(&self) -> usize {
        self.lines.iter().map(|l| l.words.len()).sum()
    }
    pub fn all_words(&self) -> Vec<OcrWord> {
        self.lines.iter().flat_map(|l| l.words.iter().cloned()).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    TerminalFix,
    Table,
    PdfSummary,
    Spreadsheet,
    FormFill,
    Extract,
    Reply,
    Generic,
    Vision,
    /// A spoken request turned into a plan of tool steps.
    Agent,
}

impl Task {
    pub fn label(&self) -> &'static str {
        match self {
            Task::TerminalFix => "Terminal fix",
            Task::Table => "Table to Excel",
            Task::PdfSummary => "PDF summary",
            Task::Spreadsheet => "Spreadsheet help",
            Task::FormFill => "Form fill",
            Task::Extract => "Extracted items",
            Task::Reply => "Reply draft",
            Task::Generic => "Suggestion",
            Task::Vision => "Suggestion (vision)",
            Task::Agent => "Task",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormField {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub enum Action {
    /// Shell command; shell is "powershell", "cmd" or "bash".
    Command { cmd: String, shell: String },
    Table { rows: Vec<Vec<String>> },
    Form { fields: Vec<FormField> },
    Reply { text: String },
    Copy { text: String },
    /// "Summarize this page?": asks first; Tab runs the summary on this text.
    AskSummary { text: String },
    /// Summary bullets, shown in the tall panel on the right edge.
    Summary { text: String },
    /// Steps for the task agent; one Approve runs them all.
    Plan { steps: Vec<crate::agent::Step> },
}

#[derive(Clone, Debug, Default)]
pub struct Timings {
    /// Speech-to-text (voice mode only).
    pub stt_ms: f64,
    /// Memory recall.
    pub memory_ms: f64,
    pub capture_ms: f64,
    pub ocr_ms: f64,
    pub route_ms: f64,
    pub model_ms: f64,
    pub total_ms: f64,
    pub model: String,
}

impl Timings {
    pub fn line(&self) -> String {
        let stt = if self.stt_ms > 0.0 { format!("stt {:.0} ms · ", self.stt_ms) } else { String::new() };
        format!(
            "{stt}capture {:.0} ms · ocr {:.0} ms · memory {:.0} ms · model {:.0} ms · total {:.2} s",
            self.capture_ms,
            self.ocr_ms,
            self.memory_ms,
            self.model_ms,
            self.total_ms / 1000.0
        )
    }
}

#[derive(Clone, Debug)]
pub struct Proposal {
    pub task: Task,
    pub summary: String,
    pub action: Action,
    pub timings: Timings,
    pub target_hwnd: isize,
    pub process: String,
    /// Set when the safety check rejects the command.
    pub blocked: Option<String>,
    /// What the user said, in voice mode.
    pub heard: Option<String>,
    /// How many memories were used for this answer.
    pub memories_used: usize,
    /// Window title (memory key).
    pub title: String,
    /// What the action responds to (latest chat message / error), saved on Approve.
    pub context: String,
}

#[derive(Clone, Debug)]
pub enum Phase {
    /// Hidden.
    Idle,
    /// Small "ready" pill shown at launch or from the tray, until this time.
    Banner(Instant),
    /// Recording the user's voice.
    Listening(Instant),
    Working { since: Instant, label: &'static str },
    Ready(Box<Proposal>),
    Error(String),
    /// Short message (task done, timer) that hides itself.
    Notice(String, Instant),
}

/// State shared between the hotkey/worker thread and the UI thread.
pub struct Shared {
    phase: Mutex<Phase>,
    generation: AtomicU64,
    /// Live microphone level (f32 bits) for the listening animation.
    level: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self { phase: Mutex::new(Phase::Idle), generation: AtomicU64::new(0), level: AtomicU32::new(0) }
    }
}

impl Shared {
    pub fn set(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
    pub fn get(&self) -> (Phase, u64) {
        let p = self.phase.lock().unwrap().clone();
        (p, self.generation.load(Ordering::SeqCst))
    }
    pub fn is_working(&self) -> bool {
        matches!(*self.phase.lock().unwrap(), Phase::Working { .. })
    }
    pub fn set_level(&self, v: f32) {
        self.level.store(v.to_bits(), Ordering::Relaxed);
    }
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

/// Global hotkey events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    /// Ctrl+Shift+Space: read the screen and act.
    Act,
    /// Ctrl+Alt+Space: start / stop voice.
    Voice,
    /// Posted by the silence detector to end recording.
    VoiceStop,
}
