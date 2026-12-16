//! "Ctrl+Shift+Space" ⇄ Win32 (modifiers, virtual-key). Platform-independent so it's testable.

pub const MOD_ALT: u32 = 0x1;
pub const MOD_CONTROL: u32 = 0x2;
pub const MOD_SHIFT: u32 = 0x4;
pub const MOD_WIN: u32 = 0x8;

fn key_code(k: &str) -> Option<(u32, String)> {
    let l = k.trim().to_lowercase();
    let named = match l.as_str() {
        "space" => Some((0x20, "Space")),
        "enter" | "return" => Some((0x0D, "Enter")),
        "tab" => Some((0x09, "Tab")),
        "`" | "backquote" | "backtick" => Some((0xC0, "`")),
        "," | "comma" => Some((0xBC, ",")),
        "." | "period" => Some((0xBE, ".")),
        "/" | "slash" => Some((0xBF, "/")),
        ";" | "semicolon" => Some((0xBA, ";")),
        "-" | "minus" => Some((0xBD, "-")),
        "=" | "equals" => Some((0xBB, "=")),
        "insert" => Some((0x2D, "Insert")),
        "home" => Some((0x24, "Home")),
        "end" => Some((0x23, "End")),
        "pageup" => Some((0x21, "PageUp")),
        "pagedown" => Some((0x22, "PageDown")),
        "esc" | "escape" => Some((0x1B, "Esc")),
        "backspace" => Some((0x08, "Backspace")),
        "delete" | "del" => Some((0x2E, "Delete")),
        "up" => Some((0x26, "Up")),
        "down" => Some((0x28, "Down")),
        "left" => Some((0x25, "Left")),
        "right" => Some((0x27, "Right")),
        "prtsc" | "printscreen" | "snapshot" => Some((0x2C, "PrintScreen")),
        _ => None,
    };
    if let Some((c, n)) = named {
        return Some((c, n.to_string()));
    }
    let chars: Vec<char> = l.chars().collect();
    if chars.len() == 1 && chars[0].is_ascii_alphanumeric() {
        let c = chars[0].to_ascii_uppercase();
        return Some((c as u32, c.to_string()));
    }
    if let Some(n) = l.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some((0x70 + n - 1, format!("F{n}")));
        }
    }
    None
}

/// Parses a shortcut. Needs at least one modifier and exactly one key.
pub fn parse(s: &str) -> Option<(u32, u32)> {
    normalize_parts(s).map(|(m, k, _)| (m, k))
}

/// Keys for the agent's press_keys tool: like `parse`, but a modifier is optional
/// ("enter", "tab", "ctrl+s").
pub fn parse_keys(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    if !s.contains('+') {
        return key_code(s).map(|(vk, _)| (0, vk));
    }
    parse(s)
}

/// Canonical spelling, e.g. "shift+ctrl+space" → "Ctrl+Shift+Space".
pub fn normalize(s: &str) -> Option<String> {
    normalize_parts(s).map(|(_, _, n)| n)
}

fn normalize_parts(s: &str) -> Option<(u32, u32, String)> {
    let mut mods = 0;
    let mut key = None;
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "alt" => mods |= MOD_ALT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ if key.is_none() => key = Some(key_code(part)?),
            _ => return None, // two keys
        }
    }
    let (vk, name) = key?;
    if mods == 0 {
        return None;
    }
    let mut out = vec![];
    if mods & MOD_CONTROL != 0 {
        out.push("Ctrl");
    }
    if mods & MOD_ALT != 0 {
        out.push("Alt");
    }
    if mods & MOD_SHIFT != 0 {
        out.push("Shift");
    }
    if mods & MOD_WIN != 0 {
        out.push("Win");
    }
    let mut s = out.join("+");
    s.push('+');
    s.push_str(&name);
    Some((mods, vk, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse("Ctrl+Shift+Space"), Some((MOD_CONTROL | MOD_SHIFT, 0x20)));
        assert_eq!(parse("alt+f2"), Some((MOD_ALT, 0x71)));
        assert_eq!(parse("Ctrl+Alt+d"), Some((MOD_CONTROL | MOD_ALT, 'D' as u32)));
        assert_eq!(normalize("shift+ctrl+space").as_deref(), Some("Ctrl+Shift+Space"));
        assert_eq!(parse("Space"), None); // no modifier
        assert_eq!(parse("Ctrl+A+B"), None); // two keys
        assert_eq!(parse("Ctrl+Banana"), None);
        assert_eq!(parse_keys("enter"), Some((0, 0x0D)));
        assert_eq!(parse_keys("ctrl+s"), Some((MOD_CONTROL, 'S' as u32)));
    }
}
