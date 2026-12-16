//! User settings, saved as JSON in %APPDATA%\Lizi\settings.json.
//! The Dashboard writes the file; the running app watches it and applies changes live.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Set when the first-run setup wizard has been completed.
    pub onboarded: bool,
    /// AI engine: "ollama", "lmstudio", "llamacpp" or "openai" (any OpenAI-compatible server).
    pub engine: String,
    /// Base address of the AI engine, e.g. http://127.0.0.1:11434 (Ollama) or
    /// http://127.0.0.1:1234/v1 (LM Studio). Plain http only: Lizi has no TLS, so no cloud.
    pub llm_url: String,
    /// whisper.cpp server for voice, e.g. http://127.0.0.1:8178
    pub whisper_url: String,
    /// Read the screen and act.
    pub act_hotkey: String,
    /// Start / stop voice.
    pub voice_hotkey: String,
    pub text_model: String,
    /// Empty = same as text model.
    pub code_model: String,
    pub vision_model: String,
    /// "auto", "en", "hi", …
    pub whisper_lang: String,
    pub voice_silence_secs: f32,
    pub voice_max_secs: f32,
    /// 0–255 opacity of the island glass.
    pub glass_alpha: u8,
    /// Share of the window taken by a chat app's chat list (ignored when replying).
    pub chat_sidebar: f32,
    /// Below this many OCR words, use the vision model.
    pub min_ocr_words: usize,
    /// Local memory of what Lizi saw and what you approved.
    pub memory_enabled: bool,
    /// Ollama embedding model for memory search (empty = keyword search only).
    pub embed_model: String,
    /// Voice shortcut + local speech-to-text.
    pub voice_enabled: bool,
    /// Voice commands that perform tasks (open, files, volume, timers…).
    pub tasks_enabled: bool,
    /// Replies first explain what the other person said ("They: …"). More accurate, ~0.2 s slower.
    pub explain_replies: bool,
    /// Hide a reply / result card after this many idle seconds (0 = never).
    pub auto_hide_secs: u32,
    /// "dark" (Night, the website look) or "light" (Day).
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            onboarded: false,
            engine: "ollama".into(),
            llm_url: "http://127.0.0.1:11434".into(),
            whisper_url: "http://127.0.0.1:8178".into(),
            act_hotkey: "Ctrl+Shift+Space".into(),
            voice_hotkey: "Ctrl+Alt+Space".into(),
            text_model: "qwen3:1.7b".into(),
            code_model: String::new(),
            vision_model: "qwen3-vl:4b-instruct".into(),
            whisper_lang: "auto".into(),
            voice_silence_secs: 1.0,
            voice_max_secs: 12.0,
            glass_alpha: 200,
            chat_sidebar: 0.22,
            min_ocr_words: 20,
            memory_enabled: true,
            embed_model: "nomic-embed-text".into(),
            voice_enabled: true,
            tasks_enabled: true,
            explain_replies: true,
            auto_hide_secs: 10,
            theme: "dark".into(),
        }
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Lizi").join("settings.json")
}

/// One-time move from the old app name: copies %APPDATA%\Drishti (settings + memory)
/// to %APPDATA%\Lizi if Lizi has no data yet. The old folder is left untouched.
pub fn migrate_old_data() {
    let new_dir = match path().parent() {
        Some(d) => d.to_path_buf(),
        None => return,
    };
    let old_dir = new_dir.with_file_name("Drishti");
    if new_dir.exists() || !old_dir.is_dir() {
        return;
    }
    if std::fs::create_dir_all(&new_dir).is_err() {
        return;
    }
    for f in ["settings.json", "memory.db", "memory.db-wal", "memory.db-shm"] {
        let from = old_dir.join(f);
        if from.exists() {
            let _ = std::fs::copy(&from, new_dir.join(f));
        }
    }
}

fn load_from_disk() -> Settings {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn cell() -> &'static RwLock<Settings> {
    static S: OnceLock<RwLock<Settings>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(load_from_disk()))
}

/// Current settings (cheap clone).
pub fn get() -> Settings {
    cell().read().unwrap().clone()
}

/// Re-reads the file (called when the Dashboard saves).
pub fn reload() {
    *cell().write().unwrap() = load_from_disk();
}

pub fn save(s: &Settings) -> Result<()> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(s)?)?;
    *cell().write().unwrap() = s.clone();
    Ok(())
}

pub fn modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn missing_fields_use_defaults() {
        let s: Settings = serde_json::from_str(r#"{"text_model":"x"}"#).unwrap();
        assert_eq!(s.text_model, "x");
        assert_eq!(s.act_hotkey, "Ctrl+Shift+Space");
    }
}
