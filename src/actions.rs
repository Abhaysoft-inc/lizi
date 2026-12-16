//! Side effects. Only ever called from an Approve click in the popup.

use crate::platform;
use crate::table;
use anyhow::Result;
use std::thread::sleep;
use std::time::Duration;

fn clipboard_set(text: &str) -> Result<()> {
    arboard::Clipboard::new()?.set_text(text.to_string())?;
    Ok(())
}

/// Paste into the original window. `press_enter` = run it (terminal only).
pub fn paste_into(target: isize, text: &str, press_enter: bool) -> Result<()> {
    clipboard_set(text)?;
    platform::hide_popup();
    platform::focus_window(target);
    sleep(Duration::from_millis(150)); // let focus settle
    platform::send_ctrl_v();
    if press_enter {
        sleep(Duration::from_millis(60));
        platform::send_enter();
    }
    Ok(())
}

pub fn copy(text: &str) -> Result<()> {
    clipboard_set(text)
}

/// Fills sequential form inputs by pasting each non-empty value and pressing Tab (never submits).
pub fn autofill_form(target: isize, values: &[String]) -> Result<()> {
    let prev = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok());
    platform::hide_popup();
    platform::focus_window(target);
    sleep(Duration::from_millis(200));
    let mut pasted_any = false;
    for (i, val) in values.iter().enumerate() {
        if i > 0 {
            platform::send_combo(0, 0x09); // Tab to next field
            sleep(Duration::from_millis(80));
        }
        let v = val.trim();
        if !v.is_empty() {
            clipboard_set(v)?;
            platform::send_ctrl_v();
            sleep(Duration::from_millis(100));
            pasted_any = true;
        }
    }
    if !pasted_any {
        anyhow::bail!("all form fields are empty — fill at least one value first");
    }
    if let Some(old) = prev {
        let _ = clipboard_set(&old);
    }
    Ok(())
}

/// Saves a Markdown note (e.g., PDF summary) to Documents\Lizi Notes and opens it.
pub fn save_note(title: &str, content: &str) -> Result<std::path::PathBuf> {
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."));
    let dir = base.join("Documents").join("Lizi Notes");
    std::fs::create_dir_all(&dir)?;
    let slug: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(40)
        .collect();
    let slug = slug.trim_matches('_');
    let slug = if slug.is_empty() { "note" } else { slug };
    let path = dir.join(format!(
        "{slug}_{}.md",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    ));
    let body = format!("# {title}\n\n{content}\n");
    std::fs::write(&path, body)?;
    platform::open_file(&path)?;
    Ok(path)
}



/// Writes rows to Downloads\lizi_table_<time>.xlsx and opens it.
pub fn save_table(rows: &[Vec<String>]) -> Result<std::path::PathBuf> {
    save_table_to(rows, &platform::downloads_dir())
}

/// Writes rows to <dir>\lizi_table_<time>.xlsx and opens it.
pub fn save_table_to(rows: &[Vec<String>], dir: &std::path::Path) -> Result<std::path::PathBuf> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let bold = Format::new().set_bold();
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (r, c) = (r as u32, c as u16);
            if r == 0 {
                ws.write_string_with_format(r, c, cell, &bold)?;
            } else if let Some(n) = table::as_number(cell) {
                ws.write_number(r, c, n)?;
            } else {
                ws.write_string(r, c, cell)?;
            }
        }
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!(
        "lizi_table_{}.xlsx",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    ));
    wb.save(&path)?;
    platform::open_file(&path)?;
    Ok(path)
}
