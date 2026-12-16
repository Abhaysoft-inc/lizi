//! One function per task. Each returns (summary, action, model used).

use crate::config;
use crate::llm::{field, Llm};
use crate::prompts;
use crate::chat;
use crate::table;
use crate::types::{Action, Captured, OcrOutput};
use anyhow::{anyhow, Result};
use base64::Engine;

pub type Outcome = (String, Action, String);

/// Prepends the spoken request (if any) to the screen text.
fn with_request(request: Option<&str>, body: &str) -> String {
    match request {
        Some(r) => format!("User asked: {r}\n\nScreen text:\n{body}"),
        None => body.to_string(),
    }
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn tail_chars(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(n)..].iter().collect()
}

pub fn terminal(llm: &Llm, text: &str, request: Option<&str>) -> Result<Outcome> {
    let model = config::code_model();
    let user = with_request(request, &last_lines(text, config::TERMINAL_MAX_LINES));
    let v = llm.chat_json(&model, prompts::TERMINAL, &user, None, 120)?;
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
    Ok((field(&v, "summary"), Action::Command { cmd, shell }, model))
}

/// No model call: geometry-based table extraction from OCR word boxes.
pub fn table(ocr: &OcrOutput) -> Option<Outcome> {
    let rows = table::extract(&ocr.all_words())?;
    let cols = rows.first().map(|r| r.len()).unwrap_or(0);
    let summary = format!("Found a table: {} rows × {} columns", rows.len(), cols);
    Some((summary, Action::Table { rows }, "none (OCR geometry)".into()))
}

/// Reply to the LATEST incoming chat message. The conversation is rebuilt from
/// bubble positions (chat::parse); the target message is picked in code.
pub fn reply(
    llm: &Llm,
    ocr: &OcrOutput,
    width: u32,
    height: u32,
    text: &str,
    request: Option<&str>,
) -> Result<Outcome> {
    let model = config::text_model();
    let bubbles = chat::parse(ocr, width as f32, height as f32);
    let user = match chat::latest_incoming(&bubbles) {
        Some(latest) => {
            let mut u = format!(
                "Conversation, oldest first (THEM = other person, ME = the user):\n{}\n\nLATEST message to reply to:\nTHEM: {}",
                chat::transcript(&bubbles, 12),
                latest.text
            );
            if let Some(r) = request {
                u.push_str(&format!("\n\nUser asked: {r}"));
            }
            u
        }
        // Layout not recognised: fall back to the raw screen text.
        None => with_request(request, &tail_chars(text, config::TEXT_MAX_CHARS)),
    };
    let v = llm.chat_json(&model, prompts::REPLY, &user, None, 160)?;
    let reply = field(&v, "reply");
    if reply.is_empty() {
        return Err(anyhow!("model gave no reply"));
    }
    let summary = match chat::latest_incoming(&bubbles) {
        Some(l) => format!("Replying to: {}", truncate(&l.text, 70)),
        None => field(&v, "summary"),
    };
    Ok((summary, Action::Reply { text: reply }, model))
}

fn truncate(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.to_string() } else { format!("{}…", c[..n].iter().collect::<String>()) }
}

pub fn generic(llm: &Llm, text: &str, request: Option<&str>) -> Result<Outcome> {
    let model = config::text_model();
    let user = with_request(request, &tail_chars(text, config::TEXT_MAX_CHARS));
    let v = llm.chat_json(&model, prompts::GENERIC, &user, None, 130)?;
    let summary = field(&v, "summary");
    let action = match field(&v, "task").as_str() {
        "terminal_fix" if !field(&v, "command").is_empty() => {
            Action::Command { cmd: field(&v, "command"), shell: "powershell".into() }
        }
        "reply" if !field(&v, "reply").is_empty() => Action::Reply { text: field(&v, "reply") },
        _ => Action::Copy { text: field(&v, "suggestion") },
    };
    Ok((summary, action, model))
}

/// Downscaled JPEG → vision model. Used when there is little text to OCR.
pub fn vision(llm: &Llm, cap: &Captured, request: Option<&str>) -> Result<Outcome> {
    let model = config::vision_model();
    let b64 = to_jpeg_b64(cap)?;
    let q = request.unwrap_or("What should I do next here?");
    let v = llm.chat_json(&model, prompts::VISION, q, Some(b64), 160)?;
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
