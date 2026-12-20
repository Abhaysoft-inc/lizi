//! Task agent: the model turns a spoken request into a short plan made ONLY of
//! the tools below. The island shows the plan; one Approve runs it.
//!
//! Safety rules (enforced in code, not by the model):
//! - fixed tool list, max 6 steps, no free-form shell commands
//! - paths must stay inside your user folder; no `..`
//! - file tools never overwrite or delete anything
//! - URLs must be http(s)

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub const MAX_STEPS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    OpenApp { name: String },
    OpenUrl { url: String },
    WebSearch { query: String, site: String },
    OpenFolder { path: String },
    TypeText { text: String },
    PressKeys { keys: String },
    CreateFolder { path: String },
    CreateFile { path: String, content: String },
    Rename { from: String, to: String },
    Move { from: String, to: String },
    SaveTable { path: String, rows: Vec<Vec<String>> },
    ReplyChat { instruction: String },
    Volume { action: String, level: u32 },
    Media { action: String },
    Brightness { level: u32 },
    Lock,
    Timer { minutes: f32, label: String },
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok())))
}

fn need(v: String, what: &str) -> Result<String> {
    if v.is_empty() {
        bail!("step is missing '{what}'")
    }
    Ok(v)
}

impl Step {
    pub fn from_json(v: &Value) -> Result<Step> {
        let tool = s(v, "tool").to_lowercase();
        Ok(match tool.as_str() {
            "open_app" => Step::OpenApp { name: need(s(v, "name"), "name")? },
            "open_url" => {
                let url = need(s(v, "url"), "url")?;
                if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(char::is_whitespace) {
                    bail!("not a web address: {url}");
                }
                Step::OpenUrl { url }
            }
            "web_search" | "search" => {
                let query = s(v, "query");
                if query.is_empty() {
                    Step::PressKeys { keys: "ctrl+l".into() }
                } else {
                    let site = s(v, "site").to_lowercase();
                    Step::WebSearch { query, site: if site.is_empty() { "google".into() } else { site } }
                }
            }
            "open_folder" | "open_file" => Step::OpenFolder { path: need(s(v, "path"), "path")? },
            "type_text" | "type" => Step::TypeText { text: need(s(v, "text"), "text")? },
            "press_keys" | "press" => Step::PressKeys { keys: need(s(v, "keys"), "keys")? },
            "create_folder" => Step::CreateFolder { path: need(s(v, "path"), "path")? },
            "create_file" => Step::CreateFile {
                path: need(s(v, "path"), "path")?,
                content: s(v, "content").chars().take(4000).collect(),
            },
            "rename" => Step::Rename { from: need(s(v, "from"), "from")?, to: need(s(v, "to"), "to")? },
            "move" => Step::Move { from: need(s(v, "from"), "from")?, to: need(s(v, "to"), "to")? },
            "save_table" => {
                let p = s(v, "path");
                Step::SaveTable { path: if p.is_empty() { "Downloads".into() } else { p }, rows: vec![] }
            }
            "reply_chat" | "reply_last" | "reply" => Step::ReplyChat { instruction: s(v, "instruction") },
            "volume" => {
                let action = s(v, "action").to_lowercase();
                let action = if action.is_empty() { "set".into() } else { action };
                if !["up", "down", "mute", "set"].contains(&action.as_str()) {
                    bail!("volume action must be up, down, mute or set");
                }
                Step::Volume { action, level: num(v, "level").unwrap_or(10.0).clamp(0.0, 100.0) as u32 }
            }
            "media" => {
                let action = s(v, "action").to_lowercase();
                let action = match action.as_str() {
                    "play" | "pause" | "play_pause" | "toggle" | "" => "play_pause",
                    "next" | "skip" => "next",
                    "prev" | "previous" | "back" => "prev",
                    "stop" => "stop",
                    _ => bail!("media action must be play_pause, next, prev or stop"),
                };
                Step::Media { action: action.into() }
            }
            "brightness" => Step::Brightness { level: num(v, "level").unwrap_or(50.0).clamp(0.0, 100.0) as u32 },
            "lock" | "lock_screen" => Step::Lock,
            "timer" | "reminder" => Step::Timer {
                minutes: num(v, "minutes").ok_or_else(|| anyhow!("timer needs minutes"))?.clamp(0.1, 24.0 * 60.0) as f32,
                label: { let l = s(v, "label"); if l.is_empty() { "Time's up".into() } else { l } },
            },
            other => bail!("unknown tool '{other}'"),
        })
    }

    /// What the island shows for this step.
    pub fn label(&self) -> String {
        match self {
            Step::OpenApp { name } => format!("Open {name}"),
            Step::OpenUrl { url } => format!("Open {url}"),
            Step::WebSearch { query, site } => format!("Search {} for \"{query}\"", title_case(site)),
            Step::OpenFolder { path } => format!("Open {path}"),
            Step::TypeText { text } => format!("Type \"{}\"", short(text, 60)),
            Step::PressKeys { keys } => {
                if keys.eq_ignore_ascii_case("enter") {
                    "Press Enter (sends / submits)".into()
                } else {
                    format!("Press {keys}")
                }
            }
            Step::CreateFolder { path } => format!("Create folder {path}"),
            Step::CreateFile { path, content } => format!("Create file {path} ({} chars)", content.chars().count()),
            Step::Rename { from, to } => format!("Rename {from} to {to}"),
            Step::Move { from, to } => format!("Move {from} to {to}"),
            Step::SaveTable { path, rows } => format!("Save table ({} rows) to Excel in {path}", rows.len()),
            Step::ReplyChat { instruction } => {
                if instruction.is_empty() {
                    "Read chat & paste reply draft".into()
                } else {
                    format!("Read chat & paste reply (\"{}\")", short(instruction, 40))
                }
            }
            Step::Volume { action, level } => match action.as_str() {
                "mute" => "Mute / unmute".into(),
                "set" => format!("Set volume to {level}%"),
                a => format!("Volume {a} {level}%"),
            },
            Step::Media { action } => match action.as_str() {
                "next" => "Next track".into(),
                "prev" => "Previous track".into(),
                "stop" => "Stop media".into(),
                _ => "Play / pause media".into(),
            },
            Step::Brightness { level } => format!("Set brightness to {level}%"),
            Step::Lock => "Lock the screen".into(),
            Step::Timer { minutes, label } => format!("Timer {}: \"{label}\"", fmt_minutes(*minutes)),
        }
    }

    fn opens_something(&self) -> bool {
        matches!(self, Step::OpenApp { .. } | Step::OpenUrl { .. } | Step::WebSearch { .. } | Step::OpenFolder { .. })
    }

    fn types_into_app(&self) -> bool {
        matches!(self, Step::TypeText { .. } | Step::PressKeys { .. })
    }
}

fn short(t: &str, n: usize) -> String {
    let c: Vec<char> = t.chars().collect();
    if c.len() <= n { t.into() } else { format!("{}…", c[..n].iter().collect::<String>()) }
}

fn title_case(s: &str) -> String {
    match s {
        "youtube" | "yt" => return "YouTube".into(),
        "github" => return "GitHub".into(),
        "maps" => return "Google Maps".into(),
        _ => {}
    }
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn fmt_minutes(m: f32) -> String {
    if m < 1.0 { format!("{:.0} s", m * 60.0) } else if m < 60.0 { format!("{m:.0} min") } else { format!("{:.1} h", m / 60.0) }
}

/// Parses the model's plan. Unknown / invalid steps make the whole plan fail.
pub fn parse_plan(v: &Value) -> Result<(String, Vec<Step>)> {
    let steps_v = v.get("steps").and_then(|x| x.as_array()).ok_or_else(|| anyhow!("model gave no steps"))?;
    if steps_v.is_empty() {
        bail!("model gave an empty plan");
    }
    if steps_v.len() > MAX_STEPS {
        bail!("plan has {} steps (max {MAX_STEPS})", steps_v.len());
    }
    let steps = steps_v.iter().map(Step::from_json).collect::<Result<Vec<_>>>()?;
    Ok((s(v, "summary"), steps))
}

// ---------- paths ----------

fn home() -> PathBuf {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).map(PathBuf::from).unwrap_or_else(|_| ".".into())
}

/// Known folders, preferring the OneDrive-redirected ones when they exist.
fn known(name: &str) -> Option<PathBuf> {
    let h = home();
    let pick = |n: &str| {
        let od = h.join("OneDrive").join(n);
        if od.is_dir() { od } else { h.join(n) }
    };
    Some(match name.to_lowercase().as_str() {
        "desktop" => pick("Desktop"),
        "documents" | "docs" | "my documents" => pick("Documents"),
        "downloads" => h.join("Downloads"),
        "pictures" | "photos" => pick("Pictures"),
        "music" => h.join("Music"),
        "videos" => h.join("Videos"),
        "home" | "~" => h,
        _ => return None,
    })
}

/// Turns "Desktop/hackathon notes.txt", "~/Documents/x" or "x" into an absolute
/// path inside the user folder. Relative paths go to the Desktop.
pub fn resolve(p: &str) -> Result<PathBuf> {
    let p = p.trim().trim_matches('"').replace('\\', "/");
    let rel = p.strip_prefix("~/").unwrap_or(&p);
    let mut parts = rel.splitn(2, '/');
    let first = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("");
    let path = if Path::new(&p).is_absolute() || p.chars().nth(1) == Some(':') {
        PathBuf::from(&p)
    } else if let Some(k) = known(first) {
        if rest.is_empty() { k } else { k.join(rest) }
    } else {
        known("desktop").unwrap().join(rel)
    };
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        bail!("'..' is not allowed in paths");
    }
    if !path.starts_with(home()) {
        bail!("only folders inside your user folder are allowed: {}", path.display());
    }
    Ok(path)
}

// ---------- execution ----------

pub struct Exec<'a> {
    /// The window you were in when you spoke (for typing).
    pub target_hwnd: isize,
    /// Shows a short message in the island without stealing focus.
    pub notify: &'a (dyn Fn(String) + Send + Sync),
    /// Same, from a background timer thread.
    pub notify_later: std::sync::Arc<dyn Fn(String) + Send + Sync>,
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn search_url(site: &str, q: &str) -> String {
    let q = url_encode(q);
    match site {
        "youtube" | "yt" => format!("https://www.youtube.com/results?search_query={q}"),
        "amazon" => format!("https://www.amazon.in/s?k={q}"),
        "flipkart" => format!("https://www.flipkart.com/search?q={q}"),
        "github" => format!("https://github.com/search?q={q}"),
        "maps" | "google maps" => format!("https://www.google.com/maps/search/{q}"),
        "wikipedia" | "wiki" => format!("https://en.wikipedia.org/w/index.php?search={q}"),
        "stackoverflow" => format!("https://stackoverflow.com/search?q={q}"),
        _ => format!("https://www.google.com/search?q={q}"),
    }
}

/// Common app names → what to launch.
fn app_target(name: &str) -> String {
    let n = name.trim().to_lowercase();
    let t = match n.as_str() {
        "chrome" | "google chrome" => "chrome",
        "edge" | "microsoft edge" => "msedge",
        "brave" => "brave",
        "firefox" | "mozilla firefox" => "firefox",
        "notepad" => "notepad",
        "calculator" | "calc" => "calc",
        "file explorer" | "explorer" | "files" => "explorer",
        "vs code" | "vscode" | "visual studio code" | "code" => "code",
        "terminal" | "windows terminal" | "cmd" | "powershell" => "wt",
        "excel" => "excel",
        "word" => "winword",
        "powerpoint" | "ppt" => "powerpnt",
        "paint" => "mspaint",
        "settings" => "ms-settings:",
        "whatsapp" => "whatsapp:",
        "telegram" => "tg:",
        "discord" => "discord:",
        "slack" => "slack:",
        "teams" | "ms teams" | "microsoft teams" => "msteams:",
        "outlook" => "outlook",
        "vlc" => "vlc",
        "spotify" => "spotify:",
        "camera" => "microsoft.windows.camera:",
        "snipping tool" | "screenshot" => "ms-screenclip:",
        "clock" => "ms-clock:",
        "store" | "microsoft store" => "ms-windows-store:",
        "task manager" => "taskmgr",
        _ => return n.chars().filter(|c| c.is_alphanumeric() || " ._-:".contains(*c)).collect(),
    };
    t.to_string()
}

fn launch(target: &str) -> Result<()> {
    let mut c = std::process::Command::new("cmd");
    c.args(["/C", "start", "", target]);
    hide_window(&mut c);
    let st = c.status().context("could not start")?;
    if !st.success() {
        bail!("Windows couldn't open '{target}'");
    }
    Ok(())
}

fn open_url(url: &str) -> Result<()> {
    // url.dll handles '&' in URLs correctly (cmd's `start` does not).
    let mut c = std::process::Command::new("rundll32");
    c.args(["url.dll,FileProtocolHandler", url]);
    hide_window(&mut c);
    c.spawn()?;
    Ok(())
}

fn is_browser(target: &str) -> bool {
    matches!(target, "chrome" | "msedge" | "brave" | "firefox")
}

fn open_url_in(browser: &str, url: &str) -> Result<()> {
    let mut c = std::process::Command::new("cmd");
    c.args(["/C", "start", "", browser, url]);
    hide_window(&mut c);
    let st = c.status().context("could not open URL in browser")?;
    if !st.success() {
        bail!("Windows couldn't open '{browser}'");
    }
    Ok(())
}

fn hide_window(_c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

fn no_overwrite(p: &Path) -> Result<()> {
    if p.exists() {
        bail!("{} already exists (Lizi never overwrites)", p.display());
    }
    Ok(())
}

/// Runs the plan step by step. Stops at the first failure.
pub fn execute(steps: &[Step], ex: &Exec) -> Result<String> {
    use crate::platform;
    let mut opened = false;
    let mut focused = false;
    let mut opened_browser: Option<String> = None;
    for (i, step) in steps.iter().enumerate() {
        let n = i + 1;
        let ctx = || format!("step {n} ({})", step.label());
        // Typing after opening something: give the new window time to appear.
        if step.types_into_app() {
            if opened {
                std::thread::sleep(Duration::from_millis(1600));
            } else if !focused {
                platform::focus_window(ex.target_hwnd);
                std::thread::sleep(Duration::from_millis(200));
                focused = true;
            }
        }
        match step {
            Step::OpenApp { name } => {
                let target = app_target(name);
                if is_browser(&target) {
                    opened_browser = Some(target.clone());
                    let next_is_url = matches!(
                        steps.get(i + 1),
                        Some(Step::OpenUrl { .. } | Step::WebSearch { .. })
                    );
                    if !next_is_url {
                        launch(&target).with_context(ctx)?;
                    }
                } else {
                    launch(&target).with_context(ctx)?;
                }
            }
            Step::OpenUrl { url } => {
                if let Some(b) = &opened_browser {
                    open_url_in(b, url).with_context(ctx)?;
                } else {
                    open_url(url).with_context(ctx)?;
                }
            }
            Step::WebSearch { query, site } => {
                let url = search_url(site, query);
                if let Some(b) = &opened_browser {
                    open_url_in(b, &url).with_context(ctx)?;
                } else {
                    open_url(&url).with_context(ctx)?;
                }
            }
            Step::OpenFolder { path } => {
                let p = resolve(path).with_context(ctx)?;
                if !p.exists() {
                    bail!("{}: {} doesn't exist", ctx(), p.display());
                }
                platform::open_file(&p).with_context(ctx)?;
            }
            Step::TypeText { text } => {
                arboard::Clipboard::new()?.set_text(text.clone()).with_context(ctx)?;
                platform::send_ctrl_v();
                std::thread::sleep(Duration::from_millis(120));
            }
            Step::PressKeys { keys } => {
                let (mods, vk) = crate::hotkey::parse_keys(keys).ok_or_else(|| anyhow!("{}: unknown keys '{keys}'", ctx()))?;
                platform::send_combo(mods, vk);
                std::thread::sleep(Duration::from_millis(120));
            }
            Step::CreateFolder { path } => {
                let p = resolve(path).with_context(ctx)?;
                no_overwrite(&p).with_context(ctx)?;
                std::fs::create_dir_all(&p).with_context(ctx)?;
            }
            Step::CreateFile { path, content } => {
                let p = resolve(path).with_context(ctx)?;
                no_overwrite(&p).with_context(ctx)?;
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&p, content).with_context(ctx)?;
            }
            Step::Rename { from, to } => {
                let f = resolve(from).with_context(ctx)?;
                // A bare new name stays in the same folder.
                let t = if to.contains('/') || to.contains('\\') {
                    resolve(to)?
                } else {
                    f.with_file_name(to)
                };
                no_overwrite(&t).with_context(ctx)?;
                std::fs::rename(&f, &t).with_context(ctx)?;
            }
            Step::Move { from, to } => {
                let f = resolve(from).with_context(ctx)?;
                let mut t = resolve(to).with_context(ctx)?;
                if t.is_dir() {
                    t = t.join(f.file_name().unwrap_or_default());
                }
                no_overwrite(&t).with_context(ctx)?;
                std::fs::rename(&f, &t).with_context(ctx)?;
            }
            Step::SaveTable { path, rows } => {
                if rows.is_empty() {
                    bail!("{}: no table found on screen", ctx());
                }
                let dir = resolve(path).with_context(ctx)?;
                crate::actions::save_table_to(rows, &dir).with_context(ctx)?;
            }
            Step::ReplyChat { instruction } => {
                if opened {
                    std::thread::sleep(Duration::from_millis(1600));
                } else {
                    platform::focus_window(ex.target_hwnd);
                    std::thread::sleep(Duration::from_millis(200));
                }
                platform::init_thread();
                let cap = platform::capture_foreground().with_context(ctx)?;
                let ocr = platform::ocr(&cap.bgra, cap.width, cap.height).with_context(ctx)?;
                let text = ocr.text();
                let low_inst = instruction.trim().to_lowercase();
                let generic_reply = low_inst.is_empty()
                    || matches!(
                        low_inst.as_str(),
                        "reply" | "reply to last chat" | "reply to the last chat" | "reply to last message" | "reply to the last message"
                    );
                let req = if generic_reply { None } else { Some(instruction.as_str()) };
                let tctx = crate::tasks::Ctx { request: req, memory: None };
                let (_, action, _) = crate::tasks::reply(&crate::llm::Llm::new(), &ocr, Some(&cap.bgra), cap.width, cap.height, &text, &tctx)
                    .with_context(ctx)?;
                if let crate::types::Action::Reply { text: reply_text } = action {
                    crate::actions::paste_into(cap.hwnd, &reply_text, false).with_context(ctx)?;
                }
            }
            Step::Volume { action, level } => platform::volume(action, *level),
            Step::Media { action } => platform::media(action),
            Step::Brightness { level } => {
                let mut c = std::process::Command::new("powershell");
                c.args([
                    "-NoProfile",
                    "-Command",
                    &format!("(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods).WmiSetBrightness(1,{level})"),
                ]);
                hide_window(&mut c);
                if !c.status()?.success() {
                    bail!("{}: this display doesn't support brightness control", ctx());
                }
            }
            Step::Lock => {
                let mut c = std::process::Command::new("rundll32.exe");
                c.arg("user32.dll,LockWorkStation");
                c.spawn().with_context(ctx)?;
            }
            Step::Timer { minutes, label } => {
                let (secs, label) = ((*minutes * 60.0) as u64, label.clone());
                let notify = ex.notify_later.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(secs));
                    notify(format!("⏰ {label}"));
                });
            }
        }
        if step.opens_something() {
            opened = true;
        }
    }
    let msg = format!("Done: {} step{}", steps.len(), if steps.len() == 1 { "" } else { "s" });
    (ex.notify)(msg.clone());
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_validates() {
        let (sum, steps) = parse_plan(&json!({
            "summary": "Open YouTube and search lofi",
            "steps": [
                {"tool": "web_search", "query": "lofi beats", "site": "youtube"},
                {"tool": "volume", "action": "set", "level": "40"},
                {"tool": "timer", "minutes": 25, "label": "Break"}
            ]
        }))
        .unwrap();
        assert_eq!(sum, "Open YouTube and search lofi");
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].label(), "Search YouTube for \"lofi beats\"");
        assert_eq!(steps[1], Step::Volume { action: "set".into(), level: 40 });
        assert!(parse_plan(&json!({
            "summary": "Open WhatsApp and reply",
            "steps": [{"tool": "open_app", "name": "whatsapp"}, {"tool": "reply_chat", "instruction": "reply to last chat"}]
        })).is_ok());
        assert!(parse_plan(&json!({"steps": [{"tool": "media", "action": "pause"}]})).is_ok());
        assert!(parse_plan(&json!({"steps": [{"tool": "run_shell", "cmd": "rm -rf /"}]})).is_err());
        assert!(parse_plan(&json!({"steps": [{"tool": "open_url", "url": "file:///C:/x"}]})).is_err());
        assert!(parse_plan(&json!({"steps": []})).is_err());
        let many: Vec<_> = (0..7).map(|_| json!({"tool": "lock"})).collect();
        assert!(parse_plan(&json!({"steps": many})).is_err());
    }

    #[test]
    fn paths_stay_home() {
        let dir = std::env::temp_dir().join("drishti-home-test");
        std::fs::create_dir_all(dir.join("Desktop")).unwrap();
        std::env::set_var("USERPROFILE", &dir);
        std::env::set_var("HOME", &dir);
        assert_eq!(resolve("notes.txt").unwrap(), dir.join("Desktop").join("notes.txt"));
        assert_eq!(resolve("Downloads/a b.txt").unwrap(), dir.join("Downloads").join("a b.txt"));
        assert!(resolve("../../etc/passwd").is_err());
        assert!(resolve("/etc/passwd").is_err());
    }

    #[test]
    fn urls() {
        assert_eq!(search_url("youtube", "lofi & chill"), "https://www.youtube.com/results?search_query=lofi+%26+chill");
        assert_eq!(app_target("VS Code"), "code");
        assert_eq!(app_target("rm -rf; calc"), "rm -rf calc"); // shell chars stripped
    }
}
