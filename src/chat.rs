//! Rebuilds a chat conversation from OCR geometry, so replies go to the
//! LATEST incoming message instead of whatever text the model latches onto.
//!
//! WhatsApp / Telegram / Slack-style layout:
//!   [ chat list | header ............................ ]
//!   [ chat list |  THEM bubble (left)                 ]
//!   [ chat list |               ME bubble (right)     ]
//!   [ chat list | input box ......................... ]

use crate::types::OcrOutput;
use regex::Regex;
use std::sync::OnceLock;

/// Top part with the contact name / pinned message (ignored).
pub const HEADER_FRACTION: f32 = 0.16;
/// Bottom part with the "Type a message" box (ignored).
pub const INPUT_FRACTION: f32 = 0.11;

#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub from_me: bool,
    pub text: String,
}

struct Line {
    text: String,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
}

fn timestamp_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)\b\d{1,2}[:.]\d{2}\s*(am|pm)?\b").unwrap())
}

/// Strips times, ticks and stray symbols that OCR picks up from bubbles.
fn clean(t: &str) -> String {
    let t = timestamp_re().replace_all(t, "");
    let t: String = t.chars().filter(|c| !matches!(c, '✓' | '✔' | '√')).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Bubbles in time order (top = oldest). Empty if the layout doesn't look like a chat.
pub fn parse(ocr: &OcrOutput, width: f32, height: f32) -> Vec<Bubble> {
    parse_with(ocr, width, height, crate::settings::get().chat_sidebar)
}

/// `sidebar` = share of the window taken by the chat list on the left (ignored).
pub fn parse_with(ocr: &OcrOutput, width: f32, height: f32, sidebar: f32) -> Vec<Bubble> {
    let pane_x0 = width * sidebar.clamp(0.0, 0.6);
    let pane_w = width - pane_x0;
    let top = height * HEADER_FRACTION;
    let bottom = height * (1.0 - INPUT_FRACTION);

    let mut lines: Vec<Line> = ocr
        .lines
        .iter()
        .filter(|l| !l.words.is_empty())
        .map(|l| Line {
            text: l.text.clone(),
            x0: l.words.iter().map(|w| w.x).fold(f32::MAX, f32::min),
            x1: l.words.iter().map(|w| w.x + w.w).fold(f32::MIN, f32::max),
            y0: l.words.iter().map(|w| w.y).fold(f32::MAX, f32::min),
            y1: l.words.iter().map(|w| w.y + w.h).fold(f32::MIN, f32::max),
        })
        .filter(|l| l.x0 >= pane_x0 && l.y0 >= top && l.y1 <= bottom)
        .collect();
    lines.sort_by(|a, b| a.y0.partial_cmp(&b.y0).unwrap());

    let mut bubbles: Vec<(Bubble, f32)> = vec![]; // (bubble, bottom y)
    for l in lines {
        let text = clean(&l.text);
        let low = text.to_lowercase();
        if text.is_empty() || low.starts_with("type a message") || low.starts_with("write a message") || low == "message" {
            continue;
        }
        let dist_left = l.x0 - pane_x0;
        let dist_right = width - l.x1;
        // Centred short text = date separator like "Today".
        if (dist_left - dist_right).abs() < pane_w * 0.12 && (l.x1 - l.x0) < pane_w * 0.3 {
            continue;
        }
        let from_me = dist_right < dist_left;
        let lh = (l.y1 - l.y0).max(8.0);
        match bubbles.last_mut() {
            // Same side and close below the previous line → same bubble.
            Some((b, last_y)) if b.from_me == from_me && l.y0 - *last_y < lh * 0.9 => {
                b.text.push(' ');
                b.text.push_str(&text);
                *last_y = l.y1;
            }
            _ => bubbles.push((Bubble { from_me, text }, l.y1)),
        }
    }
    bubbles.into_iter().map(|(b, _)| b).collect()
}

/// The newest message from the other side.
#[cfg(test)]
pub fn latest_incoming(bubbles: &[Bubble]) -> Option<&Bubble> {
    bubbles.iter().rev().find(|b| !b.from_me)
}

/// The other side's latest burst: consecutive THEM bubbles (up to 4) ending at
/// the newest one, joined in order. People often split one thought across
/// bubbles ("mai naya folder bana ke isi me" / "website bana de rha").
pub fn latest_incoming_run(bubbles: &[Bubble]) -> Option<String> {
    let end = bubbles.iter().rposition(|b| !b.from_me)?;
    let mut start = end;
    while start > 0 && !bubbles[start - 1].from_me && end - (start - 1) < 4 {
        start -= 1;
    }
    Some(bubbles[start..=end].iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" / "))
}

/// "THEM: …" / "ME: …" transcript of the last `n` bubbles, oldest first.
pub fn transcript(bubbles: &[Bubble], n: usize) -> String {
    bubbles[bubbles.len().saturating_sub(n)..]
        .iter()
        .map(|b| format!("{}: {}", if b.from_me { "ME" } else { "THEM" }, b.text))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{OcrLine, OcrWord};

    /// One OCR line at (x, y) with the given width.
    fn line(text: &str, x: f32, y: f32, w: f32) -> OcrLine {
        OcrLine { text: text.into(), words: vec![OcrWord { text: text.into(), x, y, w, h: 20.0 }] }
    }

    #[test]
    fn whatsapp_layout() {
        // 1920×1080 window, like the WhatsApp desktop screenshot.
        let ocr = OcrOutput {
            lines: vec![
                line("Sandhya", 190.0, 270.0, 80.0),                      // chat list: ignored
                line("Good Night", 214.0, 300.0, 90.0),                   // chat list: ignored
                line("hakathon", 627.0, 64.0, 90.0),                      // header: ignored
                line("Today", 1203.0, 206.0, 40.0),                       // separator: ignored
                line("Mera naam h ki nahi? 2:35 pm", 1573.0, 265.0, 250.0), // me
                line("Aditya Civil", 627.0, 322.0, 90.0),                 // them (sender name)
                line("Abhay push krdo...... 2:36 pm", 627.0, 350.0, 220.0),
                line("What further to do...? 2:36 pm", 627.0, 440.0, 225.0),
                line("Install ollama 2:38 pm", 1635.0, 568.0, 185.0),     // me
                line("Anant KNIT", 627.0, 708.0, 85.0),                   // them
                line("Wallahi habibi 2:41 pm", 627.0, 756.0, 170.0),
                line("Test:", 627.0, 800.0, 40.0),                        // them
                line("Ai ji kuch kariye 2:42 pm", 627.0, 826.0, 185.0),
                line("Install Qwen models. Then run them locally 2:42 pm", 1059.0, 882.0, 760.0), // me
                line("Type a message", 668.0, 962.0, 140.0),              // input: ignored
            ],
        };
        let b = parse_with(&ocr, 1920.0, 1080.0, 0.28);
        let latest = latest_incoming(&b).unwrap();
        assert_eq!(latest.text, "Test: Ai ji kuch kariye");
        assert!(b.last().unwrap().from_me);
        assert!(!b.iter().any(|x| x.text.contains("Good Night") || x.text.contains("Today")));
        // Last burst from THEM = both of Anant's bubbles before my reply.
        assert_eq!(latest_incoming_run(&b).unwrap(), "Anant KNIT / Wallahi habibi / Test: Ai ji kuch kariye");
        let t = transcript(&b, 20);
        assert!(t.starts_with("ME: Mera naam h ki nahi?"));
        assert!(!t.contains("2:3"));
    }
}
