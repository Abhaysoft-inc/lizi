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
    R.get_or_init(|| Regex::new(r"(?i)\b\d{1,2}[:.]\d{2}\s*(am|pm|prn)?\b").unwrap())
}

/// Strips times, ticks and stray symbols that OCR picks up from bubbles.
fn clean(t: &str) -> (String, bool) {
    let has_ts = timestamp_re().is_match(t);
    let t = timestamp_re().replace_all(t, "");
    let t: String = t.chars().filter(|c| !matches!(c, '✓' | '✔' | '√')).collect();
    let cleaned = t.split_whitespace().collect::<Vec<_>>().join(" ");
    // Timestamp-only lines sometimes leave tiny OCR tick debris like "v." or "v.'".
    if has_ts && matches!(cleaned.as_str(), "v" | "v." | "v'" | "v.'" | "V" | "V." | "//" | "|") {
        return (String::new(), true);
    }
    (cleaned, has_ts)
}

/// Finds the vertical gutter separating the chat list sidebar from the message pane.
fn detect_pane_x0(lines: &[Line], input_x0: Option<f32>, width: f32, height: f32, fallback_sidebar: f32) -> f32 {
    let top = height * HEADER_FRACTION;
    let bottom = height * (1.0 - INPUT_FRACTION);
    let mut spans: Vec<(f32, f32)> = lines
        .iter()
        .filter(|l| l.y0 >= top && l.y1 <= bottom && l.x0 < width * 0.48 && (l.x1 - l.x0) >= 24.0)
        .map(|l| (l.x0, l.x1))
        .collect();
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (x0, x1) in spans {
        if let Some(last) = merged.last_mut() {
            if x0 <= last.1 + 8.0 {
                last.1 = last.1.max(x1);
                continue;
            }
        }
        merged.push((x0, x1));
    }

    let mut best_gap: Option<(f32, f32)> = None;
    for w in merged.windows(2) {
        let (a_end, b_start) = (w[0].1, w[1].0);
        let gap = b_start - a_end;
        let mid = (a_end + b_start) * 0.5;
        if gap >= width * 0.03 && mid >= width * 0.12 && mid <= width * 0.42 {
            if best_gap.map_or(true, |(pa, pb)| gap > pb - pa) {
                best_gap = Some((a_end, b_start));
            }
        }
    }

    let mut pane_x0 = match best_gap {
        Some((a_end, b_start)) => (a_end + b_start) * 0.5,
        None => width * fallback_sidebar.clamp(0.0, 0.6),
    };
    if let Some(ix) = input_x0 {
        pane_x0 = pane_x0.min((ix - width * 0.05).max(0.0));
    }
    pane_x0
}

/// Bubbles in time order (top = oldest). Empty if the layout doesn't look like a chat.
pub fn parse(ocr: &OcrOutput, width: f32, height: f32) -> Vec<Bubble> {
    parse_with(ocr, width, height, crate::settings::get().chat_sidebar)
}

/// `sidebar` = share of the window taken by the chat list on the left (fallback when no gutter is found).
pub fn parse_with(ocr: &OcrOutput, width: f32, height: f32, sidebar: f32) -> Vec<Bubble> {
    let top = height * HEADER_FRACTION;
    let bottom = height * (1.0 - INPUT_FRACTION);

    let all_lines: Vec<Line> = ocr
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
        .collect();

    let input_x0 = all_lines
        .iter()
        .filter(|l| l.y1 > bottom * 0.92)
        .find(|l| {
            let low = l.text.trim().to_lowercase();
            low.starts_with("type a message") || low.starts_with("write a message")
        })
        .map(|l| l.x0);

    let pane_x0 = detect_pane_x0(&all_lines, input_x0, width, height, sidebar);
    let pane_w = (width - pane_x0).max(1.0);

    let mut lines: Vec<Line> = all_lines
        .into_iter()
        .filter(|l| l.x0 >= pane_x0 && l.y0 >= top && l.y1 <= bottom)
        .collect();
    lines.sort_by(|a, b| a.y0.partial_cmp(&b.y0).unwrap());

    struct BubbleState {
        bubble: Bubble,
        x0: f32,
        last_y: f32,
        closed: bool,
    }

    let mut bubbles: Vec<BubbleState> = vec![];
    for l in lines {
        let (text, has_ts) = clean(&l.text);
        let low = text.to_lowercase();
        let lh = (l.y1 - l.y0).max(8.0);
        if text.is_empty() {
            if has_ts {
                if let Some(last) = bubbles.last_mut() {
                    if !last.closed && l.y0 - last.last_y < lh * 1.8 {
                        last.closed = true;
                    }
                }
            }
            continue;
        }
        if low.starts_with("type a message") || low.starts_with("write a message") || low == "message" {
            continue;
        }
        let dist_left = l.x0 - pane_x0;
        let dist_right = width - l.x1;
        // Centred short text = date separator like "Today".
        if (dist_left - dist_right).abs() < pane_w * 0.12 && (l.x1 - l.x0) < pane_w * 0.3 {
            continue;
        }

        let aligned_open = bubbles.last().map_or(false, |prev| {
            !prev.closed
                && l.y0 - prev.last_y < lh * 1.1
                && (l.x0 - prev.x0).abs() < pane_w * 0.10
        });

        if aligned_open {
            let prev = bubbles.last_mut().unwrap();
            prev.bubble.text.push(' ');
            prev.bubble.text.push_str(&text);
            prev.last_y = l.y1;
            if has_ts {
                prev.closed = true;
            }
        } else {
            let from_me = dist_left > pane_w * 0.22 && dist_right < dist_left;
            bubbles.push(BubbleState {
                bubble: Bubble { from_me, text },
                x0: l.x0,
                last_y: l.y1,
                closed: has_ts,
            });
        }
    }
    bubbles.into_iter().map(|s| s.bubble).collect()
}

/// The newest message from the other side.
#[cfg(test)]
pub fn latest_incoming(bubbles: &[Bubble]) -> Option<&Bubble> {
    bubbles.iter().rev().find(|b| !b.from_me)
}

/// The other side's latest burst: consecutive THEM bubbles (up to 6) ending at
/// the newest one, joined in order. People often split one thought across
/// bubbles ("mai naya folder bana ke isi me" / "website bana de rha").
pub fn latest_incoming_run(bubbles: &[Bubble]) -> Option<String> {
    let end = bubbles.iter().rposition(|b| !b.from_me)?;
    let mut start = end;
    while start > 0 && !bubbles[start - 1].from_me && end - (start - 1) < 6 {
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

    #[test]
    fn narrow_sidebar_and_ticks() {
        // Real WhatsApp Desktop 1920x1080 proportions: sidebar ends at ~367, messages start at 500.
        let ocr = OcrOutput {
            lines: vec![
                line("hakathon 4:00 pm", 190.0, 371.0, 177.0),
                line("You: abhay push", 190.0, 398.0, 151.0),
                line("3:52 pm v.'", 1748.0, 735.0, 72.0),
                line("kaise data pe train karaye hai log", 500.0, 435.0, 260.0),
                line("3:52 pm", 766.0, 446.0, 54.0),
                line("Abhay Electrical KNIT", 500.0, 788.0, 154.0),
                line("Ishaan Electrical KNIT", 508.0, 827.0, 157.0),
                line("kaise data pe train karaye hai log", 508.0, 852.0, 239.0),
                line("No idea", 501.0, 895.0, 60.0),
                line("3:53 pm", 692.0, 905.0, 55.0),
                line("Type a message", 541.0, 965.0, 136.0),
            ],
        };
        let b = parse_with(&ocr, 1920.0, 1080.0, 0.28);
        assert!(!b.is_empty());
        assert!(b.iter().all(|x| !x.from_me));
        let run = latest_incoming_run(&b).unwrap();
        assert!(run.contains("kaise data pe train karaye hai log"));
        assert!(run.contains("No idea"));
    }
}
