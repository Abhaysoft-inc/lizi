use crate::types::{Captured, HotkeyEvent, OcrOutput};
use anyhow::{bail, Result};

pub fn init_dpi() {}
pub fn init_thread() {}
pub fn capture_foreground() -> Result<Captured> {
    bail!("screen capture is only implemented on Windows")
}
pub fn ocr(_bgra: &[u8], _w: u32, _h: u32) -> Result<OcrOutput> {
    bail!("OCR is only implemented on Windows")
}
pub fn hotkey_loop(_on_event: impl FnMut(HotkeyEvent)) -> Result<()> {
    bail!("global hotkey is only implemented on Windows")
}
pub fn post_voice_stop() {}
pub fn post_reload_hotkeys() {}
pub fn hotkey_available(combo: &str) -> bool {
    crate::hotkey::parse(combo).is_some()
}
pub fn open_dashboard() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--dashboard").spawn();
    }
}
pub fn own_hwnd() -> Option<isize> {
    None
}
pub fn cursor_pos() -> Option<(i32, i32)> {
    None
}
pub fn window_pos() -> Option<(i32, i32)> {
    None
}
pub fn move_popup(_x: i32, _y: i32) {}
pub fn show_popup() {}
pub fn hide_popup() {}
pub fn show_popup_quiet() {}
pub fn dock_right(_w: f32, _h: f32, _ppp: f32) -> bool {
    false
}
pub fn resize_popup(_w: f32, _h: f32, _ppp: f32) {}
pub fn popup_visible() -> bool {
    false
}
pub fn send_combo(_mods: u32, _vk: u32) {}
pub fn volume(_action: &str, _level: u32) {}
pub fn focus_window(_hwnd: isize) {}
pub fn send_ctrl_v() {}
pub fn send_enter() {}
pub fn media(_action: &str) {}
pub fn open_file(_path: &std::path::Path) -> Result<()> {
    bail!("only implemented on Windows")
}
