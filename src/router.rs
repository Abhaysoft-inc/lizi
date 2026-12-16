//! Rule-based task detection: microseconds, no model call.

use crate::types::Task;
use regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppHint {
    Terminal,
    Pdf,
    Spreadsheet,
    Chat,
    Email,
    Form,
    Other,
}

const TERMINALS: &[&str] = &[
    "windowsterminal.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "openconsole.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "code.exe", // VS Code integrated terminal
];
const PDF_APPS: &[&str] = &["acrord32.exe", "acrobat.exe", "sumatrapdf.exe", "foxitpdfreader.exe"];
const SPREADSHEET_APPS: &[&str] = &["excel.exe", "et.exe", "scalc.exe"];
const SPREADSHEET_TITLES: &[&str] = &["google sheets", "microsoft excel", "libreoffice calc", ".xlsx", ".csv"];
const CHAT_APPS: &[&str] = &[
    "whatsapp.exe",
    "whatsapp.root.exe",
    "slack.exe",
    "telegram.exe",
    "ms-teams.exe",
    "discord.exe",
];
const CHAT_TITLES: &[&str] = &["whatsapp", "slack", "telegram", "teams", "discord", "messenger"];
const EMAIL_APPS: &[&str] = &["outlook.exe", "olk.exe", "thunderbird.exe"];
const EMAIL_TITLES: &[&str] = &["gmail", "outlook", "inbox", "yahoo mail", "proton mail", "protonmail"];
const FORM_TITLES: &[&str] = &[
    "google forms", "forms.gle", "typeform", "jotform", "tally.so", "application form",
    "registration form", "feedback form", "survey", "sign up", "signup", "checkout",
];
const ERROR_WORDS: &[&str] = &[
    "error",
    "traceback",
    "exception",
    "not recognized",
    "not found",
    "failed",
    "denied",
    "cannot find",
    "fatal:",
    "panicked",
    "command not found",
];

pub fn app_hint(process: &str, title: &str) -> AppHint {
    let t = title.to_lowercase();
    if TERMINALS.contains(&process) {
        AppHint::Terminal
    } else if t.contains(".pdf") || t.ends_with(" pdf") || t.contains(" pdf ") || PDF_APPS.contains(&process) {
        AppHint::Pdf
    } else if SPREADSHEET_APPS.contains(&process) || SPREADSHEET_TITLES.iter().any(|k| t.contains(k)) {
        AppHint::Spreadsheet
    } else if EMAIL_APPS.contains(&process) || EMAIL_TITLES.iter().any(|k| t.contains(k)) {
        AppHint::Email
    } else if CHAT_APPS.contains(&process) || CHAT_TITLES.iter().any(|k| t.contains(k)) {
        AppHint::Chat
    } else if FORM_TITLES.iter().any(|k| t.contains(k)) {
        AppHint::Form
    } else {
        AppHint::Other
    }
}

const BROWSERS: &[&str] = &["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "vivaldi.exe", "arc.exe"];

/// A PDF open in a browser has the document's title in the tab, not "….pdf". So after
/// OCR, look at the top of the window for either signal:
/// - ".pdf" in the address bar (spaces removed, as OCR may split the URL), or
/// - the PDF viewer's toolbar: a page counter like "10 / 67" plus a zoom like "144%".
pub fn refine_hint(hint: AppHint, process: &str, ocr: &crate::types::OcrOutput, height: f32) -> AppHint {
    if hint != AppHint::Other || !BROWSERS.contains(&process) {
        return hint;
    }
    let top = height * 0.18;
    let band: String = ocr
        .lines
        .iter()
        .filter(|l| l.words.first().is_some_and(|w| w.y + w.h <= top))
        .map(|l| l.text.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    if band.replace(' ', "").contains(".pdf") {
        return AppHint::Pdf;
    }
    static PAGE: OnceLock<Regex> = OnceLock::new();
    static ZOOM: OnceLock<Regex> = OnceLock::new();
    let page = PAGE.get_or_init(|| Regex::new(r"\b\d{1,4}\s*/\s*\d{1,4}\b").unwrap());
    let zoom = ZOOM.get_or_init(|| Regex::new(r"\b\d{2,3}\s*%").unwrap());
    if page.is_match(&band) && zoom.is_match(&band) {
        return AppHint::Pdf;
    }
    hint
}

pub fn has_error(text: &str) -> bool {
    let low = text.to_lowercase();
    ERROR_WORDS.iter().any(|w| low.contains(w))
}

/// Heuristic for web/app forms in OCR text.
pub fn has_form(text: &str) -> bool {
    let low = text.to_lowercase();
    let mut score = 0usize;
    for strong in ["your answer", "indicates required question", "clear form", "choose an option", "select an option"] {
        if low.contains(strong) {
            score += 2;
        }
    }
    for cue in [
        "full name", "first name", "last name", "name *", "name:", "email", "phone", "mobile",
        "address", "college", "university", "branch", "roll no", "roll number", "github",
        "linkedin", "portfolio", "team name", "project title", "submit", "register",
        "required", "pin code", "zip code", "enter your", "type here",
    ] {
        if low.contains(cue) {
            score += 1;
        }
    }
    score >= 3
}

/// Words that mean "do something" (English + Hinglish) → the task agent.
const ACTION_WORDS: &[&str] = &[
    "open", "launch", "start ", "search", "google ", "play", "pause", "resume", "next song",
    "next track", "previous song", "previous track", "skip", "youtube", "go to", "visit",
    "switch to", "create", "make a", "make new", "new folder", "new file", "new tab",
    "close tab", "reopen tab", "refresh", "reload", "screenshot", "snip", "minimize",
    "rename", "move ", "save", "volume", "mute", "unmute", "louder", "quieter", "brightness",
    "lock", "timer", "remind", "type ", "write ", "press", "send", "fill", "undo",
    "kholo", "khol do", "khol", "kholna", "chalao", "chala do", "chalu", "laga do", "dhundo",
    "search karo", "bana do", "banao", "awaaz", "aawaz", "band karo", "rok do", "bajao",
    "baja do", "bhejo", "bhej do", "likho", "likh do", "yaad dila", "gaana",
];

const LAUNCH_WORDS: &[&str] = &["open", "launch", "go to", "switch to", "kholo", "khol", "kholna"];

pub fn is_action(request: &str) -> bool {
    let r = format!(" {} ", request.to_lowercase());
    ACTION_WORDS.iter().any(|w| r.contains(&format!(" {}", w.trim_end())))
}

fn has_launch_action(request: &str) -> bool {
    let r = format!(" {} ", request.to_lowercase());
    LAUNCH_WORDS.iter().any(|w| r.contains(&format!(" {}", w.trim_end())))
}

/// Final routing once OCR text is known. A spoken request can override the app guess.
pub fn route(hint: AppHint, text: &str, words: usize, min_words: usize, request: Option<&str>) -> Task {
    if let Some(r) = request.map(|r| r.to_lowercase()) {
        let has = |ks: &[&str]| ks.iter().any(|k| r.contains(k));
        if has(&["extract email", "extract link", "extract url", "extract phone", "extract number", "all links", "all emails"]) {
            return Task::Extract;
        }
        if has(&["table", "excel", "sheet", "spreadsheet"]) && !has_launch_action(&r) {
            return Task::Table;
        }
        if hint == AppHint::Pdf
            && has(&["summary", "summarize", "summarise", "explain", "tldr", "key point", "bullet", "notes"])
            && !has_launch_action(&r)
        {
            return Task::PdfSummary;
        }
        if has(&["fill form", "fill this form", "autofill", "form bharo", "fill details", "fill my"])
            && !has_launch_action(&r)
        {
            return Task::FormFill;
        }
        if (hint == AppHint::Terminal || has_error(text))
            && has(&["fix", "error", "command", "run", "install", "solve", "theek"])
            && !has_launch_action(&r)
        {
            return Task::TerminalFix;
        }
        // Compound requests like "open whatsapp and reply to last chat" need the agent first.
        if has_launch_action(&r) && is_action(&r) {
            return Task::Agent;
        }
        if hint != AppHint::Terminal && has(&["reply", "respond", "answer", "jawab", "bol do"]) {
            return Task::Reply;
        }
        if (hint == AppHint::Form || (hint == AppHint::Other && has_form(text)))
            && has(&["fill", "help", "complete"])
        {
            return Task::FormFill;
        }
        if is_action(&r) {
            return Task::Agent;
        }
        return if words < min_words { Task::Vision } else { Task::Generic };
    }
    match hint {
        AppHint::Terminal if has_error(text) => Task::TerminalFix,
        AppHint::Pdf => Task::Table,
        AppHint::Spreadsheet => Task::Spreadsheet,
        AppHint::Chat | AppHint::Email => Task::Reply,
        AppHint::Form => Task::FormFill,
        _ if has_form(text) => Task::FormFill,
        _ if words < min_words => Task::Vision,
        _ => Task::Generic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let h = app_hint("windowsterminal.exe", "PowerShell");
        assert_eq!(h, AppHint::Terminal);
        assert_eq!(route(h, "ModuleNotFoundError: No module named 'x'", 50, 20, None), Task::TerminalFix);
        assert_eq!(route(h, "PS C:\\> ls", 50, 20, None), Task::Generic);
        assert_eq!(app_hint("msedge.exe", "annual_report.pdf - Edge"), AppHint::Pdf);
        assert_eq!(app_hint("excel.exe", "Book1 - Excel"), AppHint::Spreadsheet);
        assert_eq!(route(AppHint::Spreadsheet, "A1 B1 #VALUE!", 30, 20, None), Task::Spreadsheet);
        assert_eq!(app_hint("chrome.exe", "(3) WhatsApp - Chrome"), AppHint::Chat);
        assert_eq!(app_hint("chrome.exe", "Inbox - Gmail"), AppHint::Email);
        assert_eq!(app_hint("chrome.exe", "Hackathon Registration - Google Forms"), AppHint::Form);
        assert_eq!(route(AppHint::Other, "", 3, 20, None), Task::Vision);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("put this table in Excel")), Task::Table);
        assert_eq!(route(AppHint::Pdf, "x", 50, 20, Some("summarize this pdf")), Task::PdfSummary);
        assert_eq!(route(AppHint::Other, "Full Name * Your answer Email * Submit", 50, 20, None), Task::FormFill);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("extract emails from this page")), Task::Extract);
        assert_eq!(route(AppHint::Chat, "x", 50, 20, Some("summarise this chat")), Task::Generic);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("reply saying I'll be late")), Task::Reply);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("open youtube and play lofi")), Task::Agent);
        assert_eq!(route(AppHint::Chat, "x", 50, 20, Some("awaaz kam karo")), Task::Agent);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("set a timer for 10 minutes")), Task::Agent);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("open whatsapp and reply to last chat")), Task::Agent);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("reply to last message")), Task::Reply);
        assert_eq!(route(AppHint::Other, "error: cannot find module", 50, 20, Some("fix this")), Task::TerminalFix);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("what is this page about")), Task::Generic);
    }

    #[test]
    fn pdf_in_browser() {
        use crate::types::{OcrLine, OcrOutput, OcrWord};
        let line = |t: &str, y: f32| OcrLine {
            text: t.into(),
            words: t.split(' ').map(|w| OcrWord { text: w.into(), x: 200.0, y, w: 100.0, h: 16.0 }).collect(),
        };
        let ocr = |ls: Vec<OcrLine>| OcrOutput { lines: ls };
        // Address bar, URL split by OCR.
        let a = ocr(vec![line("C:/Users/Abhay/Desktop/NNFS%20Question%20Bank%20(2) .pdf", 70.0), line("Hebb rule", 400.0)]);
        assert_eq!(refine_hint(AppHint::Other, "chrome.exe", &a, 1000.0), AppHint::Pdf);
        // No URL readable, but the viewer toolbar is.
        let b = ocr(vec![line("BEE056 Question Bank 10 / 67 - 144% +", 140.0)]);
        assert_eq!(refine_hint(AppHint::Other, "msedge.exe", &b, 1000.0), AppHint::Pdf);
        // ".pdf" only in the page body (a link in an article): not a PDF viewer.
        let c = ocr(vec![line("Download the report.pdf here", 600.0)]);
        assert_eq!(refine_hint(AppHint::Other, "chrome.exe", &c, 1000.0), AppHint::Other);
        // URL escapes like BEE056%20 are not a zoom level.
        let d = ocr(vec![line("NNFS%20BEE056%20notes 1 / 2", 70.0)]);
        assert_eq!(refine_hint(AppHint::Other, "chrome.exe", &d, 1000.0), AppHint::Other);
        // Not a browser, or already classified: unchanged.
        assert_eq!(refine_hint(AppHint::Other, "notepad.exe", &a, 1000.0), AppHint::Other);
        assert_eq!(refine_hint(AppHint::Chat, "chrome.exe", &a, 1000.0), AppHint::Chat);
    }
}
