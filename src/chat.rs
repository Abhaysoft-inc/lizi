//! Rebuilds a chat conversation from OCR geometry + optional bubble background color,
//! so replies know exactly which messages are ME vs THEM and which latest burst to answer.
//!
//! WhatsApp / Telegram / Slack-style layout:
//!   [ chat list | header ............................ ]
//!   [ chat list |  THEM bubble (left, neutral bg)     ]
//!   [ chat list |               ME bubble (right, tinted bg + ticks) ]
//!   [ chat list | input box ......................... ]

use crate::types::OcrOutput;
use regex::Regex;
use std::sync::OnceLock;

/// Top part with the contact name / pinned message (ignored).
pub const HEADER_FRACTION: f32 = 0.16;
/// Bottom part with the "Type a message" box (ignored).
pub const INPUT_FRACTION: f32 = 0.11;
/// Max consecutive trailing THEM bubbles to treat as one reply burst.
const MAX_BURST_BUBBLES: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub from_me: bool,
    pub text: String,
    pub y0: f32,
    pub y1: f32,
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
/// Returns `(cleaned_text, has_timestamp, has_outgoing_ticks)`.
fn clean(t: &str) -> (String, bool, bool) {
    let has_ts = timestamp_re().is_match(t);
    let has_unicode_ticks = t.chars().any(|c| matches!(c, '✓' | '✔' | '√'));
    let t = timestamp_re().replace_all(t, "");
    let t: String = t.chars().filter(|c| !matches!(c, '✓' | '✔' | '√')).collect();
    let cleaned = t.split_whitespace().collect::<Vec<_>>().join(" ");
    // Timestamp-only lines sometimes leave tiny OCR tick debris like "v." or "v.'".
    if has_ts && matches!(cleaned.as_str(), "v" | "v." | "v'" | "v.'" | "vv" | "V" | "V." | "//" | "|") {
        return (String::new(), true, true);
    }
    (cleaned, has_ts, has_unicode_ticks)
}

fn is_system_banner(low: &str) -> bool {
    matches!(
        low,
        "today" | "yesterday" | "message" | "unread messages" | "this message was deleted" | "you deleted this message"
    ) || low.starts_with("type a message")
        || low.starts_with("write a message")
        || low.starts_with("messages and calls are end-to-end encrypted")
        || low.starts_with("this business won't")
        || low.starts_with("this business wont")
        || low.starts_with("missed voice call")
        || low.starts_with("missed video call")
        || low == "click to call back"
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

struct BubbleState {
    text: String,
    min_x0: f32,
    max_x1: f32,
    y0: f32,
    y1: f32,
    last_line_x0: f32,
    closed: bool,
    has_ticks: bool,
    /// True if the bubble started with a quoted "You" line inside someone's reply.
    saw_quote_you: bool,
}

/// Samples background pixels inside the bubble margin (just outside text glyphs) and
/// returns `(green_excess, blue_excess)` to detect tinted ME bubbles (WhatsApp green,
/// iMessage/Telegram blue) without confusing dark slate-gray THEM bubbles (`#202C33`).
fn bubble_bg_tint(bgra: &[u8], img_w: u32, img_h: u32, b: &BubbleState) -> Option<(i32, i32)> {
    if bgra.len() < (img_w as usize) * (img_h as usize) * 4 || img_w == 0 || img_h == 0 {
        return None;
    }
    let px = |x: i32, y: i32| -> Option<(i32, i32, i32)> {
        if x < 0 || y < 0 || x >= img_w as i32 || y >= img_h as i32 {
            return None;
        }
        let idx = ((y as usize) * (img_w as usize) + (x as usize)) * 4;
        Some((bgra[idx + 2] as i32, bgra[idx + 1] as i32, bgra[idx] as i32)) // (R, G, B)
    };

    // Probe bubble interior margin: slightly left/right of text bounds and near top/bottom padding.
    let probes = [
        ((b.min_x0 - 6.0) as i32, (b.y0 + 4.0) as i32),
        ((b.max_x1 + 6.0) as i32, (b.y0 + 4.0) as i32),
        ((b.min_x0 + 4.0) as i32, (b.y0 - 4.0) as i32),
        ((b.max_x1 - 4.0) as i32, (b.y1 + 4.0) as i32),
        ((b.min_x0 - 6.0) as i32, ((b.y0 + b.y1) * 0.5) as i32),
        ((b.max_x1 + 6.0) as i32, ((b.y0 + b.y1) * 0.5) as i32),
    ];

    let mut samples: Vec<(i32, i32)> = Vec::new();
    for (x, y) in probes {
        if let Some((r, g, bl)) = px(x, y) {
            let green_excess = g - r.max(bl);
            let blue_excess = bl - r.max(g);
            samples.push((green_excess, blue_excess));
        }
    }
    if samples.is_empty() {
        return None;
    }
    samples.sort_by_key(|s| s.0.max(s.1));
    Some(samples[samples.len() / 2])
}

/// Parses bubbles using OCR geometry only (fallback / unit tests without screenshot buffer).
pub fn parse(ocr: &OcrOutput, width: f32, height: f32) -> Vec<Bubble> {
    parse_with(ocr, width, height, crate::settings::get().chat_sidebar)
}

/// Parses bubbles using both OCR geometry and BGRA screenshot pixel colors.
pub fn parse_with_image(ocr: &OcrOutput, bgra: &[u8], width: u32, height: u32) -> Vec<Bubble> {
    parse_full(
        ocr,
        Some((bgra, width, height)),
        width as f32,
        height as f32,
        crate::settings::get().chat_sidebar,
    )
}

/// `sidebar` = share of the window taken by the chat list on the left (fallback when no gutter is found).
pub fn parse_with(ocr: &OcrOutput, width: f32, height: f32, sidebar: f32) -> Vec<Bubble> {
    parse_full(ocr, None, width, height, sidebar)
}

fn parse_full(
    ocr: &OcrOutput,
    image: Option<(&[u8], u32, u32)>,
    width: f32,
    height: f32,
    sidebar: f32,
) -> Vec<Bubble> {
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

    let mut states: Vec<BubbleState> = vec![];
    for l in lines {
        let (text, has_ts, has_ticks) = clean(&l.text);
        let low = text.to_lowercase();
        let lh = (l.y1 - l.y0).max(8.0);
        if text.is_empty() {
            if has_ts {
                if let Some(last) = states.last_mut() {
                    if !last.closed && l.y0 - last.y1 < lh * 1.8 {
                        last.closed = true;
                    }
                    if has_ticks {
                        last.has_ticks = true;
                    }
                }
            }
            continue;
        }
        if is_system_banner(&low) {
            continue;
        }
        let dist_left = l.x0 - pane_x0;
        let dist_right = width - l.x1;
        // Centred short text = date/unread separator like "Today" or "2 unread messages".
        if (dist_left - dist_right).abs() < pane_w * 0.14 && (l.x1 - l.x0) < pane_w * 0.35 {
            continue;
        }

        let aligned_open = states.last().map_or(false, |prev| {
            !prev.closed
                && l.y0 - prev.y1 < lh * 1.25
                && ((l.x0 - prev.last_line_x0).abs() < pane_w * 0.12
                    || (l.x0 >= prev.min_x0 - pane_w * 0.05 && l.x1 <= prev.max_x1 + pane_w * 0.15))
        });

        if aligned_open {
            let prev = states.last_mut().unwrap();
            if prev.saw_quote_you && prev.text == "You" {
                // Quote box: "You" header followed by quoted snippet; mark clearly.
                prev.text = format!("[quoting ME: {text}]");
            } else {
                prev.text.push(' ');
                prev.text.push_str(&text);
            }
            prev.min_x0 = prev.min_x0.min(l.x0);
            prev.max_x1 = prev.max_x1.max(l.x1);
            prev.y1 = prev.y1.max(l.y1);
            prev.last_line_x0 = l.x0;
            if has_ticks {
                prev.has_ticks = true;
            }
            if has_ts {
                prev.closed = true;
            }
        } else {
            let saw_quote_you = text == "You";
            states.push(BubbleState {
                text,
                min_x0: l.x0,
                max_x1: l.x1,
                y0: l.y0,
                y1: l.y1,
                last_line_x0: l.x0,
                closed: has_ts,
                has_ticks,
                saw_quote_you,
            });
        }
    }

    // Decide ME vs THEM using full-bubble geometry + ticks + optional pixel background tint.
    states
        .into_iter()
        .map(|s| {
            let dist_left = (s.min_x0 - pane_x0).max(0.0);
            let dist_right = (width - s.max_x1).max(0.0);

            let geom_me = if s.has_ticks && dist_left > pane_w * 0.12 {
                true
            } else if dist_left > pane_w * 0.22 && dist_right < dist_left {
                true
            } else {
                // Wide right-anchored ME bubble (e.g. multi-line bubble spanning 65-80% of pane).
                dist_right < pane_w * 0.13 && dist_left > pane_w * 0.15 && dist_left > dist_right * 1.4
            };

            let from_me = match image.and_then(|(bgra, iw, ih)| bubble_bg_tint(bgra, iw, ih, &s)) {
                // Green (WhatsApp dark #005C4B / light #D9FDD3) or saturated blue (Messenger/iMessage).
                Some((green_ex, blue_ex)) if green_ex >= 10 || blue_ex >= 35 => {
                    !(dist_left < pane_w * 0.08 && dist_right > pane_w * 0.28)
                }
                _ => geom_me,
            };

            Bubble {
                from_me,
                text: s.text,
                y0: s.y0,
                y1: s.y1,
            }
        })
        .collect()
}

/// The newest message from the other side.
#[cfg(test)]
pub fn latest_incoming(bubbles: &[Bubble]) -> Option<&Bubble> {
    bubbles.iter().rev().find(|b| !b.from_me)
}

/// True if the very last visible bubble in the chat was sent by ME (no unanswered incoming message at bottom).
pub fn last_message_is_mine(bubbles: &[Bubble]) -> bool {
    bubbles.last().is_some_and(|b| b.from_me)
}

/// The other side's latest unanswered burst at the bottom of the chat:
/// consecutive THEM bubbles (up to `MAX_BURST_BUBBLES`), stopping at any ME bubble
/// or large vertical gap (older conversation burst).
/// Returns `None` if ME already sent the newest message(s) at the bottom.
pub fn latest_incoming_run(bubbles: &[Bubble]) -> Option<String> {
    let last = bubbles.last()?;
    if last.from_me {
        return None;
    }

    let mut heights: Vec<f32> = bubbles.iter().map(|b| (b.y1 - b.y0).max(16.0)).collect();
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let typical_h = heights[heights.len() / 2].clamp(18.0, 48.0);
    let max_gap = typical_h * 4.5;

    let end = bubbles.len() - 1;
    let mut start = end;
    while start > 0 && end - (start - 1) < MAX_BURST_BUBBLES {
        let prev = &bubbles[start - 1];
        let curr = &bubbles[start];
        if prev.from_me {
            break;
        }
        let gap = (curr.y0 - prev.y1).max(0.0);
        if gap > max_gap {
            break;
        }
        start -= 1;
    }
    Some(
        bubbles[start..=end]
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join(" / "),
    )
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
        assert!(last_message_is_mine(&b));
        assert!(latest_incoming_run(&b).is_none());
        assert!(!b.iter().any(|x| x.text.contains("Good Night") || x.text.contains("Today")));
        // Slice before ME's final reply: last burst from THEM = Anant's 3 lines.
        let before_my_last = &b[..b.len() - 1];
        assert_eq!(
            latest_incoming_run(before_my_last).unwrap(),
            "Anant KNIT / Wallahi habibi / Test: Ai ji kuch kariye"
        );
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

    #[test]
    fn multiline_wide_me_bubble_and_gap_burst_split() {
        // Multi-line ME bubble where line 1 is short inside a wide bubble, plus an old THEM msg above a big gap.
        let ocr = OcrOutput {
            lines: vec![
                line("Sidebar", 100.0, 250.0, 80.0),
                line("Old question from morning 9:00 am", 500.0, 220.0, 280.0), // big gap below
                line("Sure", 820.0, 420.0, 50.0),                                 // line 1 of wide ME bubble
                line("I will send the updated deck by 5 pm today 2:10 pm v.", 820.0, 445.0, 1000.0),
                line("Great thanks 2:15 pm", 500.0, 740.0, 180.0),                // recent burst (2 bubbles)
                line("Can you share link too? 2:15 pm", 500.0, 780.0, 240.0),
                line("Type a message", 540.0, 965.0, 130.0),
            ],
        };
        let b = parse_with(&ocr, 1920.0, 1080.0, 0.25);
        assert_eq!(b.len(), 4);
        assert!(!b[0].from_me);
        assert!(b[1].from_me, "wide multi-line ME bubble must be classified as ME");
        assert!(!b[2].from_me);
        assert!(!b[3].from_me);
        let run = latest_incoming_run(&b).unwrap();
        assert_eq!(run, "Great thanks / Can you share link too?");
    }

    #[test]
    fn pixel_tint_classifies_wide_green_me_bubble() {
        let w = 1000u32;
        let h = 600u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        // Neutral dark background (#202C33) everywhere by default.
        for p in bgra.chunks_exact_mut(4) {
            p[0] = 0x33; // B
            p[1] = 0x2C; // G
            p[2] = 0x20; // R
            p[3] = 0xFF;
        }
        // Paint ME bubble region (x: 340..960, y: 200..260) WhatsApp dark green (#005C4B).
        for y in 200..260 {
            for x in 340..960 {
                let idx = ((y * w + x) * 4) as usize;
                bgra[idx] = 0x4B;     // B
                bgra[idx + 1] = 0x5C; // G
                bgra[idx + 2] = 0x00; // R
            }
        }
        let ocr = OcrOutput {
            lines: vec![
                line("Chat 1", 40.0, 150.0, 60.0),
                line("Haan bhai done hai", 360.0, 215.0, 580.0), // green ME bubble
                line("Badhiya, kal milte hain", 280.0, 320.0, 220.0), // neutral THEM bubble
                line("Type a message", 300.0, 560.0, 120.0),
            ],
        };
        let b = parse_with_image(&ocr, &bgra, w, h);
        assert_eq!(b.len(), 2);
        assert!(b[0].from_me, "green WhatsApp bubble should be ME");
        assert!(!b[1].from_me, "neutral bubble should be THEM");
    }
}
