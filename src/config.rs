//! All tunables in one place. Models can be overridden with env vars so you can
//! benchmark without recompiling, e.g. `set LIZI_TEXT_MODEL=qwen3:1.7b`.

pub const WINDOW_TITLE: &str = "Lizi Helper";
pub const DASHBOARD_TITLE: &str = "Lizi Dashboard";
pub const SETUP_TITLE: &str = "Lizi Setup";
use crate::settings;

/// Current shortcut labels (from settings).
pub fn act_hotkey() -> String {
    settings::get().act_hotkey
}
pub fn voice_hotkey() -> String {
    settings::get().voice_hotkey
}

/// AI engines offered in setup: (id, name, usual address). Local ones first, then the
/// cloud APIs, which are only used if you pick one and add your key.
pub const ENGINES: &[(&str, &str, &str)] = &[
    ("ollama", "Ollama", "http://127.0.0.1:11434"),
    ("lmstudio", "LM Studio", "http://127.0.0.1:1234/v1"),
    ("llamacpp", "llama.cpp server", "http://127.0.0.1:8080/v1"),
    ("openai", "Other (OpenAI-compatible)", "http://127.0.0.1:8000/v1"),
    ("openai_api", "OpenAI", "https://api.openai.com/v1"),
    ("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("anthropic", "Claude", "https://api.anthropic.com"),
    ("groq", "Groq", "https://api.groq.com/openai/v1"),
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
];

pub fn engine_name(engine: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == engine).map(|e| e.1).unwrap_or("Ollama")
}

/// Short label for the engine tabs.
pub fn engine_short(engine: &str) -> &'static str {
    match engine {
        "ollama" => "Ollama",
        "lmstudio" => "LM Studio",
        "llamacpp" => "llama.cpp",
        "openai" => "Other",
        "openai_api" => "OpenAI",
        "gemini" => "Gemini",
        "anthropic" => "Claude",
        "groq" => "Groq",
        "openrouter" => "OpenRouter",
        _ => "Other",
    }
}

/// Usual address of an engine.
pub fn engine_url(engine: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == engine).map(|e| e.2).unwrap_or("http://127.0.0.1:11434")
}

/// Cloud API engines: screen text leaves this computer, so they need an explicit pick and a key.
pub fn is_cloud(engine: &str) -> bool {
    matches!(engine, "openai_api" | "gemini" | "anthropic" | "groq" | "openrouter")
}

/// Where to get an API key for a cloud engine.
pub fn api_key_help(engine: &str) -> &'static str {
    match engine {
        "openai_api" => "platform.openai.com/api-keys",
        "gemini" => "aistudio.google.com/apikey",
        "anthropic" => "platform.claude.com (or leave empty after `ant auth login`)",
        "groq" => "console.groq.com/keys",
        "openrouter" => "openrouter.ai/keys",
        _ => "",
    }
}

/// Ollama speaks its own API; everything else uses the OpenAI-compatible one (Claude its own SDK).
pub fn is_ollama() -> bool {
    settings::get().engine == "ollama"
}

/// Base address of the AI engine (no trailing slash).
pub fn llm_url() -> String {
    env_or("LIZI_LLM_URL", settings::get().llm_url).trim_end_matches('/').to_string()
}

/// API key for the current engine. `LIZI_API_KEY` wins (for scripts and benchmarks).
pub fn api_key() -> String {
    let s = settings::get();
    std::env::var("LIZI_API_KEY").unwrap_or_else(|_| s.api_keys.get(&s.engine).cloned().unwrap_or_default()).trim().to_string()
}

/// Problems with an AI engine address, if any (shown in setup and the Dashboard).
pub fn engine_url_problem(engine: &str, url: &str) -> Option<String> {
    if !is_cloud(engine) {
        return url_problem(url);
    }
    if !url.trim().starts_with("https://") {
        return Some("Cloud APIs need an https:// address, so your key and screen text are encrypted.".into());
    }
    None
}

/// True if the address points at this computer.
pub fn is_local(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', ':']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

/// Problems with a local engine / whisper address, if any (shown in setup and the Dashboard).
pub fn url_problem(url: &str) -> Option<String> {
    let u = url.trim();
    if u.starts_with("https://") {
        return Some("Use the local http:// address. To use a cloud API, pick Cloud API above.".into());
    }
    if !u.starts_with("http://") {
        return Some("Address must start with http://".into());
    }
    if !is_local(u) {
        return Some("This is not this computer: screen text would be sent to that machine on your network.".into());
    }
    None
}

/// Hard timeout for one model call (cloud calls get a bit more for the network).
pub const LLM_TIMEOUT_SECS: u64 = 20;
pub const CLOUD_TIMEOUT_SECS: u64 = 30;
/// Compact context = half the KV cache VRAM and faster prompt processing on 4-6 GB GPUs.
pub const NUM_CTX: u32 = 2048;

/// If OCR finds fewer words than this, fall back to the vision model.
pub fn min_ocr_words() -> usize {
    settings::get().min_ocr_words
}
/// Terminals: only OCR the bottom part of the window, where the error is.
pub const TERMINAL_CROP_BOTTOM: f32 = 0.45;
/// Max lines of terminal text sent to the model.
pub const TERMINAL_MAX_LINES: usize = 40;
/// Max characters of chat / generic text sent to the model (compact for <1.5s latency).
pub const TEXT_MAX_CHARS: usize = 1800;
/// Vision model input width (smaller = faster).
pub const VISION_MAX_WIDTH: u32 = 1024;

/// Env var wins (for scripts/benchmarks), otherwise the saved setting.
fn env_or(key: &str, setting: String) -> String {
    std::env::var(key).unwrap_or(setting)
}

/// Main text model: terminal fixes, replies, suggestions.
/// Measured on RTX 3050 6 GB: qwen3:1.7b ≈ 1.0 s end to end vs ≈ 1.7 s for qwen3-vl:4b.
pub fn text_model() -> String {
    env_or("LIZI_TEXT_MODEL", settings::get().text_model)
}

/// Terminal fixes. Empty setting = same as the text model (one model in VRAM).
pub fn code_model() -> String {
    let c = env_or("LIZI_CODE_MODEL", settings::get().code_model);
    if c.trim().is_empty() { text_model() } else { c }
}

/// Fallback when there is little readable text on screen.
pub fn vision_model() -> String {
    env_or("LIZI_VISION_MODEL", settings::get().vision_model)
}

// ---------- speech-to-text (whisper.cpp server, local) ----------

/// whisper.cpp server base address (no trailing slash).
pub fn whisper_url() -> String {
    env_or("LIZI_WHISPER_URL", settings::get().whisper_url).trim_end_matches('/').to_string()
}

/// Host and port of an http://host:port/... address.
pub fn host_port(url: &str, default_port: u16) -> (String, u16) {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let hp = rest.split('/').next().unwrap_or("");
    match hp.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(default_port)),
        None => (hp.to_string(), default_port),
    }
}

pub fn whisper_port() -> u16 {
    host_port(&whisper_url(), 8178).1
}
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
/// Speech is this many times louder than the room's background noise…
pub const VOICE_OVER_NOISE: f32 = 2.5;
/// …within these bounds (RMS), so a quiet laptop mic still counts as talking.
pub const VOICE_LEVEL_MIN: f32 = 0.004;
pub const VOICE_LEVEL_MAX: f32 = 0.02;

/// "auto" handles English, Hindi and Hinglish. Set "en" for a bit more speed.
pub fn whisper_language() -> String {
    env_or("LIZI_WHISPER_LANG", settings::get().whisper_lang)
}

/// Folder holding whisper-server.exe and a ggml-*.bin model. If found, Lizi
/// starts the server itself (hidden) and stops it on Quit.
pub fn whisper_dir() -> Option<std::path::PathBuf> {
    if let Ok(d) = std::env::var("LIZI_WHISPER_DIR") {
        return Some(d.into());
    }
    let mut candidates = vec![std::path::PathBuf::from("whisper")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("whisper"));
            candidates.push(dir.join("..").join("..").join("whisper")); // target/release -> project
        }
    }
    candidates.push(bundled_whisper_dir());
    candidates.into_iter().find(|p| p.is_dir())
}

/// Cache directory where a standalone Lizi.exe extracts bundled whisper files.
pub fn bundled_whisper_dir() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("APPDATA"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Lizi").join("whisper")
}
