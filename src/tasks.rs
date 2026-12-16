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
    match ctx.request {
        Some(r) => u.push_str(&format!("User asked: {r}\n\nScreen text:\n{body}")),
        None => u.push_str(body),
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

pub fn terminal(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::code_model();
    let user = with_request(ctx, &last_lines(text, config::TERMINAL_MAX_LINES));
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
    ctx: &Ctx,
) -> Result<Outcome> {
    let model = config::text_model();
    let bubbles = chat::parse(ocr, width as f32, height as f32);
    let latest_run = chat::latest_incoming_run(&bubbles);
    let user = match &latest_run {
        Some(latest) => {
            let mut u = ctx.memory.map(|m| format!("{m}\n\n")).unwrap_or_default();
            u += &format!(
                "Conversation, oldest first (THEM = other person, ME = the user):\n{}\n\nLATEST message(s) from THEM to reply to:\nTHEM: {}",
                chat::transcript(&bubbles, 12),
                latest
            );
            if let Some(r) = ctx.request {
                u.push_str(&format!("\n\nUser asked: {r}"));
            }
            u
        }
        // Layout not recognised: fall back to the raw screen text.
        None => with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS)),
    };
    let (prompt, max) = if crate::settings::get().explain_replies {
        (prompts::REPLY, 160)
    } else {
        (prompts::REPLY_FAST, 100)
    };
    let v = llm.chat_json(&model, prompt, &user, None, max)?;
    let reply = field(&v, "reply");
    if reply.is_empty() {
        return Err(anyhow!("model gave no reply"));
    }
    // Show what the model understood, so a wrong reading is obvious before Approve.
    let meaning = field(&v, "meaning");
    let summary = match (&latest_run, meaning.is_empty()) {
        (Some(_), false) => format!("They: {}", truncate(&meaning, 80)),
        (Some(l), true) => format!("Replying to: {}", truncate(l, 70)),
        (None, _) => field(&v, "summary"),
    };
    Ok((summary, Action::Reply { text: reply }, model))
}

fn truncate(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.to_string() } else { format!("{}…", c[..n].iter().collect::<String>()) }
}

pub fn generic(llm: &Llm, text: &str, ctx: &Ctx) -> Result<Outcome> {
    let model = config::text_model();
    let user = with_request(ctx, &tail_chars(text, config::TEXT_MAX_CHARS));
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
pub fn vision(llm: &Llm, cap: &Captured, ctx: &Ctx) -> Result<Outcome> {
    let model = config::vision_model();
    let b64 = to_jpeg_b64(cap)?;
    let q = format!(
        "{}{}",
        ctx.memory.map(|m| format!("{m}\n\n")).unwrap_or_default(),
        ctx.request.unwrap_or("What should I do next here?")
    );
    let v = llm.chat_json(&model, prompts::VISION, &q, Some(b64), 160)?;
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
    let v = llm.chat_json(&model, prompts::AGENT, &user, None, 260)?;
    let (summary, mut steps) = crate::agent::parse_plan(&v)?;
    // Tables come from OCR geometry, never from the model.
    for st in steps.iter_mut() {
        if let crate::agent::Step::SaveTable { rows, .. } = st {
            *rows = table::extract(&ocr.all_words()).unwrap_or_default();
        }
    }
    Ok((summary, Action::Plan { steps }, model))
}
