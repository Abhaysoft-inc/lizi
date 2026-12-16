//! Rule-based task detection: microseconds, no model call.

use crate::types::Task;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppHint {
    Terminal,
    Pdf,
    Chat,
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
const CHAT_APPS: &[&str] = &[
    "whatsapp.exe",
    "whatsapp.root.exe",
    "slack.exe",
    "telegram.exe",
    "ms-teams.exe",
    "discord.exe",
    "outlook.exe",
    "olk.exe",
];
const CHAT_TITLES: &[&str] =
    &["whatsapp", "gmail", "outlook", "slack", "telegram", "teams", "discord", "inbox", "messenger"];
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
    } else if t.contains(".pdf") || PDF_APPS.contains(&process) {
        AppHint::Pdf
    } else if CHAT_APPS.contains(&process) || CHAT_TITLES.iter().any(|k| t.contains(k)) {
        AppHint::Chat
    } else {
        AppHint::Other
    }
}

pub fn has_error(text: &str) -> bool {
    let low = text.to_lowercase();
    ERROR_WORDS.iter().any(|w| low.contains(w))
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
    ACTION_WORDS.iter().any(|w| r.contains(&format!(" {}", w.trim_end())) )
}

fn has_launch_action(request: &str) -> bool {
    let r = format!(" {} ", request.to_lowercase());
    LAUNCH_WORDS.iter().any(|w| r.contains(&format!(" {}", w.trim_end())))
}

/// Final routing once OCR text is known. A spoken request can override the app guess.
pub fn route(hint: AppHint, text: &str, words: usize, min_words: usize, request: Option<&str>) -> Task {
    if let Some(r) = request.map(|r| r.to_lowercase()) {
        let has = |ks: &[&str]| ks.iter().any(|k| r.contains(k));
        if has(&["table", "excel", "sheet", "spreadsheet"]) && !has_launch_action(&r) {
            return Task::Table;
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
        if is_action(&r) {
            return Task::Agent;
        }
        return if words < min_words { Task::Vision } else { Task::Generic };
    }
    match hint {
        AppHint::Terminal if has_error(text) => Task::TerminalFix,
        AppHint::Pdf => Task::Table,
        AppHint::Chat => Task::Reply,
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
        assert_eq!(app_hint("chrome.exe", "(3) WhatsApp - Chrome"), AppHint::Chat);
        assert_eq!(route(AppHint::Other, "", 3, 20, None), Task::Vision);
        assert_eq!(route(AppHint::Other, "x", 50, 20, Some("put this table in Excel")), Task::Table);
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
}
