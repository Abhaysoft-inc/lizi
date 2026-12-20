//! One function per task. Each returns (summary, action, model used).

use crate::chat;
use crate::config;
use crate::llm::{field, Llm};
use crate::prompts;
use crate::table;
use crate::types::{Action, Captured, FormField, OcrOutput};
use anyhow::{anyhow, Result};
use base64::Engine;
use regex::Regex;
use std::collections::BTreeSet;

pub type Outcome = (String, Action, String);

/// Extra context for a model call.
#[derive(Default)]
pub struct Ctx<'a> {
    /// What the user said (voice mode).
    pub request: Option<&'a str>,
    /// Recalled memories, already formatted.
    pub memory: Option<&'a str>,
}

/// Memory block, then the spoken request, then the screen text.
fn with_request(ctx: &Ctx, body: &str) -> String {
    let mut u = String::new();
    if let Some(m) = ctx.memory {
        u.push_str(m);
        u.push_str("\n\n");
    }
    match (ctx.request, ctx.memory.is_some()) {
        (Some(r), _) => u.push_str(&format!("User asked: {r}\n\nCurrent screen text (answer about this):\n{body}")),
        (None, true) => u.push_str(&format!("Current screen text (answer about this):\n{body}")),
        (None, false) => u.push_str(body),
    }
    u
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn tail_chars(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(n)..].iter().collect()
}

fn detect_language_hint(text: &str) -> &'static str {
    if text.chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) {
        return "Language: Hindi (Devanagari script). Reply naturally in Hindi.";
    }
    const STRONG: &[&str] = &[
        "kya", "kaise", "kaisa", "kaisi", "hai", "hain", "nhi", "nahi", "haan",
        "bhai", "yaar", "krdo", "karaye", "karo", "kro", "pata", "kuch", "bata",
        "abhi", "mein", "rha", "rhi", "rhe", "raha", "rahi", "rahe", "krna",
        "karna", "padega", "kyu", "kyun", "kahan", "kitna", "theek", "accha",
    ];
    const WEAK: &[&str] = &[
        "h", "kr", "pe", "ko", "ka", "ki", "ke", "se", "ho", "kal", "aaj",
        "bhi", "hum", "tum", "aap", "woh", "yeh", "thik", "sahi", "acha",
        "chalo", "dekh", "dekho", "bol", "bhej", "bhejo", "log", "hoga", "hogi",
    ];
    let mut score = 0usize;
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        let w = raw.to_lowercase();
        if w.is_empty() {
            continue;
        }
        if STRONG.contains(&w.as_str()) {
            score += 2;
        } else if WEAK.contains(&w.as_str()) {
            score += 1;
        }
        if score >= 2 {
            return "Language: casual Hinglish (Hindi written in English letters). Reply in casual Hinglish matching their vibe.";
        }
    }
    "Language: English. Reply ONLY in natural English."
}

pub fn terminal(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::code_model();
    let sys = crate::memory::system_prompt(prompts::TERMINAL);
    let user = with_request(ctx, &last_lines(text, config::TERMINAL_MAX_LINES));
    let v = llm.chat_json(&model, &sys, &user, None, 120)?;
    let cmd = field(&v, "command");
    if cmd.is_empty() {
        return Err(anyhow!("model gave no command"));
    }
    let shell = match field(&v, "shell").as_str() {
        "cmd" => "cmd",
        "bash" => "bash",
        _ => "powershell",
    }
    .to_string();
    let cmd = if shell == "bash" { cmd } else { windowsify(&cmd) };
    Ok((field(&v, "summary"), Action::Command { cmd, shell }, model))
}

/// Safety net for small models that slip into Linux/macOS habits on Windows:
/// `xdg-open X` / `open X` become PowerShell's `Start-Process X`.
pub fn windowsify(cmd: &str) -> String {
    let t = cmd.trim();
    for p in ["xdg-open ", "open "] {
        if let Some(rest) = t.strip_prefix(p) {
            return format!("Start-Process {}", rest.trim());
        }
    }
    t.to_string()
}

/// No model call: geometry-based table extraction from OCR word boxes.
pub fn table(ocr: &OcrOutput) -> Option<Outcome> {
    let rows = table::extract(&ocr.all_words())?;
    let cols = rows.first().map(|r| r.len()).unwrap_or(0);
    let summary = format!("Found a table: {} rows × {} columns", rows.len(), cols);
    Some((summary, Action::Table { rows }, "none (OCR geometry)".into()))
}

pub fn reply(
    llm: &Llm,
    ocr: &OcrOutput,
    bgra: Option<&[u8]>,
    width: u32,
    height: u32,
    text: &str,
    ctx: &Ctx,
) -> Result<Outcome> {
    reply_with_mode(llm, ocr, bgra, width, height, text, ctx, false)
}

fn reply_length_hint(incoming: &str) -> &'static str {
    let words = incoming.split_whitespace().count();
    if words <= 8 {
        "Reply length: very short (1 brief line, ~3-12 words) matching their quick message."
    } else if words <= 25 {
        "Reply length: concise (1-2 short sentences, ~8-25 words)."
    } else {
        "Reply length: clear and concise (1-3 short sentences, max 40 words) addressing their points."
    }
}

/// Reply to the LATEST incoming chat messages or an open email thread.
pub fn reply_with_mode(
    llm: &Llm,
    ocr: &OcrOutput,
    bgra: Option<&[u8]>,
    width: u32,
    height: u32,
    text: &str,
    ctx: &Ctx,
    is_email: bool,
) -> Result<Outcome> {
    let model = config::text_model();
    if is_email {
        let body = tail_chars(text, config::TEXT_MAX_CHARS);
        let lang_hint = detect_language_hint(&body);
        let sys = crate::memory::system_prompt(prompts::EMAIL);
        let user = format!("{}\n\n{}", with_request(ctx, &body), lang_hint);
        let v = llm.chat_json(&model, &sys, &user, None, 200)?;
        let reply = field(&v, "reply");
        if reply.is_empty() {
            return Err(anyhow!("model gave no email reply"));
        }
        let summary = field(&v, "summary");
        let summary = if summary.is_empty() { "Email reply draft".into() } else { summary };
        return Ok((summary, Action::Reply { text: reply }, model));
    }
    let bubbles = match bgra {
        Some(px) => chat::parse_with_image(ocr, px, width, height),
        None => chat::parse(ocr, width as f32, height as f32),
    };
    let latest_run = chat::latest_incoming_run(&bubbles);
    let my_turn_last = !bubbles.is_empty() && chat::last_message_is_mine(&bubbles);
    let user = match &latest_run {
        Some(latest) => {
            let transcript = chat::transcript(&bubbles, 12);
            let lang_hint = detect_language_hint(latest);
            let len_hint = reply_length_hint(latest);
            let mut u = ctx.memory.map(|m| format!("{m}\n\n")).unwrap_or_default();
            u += &format!(
                "Conversation, oldest first (THEM = other people, ME = the user):\n{}\n\nLATEST unanswered message(s) from THEM to reply to:\nTHEM: {}\n\n{}\n{}\nWrite ME's natural reply ONLY to the latest message(s) above.",
                transcript,
                latest,
                lang_hint,
                len_hint
            );
            if let Some(r) = ctx.request {
                u.push_str(&format!("\n\nUser asked: {r}"));
            }
            u
        }
        None if my_turn_last => {
            let transcript = chat::transcript(&bubbles, 10);
            let lang_hint = detect_language_hint(&transcript);
            let mut u = ctx.memory.map(|m| format!("{m}\n\n")).unwrap_or_default();
            u += &format!(
                "Conversation, oldest first (THEM = other people, ME = the user):\n{}\n\nNote: ME already sent the newest message(s) at the bottom. Write a brief natural follow-up from ME (1 short line, do NOT re-answer older THEM messages).\n{}",
                transcript,
                lang_hint
            );
            if let Some(r) = ctx.request {
                u.push_str(&format!("\n\nUser asked: {r}"));
            }
            u
        }
        // Layout not recognised: fall back to the raw screen text.
        None => {
            let body = tail_chars(text, config::TEXT_MAX_CHARS);
            let lang_hint = detect_language_hint(&body);
            format!("{}\n\n{}", with_request(ctx, &body), lang_hint)
        }
    };
    let (prompt, max) = if crate::settings::get().explain_replies {
        (prompts::REPLY, 160)
    } else {
        (prompts::REPLY_FAST, 100)
    };
    let sys = crate::memory::system_prompt(prompt);
    let v = llm.chat_json(&model, &sys, &user, None, max)?;
    let mut reply = field(&v, "reply");
    for prefix in ["ME:", "Me:", "me:"] {
        if let Some(rest) = reply.strip_prefix(prefix) {
            reply = rest.trim().to_string();
        }
    }
    if reply.is_empty() {
        return Err(anyhow!("model gave no reply"));
    }
    // Show what the model understood, so a wrong reading is obvious before Approve.
    let meaning = field(&v, "meaning");
    let summary = match (&latest_run, meaning.is_empty(), my_turn_last) {
        (Some(_), false, _) => format!("They: {}", truncate(&meaning, 80)),
        (Some(l), true, _) => format!("Replying to: {}", truncate(l, 70)),
        (None, _, true) => "Follow-up after your last message".into(),
        (None, _, false) => field(&v, "summary"),
    };
    Ok((summary, Action::Reply { text: reply }, model))
}

fn truncate(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.to_string() } else { format!("{}…", c[..n].iter().collect::<String>()) }
}

pub fn pdf_summary(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let sys = crate::memory::system_prompt(prompts::PDF_SUMMARY);
    let user = with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS));
    let v = llm.chat_json(&model, &sys, &user, None, 140)?;
    let summary = field(&v, "summary");
    let bullets: Vec<String> = v
        .get("bullets")
        .and_then(|b| b.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().trim_start_matches(['•', '-', '*']).trim())
                .filter(|s| !s.is_empty())
                .map(|s| format!("• {s}"))
                .collect()
        })
        .unwrap_or_default();
    let body = if !bullets.is_empty() {
        bullets.join("\n")
    } else {
        field(&v, "suggestion")
    };
    if body.is_empty() {
        return Err(anyhow!("model gave no summary"));
    }
    let summary = if summary.is_empty() { "PDF summary".into() } else { summary };
    Ok((summary, Action::Summary { text: body }, model))
}

/// PDF on screen, no table: ask before summarizing (no model call, instant).
pub fn ask_summary(text: &str) -> Outcome {
    ("Summarize what's on this page?".into(), Action::AskSummary { text: text.to_string() }, "none (asks first)".into())
}

pub fn spreadsheet(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let sys = crate::memory::system_prompt(prompts::SPREADSHEET);
    let user = with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS));
    let v = llm.chat_json(&model, &sys, &user, None, 110)?;
    let summary = field(&v, "summary");
    let mut suggestion = field(&v, "suggestion");
    if suggestion.is_empty() {
        suggestion = summary.clone();
    }
    let summary = if summary.is_empty() { "Spreadsheet help".into() } else { summary };
    Ok((summary, Action::Copy { text: suggestion }, model))
}

fn clean_form_fields(raw: Vec<FormField>) -> Vec<FormField> {
    raw.into_iter()
        .filter_map(|mut f| {
            let lbl = f.label.trim().trim_end_matches(['*', ':', '?']).trim();
            let low_lbl = lbl.to_lowercase();
            if lbl.is_empty()
                || matches!(
                    low_lbl.as_str(),
                    "submit" | "next" | "back" | "clear form" | "reset" | "cancel" | "register" | "send"
                )
            {
                return None;
            }
            let low_val = f.value.trim().to_lowercase();
            if matches!(
                low_val.as_str(),
                "your answer" | "type here" | "enter your answer" | "choose" | "select" | "n/a"
            ) {
                f.value.clear();
            }
            f.label = lbl.to_string();
            Some(f)
        })
        .collect()
}

pub fn form_fill(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let mut prefix = String::new();
    if let Some(prof) = crate::profile::prompt_block() {
        prefix.push_str(&prof);
        prefix.push_str("\n\n");
    }
    let sys = crate::memory::system_prompt(prompts::FORM);
    let body = format!("{prefix}{}", with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS)));
    let v = llm.chat_json(&model, &sys, &body, None, 200)?;
    let summary = field(&v, "summary");
    let raw_fields: Vec<FormField> = v
        .get("fields")
        .and_then(|f| f.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let label = item.get("label").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                    let value = item.get("value").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                    if label.is_empty() { None } else { Some(FormField { label, value }) }
                })
                .collect()
        })
        .unwrap_or_default();
    let fields = clean_form_fields(raw_fields);
    if fields.is_empty() {
        return Err(anyhow!("couldn't detect form fields on screen"));
    }
    let summary = if summary.is_empty() {
        format!("Detected {} form field{}", fields.len(), if fields.len() == 1 { "" } else { "s" })
    } else {
        summary
    };
    Ok((summary, Action::Form { fields }, model))
}

/// Zero-LLM regex extraction for emails, links, or phone numbers on screen.
pub fn extract_items(text: &str, request: Option<&str>) -> Option<Outcome> {
    let r = request.unwrap_or("").to_lowercase();
    let (label, pattern) = if r.contains("email") || r.contains("mail") {
        ("Emails on screen", r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b")
    } else if r.contains("link") || r.contains("url") || r.contains("website") {
        ("Links on screen", r#"(?i)https?://[^\s<>"')\]]+"#)
    } else if r.contains("phone") || r.contains("number") || r.contains("mobile") {
        ("Phone numbers on screen", r"(?:\+?\d{1,3}[\s-]?)?(?:\(?\d{3,5}\)?[\s-]?)\d{3,5}[\s-]?\d{3,5}")
    } else {
        return None;
    };
    let re = Regex::new(pattern).ok()?;
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for m in re.find_iter(text) {
        let s = m.as_str().trim().trim_end_matches(['.', ',', ';']);
        if s.len() >= 5 && seen.insert(s.to_string()) {
            items.push(s.to_string());
        }
    }
    if items.is_empty() {
        return Some((format!("No {label} found"), Action::Copy { text: String::new() }, "none (OCR regex)".into()));
    }
    let summary = format!("{label}: {} found", items.len());
    Some((summary, Action::Copy { text: items.join("\n") }, "none (OCR regex)".into()))
}

pub fn generic(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let sys = crate::memory::system_prompt(prompts::GENERIC);
    let user = with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS));
    let v = llm.chat_json(&model, &sys, &user, None, 95)?;
    let summary = field(&v, "summary");
    // Not a terminal, so never a runnable command here (Run would paste it into a
    // browser or chat). Anything else becomes text to copy.
    let action = match field(&v, "task").as_str() {
        "reply" if !field(&v, "reply").is_empty() => Action::Reply { text: field(&v, "reply") },
        _ => {
            let mut text = field(&v, "suggestion");
            if text.is_empty() {
                text = field(&v, "summary");
            }
            Action::Copy { text }
        }
    };
    Ok((summary, action, model))
}

/// Downscaled JPEG → vision model. Used when there is little text to OCR.
pub fn vision(llm: &Llm, cap: &Captured, ctx: &Ctx) -> Result<Outcome> {
    let model = config::vision_model();
    let b64 = to_jpeg_b64(cap)?;
    let q = format!(
        "{}{}",
        ctx.memory.map(|m| format!("{m}\n\n")).unwrap_or_default(),
        ctx.request.unwrap_or("What should I do next here?")
    );
    let sys = crate::memory::system_prompt(prompts::VISION);
    let v = llm.chat_json(&model, &sys, &q, Some(b64), 160)?;
    Ok((field(&v, "summary"), Action::Copy { text: field(&v, "suggestion") }, model))
}

fn to_jpeg_b64(cap: &Captured) -> Result<String> {
    let mut rgb = Vec::with_capacity((cap.width * cap.height * 3) as usize);
    for p in cap.bgra.chunks_exact(4) {
        rgb.extend_from_slice(&[p[2], p[1], p[0]]);
    }
    let img = image::RgbImage::from_raw(cap.width, cap.height, rgb)
        .ok_or_else(|| anyhow!("bad capture buffer"))?;
    let img = if cap.width > config::VISION_MAX_WIDTH {
        let nh = (cap.height as f32 * config::VISION_MAX_WIDTH as f32 / cap.width as f32) as u32;
        image::imageops::resize(&img, config::VISION_MAX_WIDTH, nh.max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80).encode_image(&img)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(out))
}

/// Spoken request → plan of safe tool steps (see agent.rs).
pub fn agent(llm: &Llm, text: &str, app: &str, title: &str, ocr: &OcrOutput, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let request = ctx.request.unwrap_or("");
    let mut user = String::new();
    if let Some(m) = ctx.memory {
        user.push_str(m);
        user.push_str("\n\n");
    }
    let screen: String = text.chars().take(800).collect();
    user.push_str(&format!("Active window: {app} - {title}\nScreen text (for context):\n{screen}\n\nRequest: {request}"));
    let sys = crate::memory::system_prompt(prompts::AGENT);
    let v = llm.chat_json(&model, &sys, &user, None, 260)?;
    let (summary, mut steps) = crate::agent::parse_plan(&v)?;
    // Tables come from OCR geometry, never from the model.
    for st in steps.iter_mut() {
        if let crate::agent::Step::SaveTable { rows, .. } = st {
            *rows = table::extract(&ocr.all_words()).unwrap_or_default();
        }
    }
    Ok((summary, Action::Plan { steps }, model))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_open_becomes_start_process() {
        assert_eq!(windowsify("xdg-open https://lattedit.xyz"), "Start-Process https://lattedit.xyz");
        assert_eq!(windowsify("open report.pdf"), "Start-Process report.pdf");
        assert_eq!(windowsify("pip install requests"), "pip install requests");
        assert_eq!(windowsify("openssl version"), "openssl version");
    }

    #[test]
    fn cleans_form_buttons_and_placeholders() {
        let cleaned = clean_form_fields(vec![
            FormField { label: "Full Name *".into(), value: "Abhay".into() },
            FormField { label: "GitHub".into(), value: "Your answer".into() },
            FormField { label: "Submit".into(), value: "Submit".into() },
        ]);
        assert_eq!(cleaned.len(), 2);
        assert_eq!(cleaned[0].label, "Full Name");
        assert_eq!(cleaned[1].value, "");
    }
}
