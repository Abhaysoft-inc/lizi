//! User settings, saved as JSON in %APPDATA%\Drishti\settings.json.
//! The Dashboard writes the file; the running app watches it and applies changes live.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            act_hotkey: "Ctrl+Shift+Space".into(),
            voice_hotkey: "Ctrl+Alt+Space".into(),
            text_model: "qwen3:1.7b".into(),
            code_model: String::new(),
            vision_model: "qwen3-vl:4b-instruct".into(),
            whisper_lang: "auto".into(),
            voice_silence_secs: 1.0,
            voice_max_secs: 12.0,
            glass_alpha: 200,
            chat_sidebar: 0.28,
            min_ocr_words: 20,
        }
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Drishti").join("settings.json")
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
