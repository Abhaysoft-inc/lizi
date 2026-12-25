//! User settings, saved as JSON in %APPDATA%\Lizi\settings.json.
//! The Dashboard writes the file; the running app watches it and applies changes live.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Set when the first-run setup wizard has been completed.
    pub onboarded: bool,
    /// AI engine. On this computer: "ollama", "lmstudio", "llamacpp" or "openai" (any
    /// OpenAI-compatible server). Cloud (opt-in): "openai_api", "gemini", "anthropic", "groq", "openrouter".
    pub engine: String,
    /// Base address of the AI engine, e.g. http://127.0.0.1:11434 (Ollama) or
    /// https://api.openai.com/v1. Local engines must be on this computer; cloud ones use https.
    pub llm_url: String,
    /// API keys for cloud engines, by engine id. Stored in this file on your PC only.
    pub api_keys: BTreeMap<String, String>,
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
    /// Set once the old, too-short voice defaults have been raised (see load_from_disk).
    pub voice_tuned: bool,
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
            api_keys: BTreeMap::new(),
            whisper_url: "http://127.0.0.1:8178".into(),
            act_hotkey: "Ctrl+Shift+Space".into(),
            voice_hotkey: "Ctrl+Alt+Space".into(),
            text_model: "qwen3:1.7b".into(),
            code_model: String::new(),
            vision_model: "qwen3-vl:4b-instruct".into(),
            whisper_lang: "auto".into(),
            voice_silence_secs: 1.8,
            voice_max_secs: 30.0,
            voice_tuned: false, // old settings files lack it, so the raise below runs once
            glass_alpha: 200,
            chat_sidebar: 0.22,
            min_ocr_words: 20,
            memory_enabled: true,
            embed_model: "nomic-embed-text".into(),
            voice_enabled: true,
            tasks_enabled: true,
            explain_replies: false,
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
    for f in ["settings.json", "core_memory.yaml", "memory.db", "memory.db-wal", "memory.db-shm"] {
        let from = old_dir.join(f);
        if from.exists() {
            let _ = std::fs::copy(&from, new_dir.join(f));
        }
    }
}

fn load_from_disk() -> Settings {
    let mut s: Settings = std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    // One time: the old defaults (stop after 1.0 s of quiet, 12 s max) cut people off
    // between sentences. Raise them unless they were already set longer.
    if raise_old_voice_defaults(&mut s) && path().exists() {
        let _ = write_disk(&s);
    }
    s
}

fn write_disk(s: &Settings) -> Result<()> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(s)?)?;
    Ok(())
}

/// Returns true if it changed anything (then the file is saved once).
fn raise_old_voice_defaults(s: &mut Settings) -> bool {
    if s.voice_tuned {
        return false;
    }
    s.voice_silence_secs = s.voice_silence_secs.max(1.8);
    s.voice_max_secs = s.voice_max_secs.max(30.0);
    s.voice_tuned = true;
    true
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
    write_disk(s)?;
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

#[cfg(test)]
mod voice_defaults {
    use super::*;

    #[test]
    fn old_voice_defaults_are_raised_once() {
        // An old settings file: 1.0 s silence, 12 s max, no voice_tuned field.
        let mut s: Settings = serde_json::from_str(r#"{"voice_silence_secs":1.0,"voice_max_secs":12.0}"#).unwrap();
        assert!(raise_old_voice_defaults(&mut s));
        assert_eq!((s.voice_silence_secs, s.voice_max_secs), (1.8, 30.0));
        // After that, whatever the user picks is kept.
        s.voice_silence_secs = 1.2;
        let mut again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(!raise_old_voice_defaults(&mut again));
        assert_eq!(again.voice_silence_secs, 1.2);
        // Longer values someone already chose are never shortened.
        let mut long: Settings = serde_json::from_str(r#"{"voice_silence_secs":2.5,"voice_max_secs":45.0}"#).unwrap();
        raise_old_voice_defaults(&mut long);
        assert_eq!((long.voice_silence_secs, long.voice_max_secs), (2.5, 45.0));
    }
}
