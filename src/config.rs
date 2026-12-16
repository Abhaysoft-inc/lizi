//! All tunables in one place. Models can be overridden with env vars so you can
//! benchmark without recompiling, e.g. `set DRISHTI_TEXT_MODEL=qwen3:1.7b`.

pub const WINDOW_TITLE: &str = "Drishti Helper";
pub const DASHBOARD_TITLE: &str = "Drishti Dashboard";
use crate::settings;

/// Current shortcut labels (from settings).
pub fn act_hotkey() -> String {
    settings::get().act_hotkey
}
pub fn voice_hotkey() -> String {
    settings::get().voice_hotkey
}

/// Ollama must be bound to localhost (set OLLAMA_HOST=127.0.0.1).
pub const OLLAMA_URL: &str = "http://127.0.0.1:11434";

/// Hard timeout for one model call.
pub const LLM_TIMEOUT_SECS: u64 = 8;
/// Small context = less VRAM and faster prompt processing on a 6 GB card.
pub const NUM_CTX: u32 = 4096;

/// If OCR finds fewer words than this, fall back to the vision model.
pub fn min_ocr_words() -> usize {
    settings::get().min_ocr_words
}
/// Terminals: only OCR the bottom part of the window, where the error is.
pub const TERMINAL_CROP_BOTTOM: f32 = 0.45;
/// Max lines of terminal text sent to the model.
pub const TERMINAL_MAX_LINES: usize = 40;
/// Max characters of chat / generic text sent to the model.
pub const TEXT_MAX_CHARS: usize = 3000;
/// Vision model input width (smaller = faster).
pub const VISION_MAX_WIDTH: u32 = 1024;

/// Env var wins (for scripts/benchmarks), otherwise the saved setting.
fn env_or(key: &str, setting: String) -> String {
    std::env::var(key).unwrap_or(setting)
}

/// Main text model: terminal fixes, replies, suggestions.
/// Measured on RTX 3050 6 GB: qwen3:1.7b ≈ 1.0 s end to end vs ≈ 1.7 s for qwen3-vl:4b.
pub fn text_model() -> String {
    env_or("DRISHTI_TEXT_MODEL", settings::get().text_model)
}

/// Terminal fixes. Empty setting = same as the text model (one model in VRAM).
pub fn code_model() -> String {
    let c = env_or("DRISHTI_CODE_MODEL", settings::get().code_model);
    if c.trim().is_empty() { text_model() } else { c }
}

/// Fallback when there is little readable text on screen.
pub fn vision_model() -> String {
    env_or("DRISHTI_VISION_MODEL", settings::get().vision_model)
}

// ---------- speech-to-text (whisper.cpp server, local) ----------

/// whisper-server must listen on localhost only.
pub const WHISPER_URL: &str = "http://127.0.0.1:8178/inference";
pub const WHISPER_PORT: u16 = 8178;
/// Stop recording after this long no matter what.
pub fn voice_max_secs() -> f32 {
    settings::get().voice_max_secs
}
/// Stop after this much silence once speech has started.
pub fn voice_silence_secs() -> f32 {
    settings::get().voice_silence_secs
}
/// Give up if nobody speaks within this time.
pub const VOICE_NO_SPEECH_SECS: f32 = 5.0;
/// RMS level that counts as speech.
pub const VOICE_LEVEL_THRESHOLD: f32 = 0.02;

/// "auto" handles English, Hindi and Hinglish. Set "en" for a bit more speed.
pub fn whisper_language() -> String {
    env_or("DRISHTI_WHISPER_LANG", settings::get().whisper_lang)
}

/// Folder holding whisper-server.exe and a ggml-*.bin model. If found, Drishti
/// starts the server itself (hidden) and stops it on Quit.
pub fn whisper_dir() -> Option<std::path::PathBuf> {
    if let Ok(d) = std::env::var("DRISHTI_WHISPER_DIR") {
        return Some(d.into());
    }
    let mut candidates = vec![std::path::PathBuf::from("whisper")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("whisper"));
            candidates.push(dir.join("..").join("..").join("whisper")); // target/release -> project
        }
    }
    candidates.into_iter().find(|p| p.is_dir())
}
