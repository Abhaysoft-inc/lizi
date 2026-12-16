//! Local form-filling profile, stored in %APPDATA%\Lizi\profile.json.
//! Lets Lizi pre-fill forms with your saved name, email, links, college, etc.

use crate::memory;
use crate::settings;
use crate::types::FormField;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn path() -> PathBuf {
    settings::path().with_file_name("profile.json")
}

pub fn load() -> BTreeMap<String, String> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(map: &BTreeMap<String, String>) -> Result<()> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(map)?)?;
    Ok(())
}

fn is_sensitive_field(label: &str) -> bool {
    let l = label.to_lowercase();
    ["password", "otp", "pin", "cvv", "card", "aadhaar", "pan ", "ssn", "secret", "token"]
        .iter()
        .any(|k| l.contains(k))
}

fn normalize_key(label: &str) -> String {
    label
        .trim()
        .trim_end_matches(['*', ':', '?'])
        .trim()
        .to_string()
}

/// Saves non-empty form fields to profile.json (skipping secrets/long answers).
pub fn merge_fields(fields: &[FormField]) -> Result<usize> {
    let mut map = load();
    let mut added = 0usize;
    for f in fields {
        let k = normalize_key(&f.label);
        let v = f.value.trim();
        if k.is_empty() || v.is_empty() || v.starts_with('[') || is_sensitive_field(&k) {
            continue;
        }
        if v.chars().count() <= 160 && !memory::is_sensitive(&k, v) {
            map.insert(k, v.to_string());
            added += 1;
        }
    }
    if added > 0 {
        save(&map)?;
    }
    Ok(added)
}

/// Formats saved details for the form-fill prompt.
pub fn prompt_block() -> Option<String> {
    let map = load();
    if map.is_empty() {
        return None;
    }
    let lines: Vec<String> = map
        .into_iter()
        .take(25)
        .map(|(k, v)| format!("- {k}: {v}"))
        .collect();
    Some(format!("User's saved form profile:\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_sensitive_and_placeholders() {
        assert!(is_sensitive_field("Password *"));
        assert!(is_sensitive_field("Card CVV"));
        assert!(!is_sensitive_field("Full Name *"));
        assert_eq!(normalize_key("Email Address *:"), "Email Address");
    }
}
