//! Windows implementation, using only built-in OS features:
//! RegisterHotKey, GDI BitBlt capture, Windows.Media.Ocr, SendInput.

use crate::config;
use crate::types::{Captured, HotkeyEvent, OcrLine, OcrOutput, OcrWord};
use std::sync::atomic::{AtomicU32, Ordering};
use anyhow::{anyhow, bail, Result};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, MOD_NOREPEAT, VIRTUAL_KEY, VK_CONTROL, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostThreadMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
    HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, SW_HIDE, SW_RESTORE, SW_SHOWNORMAL, WM_APP, WM_HOTKEY,
};


fn hwnd(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

/// Physical-pixel coordinates everywhere, so captures line up on scaled displays.
pub fn init_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// WinRT (OCR) needs the calling thread initialised.
pub fn init_thread() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn process_name(pid: u32) -> Result<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(h);
        r?;
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        Ok(full.rsplit('\\').next().unwrap_or("").to_lowercase())
    }
}

/// Captures the foreground window (pixels + title + exe name).
pub fn capture_foreground() -> Result<Captured> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            bail!("no foreground window");
        }

        let mut tbuf = [0u16; 512];
        let n = GetWindowTextW(fg, &mut tbuf).max(0) as usize;
        let title = String::from_utf16_lossy(&tbuf[..n]);

        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid as *mut u32));
        let process = process_name(pid).unwrap_or_default();

        // Visible bounds without the invisible resize border.
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(fg, &mut r)?;
        }
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);

        let screen = GetDC(HWND::default());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp);
        let blt = BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY);

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(mem, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);

        blt?;
        if got == 0 {
            bail!("GetDIBits failed");
        }
        for p in px.chunks_exact_mut(4) {
            p[3] = 255;
        }

        Ok(Captured {
            hwnd: fg.0 as isize,
            title,
            process,
            width: w as u32,
            height: h as u32,
            bgra: px,
        })
    }
}

thread_local! {
    static ENGINE: RefCell<Option<OcrEngine>> = const { RefCell::new(None) };
}

fn engine() -> Result<OcrEngine> {
    ENGINE.with(|e| {
        if let Some(en) = e.borrow().as_ref() {
            return Ok(en.clone());
        }
        let en = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
            anyhow!("Windows OCR unavailable: add an English language pack in Settings → Language")
        })?;
        *e.borrow_mut() = Some(en.clone());
        Ok(en)
    })
}

/// Windows built-in OCR. Fully offline.
pub fn ocr(bgra: &[u8], w: u32, h: u32) -> Result<OcrOutput> {
    let engine = engine()?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600);

    // Downscale only if the window is bigger than the OCR engine accepts.
    let (data, w, h, scale) = if w > max || h > max {
        let s = max as f32 / w.max(h) as f32;
        let (nw, nh) = (((w as f32) * s) as u32, ((h as f32) * s) as u32);
        let img = image::RgbaImage::from_raw(w, h, bgra.to_vec())
            .ok_or_else(|| anyhow!("bad image buffer"))?;
        let small = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
        (small.into_raw(), nw, nh, 1.0 / s)
    } else {
        (bgra.to_vec(), w, h, 1.0)
    };

    let writer = DataWriter::new()?;
    writer.WriteBytes(&data)?;
    let buffer = writer.DetachBuffer()?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Premultiplied,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;

    let mut out = OcrOutput::default();
    for line in result.Lines()? {
        let mut words = vec![];
        for wd in line.Words()? {
            let r = wd.BoundingRect()?;
            words.push(OcrWord {
                text: wd.Text()?.to_string_lossy(),
                x: r.X * scale,
                y: r.Y * scale,
                w: r.Width * scale,
                h: r.Height * scale,
            });
        }
        out.lines.push(OcrLine { text: line.Text()?.to_string_lossy(), words });
    }
    Ok(out)
}

static HOTKEY_THREAD: AtomicU32 = AtomicU32::new(0);
const WM_VOICE_STOP: u32 = WM_APP + 1;
const WM_RELOAD_HOTKEYS: u32 = WM_APP + 2;

/// (Re)registers both shortcuts from settings. Returns problems, if any.
fn register_hotkeys() -> Vec<String> {
    let s = crate::settings::get();
    let mut errs = vec![];
    for (id, combo) in [(1, s.act_hotkey), (2, s.voice_hotkey)] {
        unsafe {
            let _ = UnregisterHotKey(HWND::default(), id);
        }
        if id == 2 && !s.voice_enabled {
            continue; // voice switched off in the Dashboard
        }
        let Some((mods, vk)) = crate::hotkey::parse(&combo) else {
            errs.push(format!("invalid shortcut '{combo}'"));
            continue;
        };
        let r = unsafe {
            RegisterHotKey(HWND::default(), id, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, vk)
        };
        if let Err(e) = r {
            errs.push(format!("{combo} is used by another app ({e})"));
        }
    }
    errs
}

/// True if the shortcut is free right now (used by the Dashboard before saving).
pub fn hotkey_available(combo: &str) -> bool {
    let Some((mods, vk)) = crate::hotkey::parse(combo) else { return false };
    unsafe {
        let ok = RegisterHotKey(HWND::default(), 0xBEEF, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, vk).is_ok();
        if ok {
            let _ = UnregisterHotKey(HWND::default(), 0xBEEF);
        }
        ok
    }
}

/// Blocks forever. Act / Voice shortcuts → events; `post_voice_stop()` → VoiceStop;
/// `post_reload_hotkeys()` → re-register from settings.
pub fn hotkey_loop(mut on_event: impl FnMut(HotkeyEvent)) -> Result<()> {
    unsafe {
        HOTKEY_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
    }
    let errs = register_hotkeys();
    if !errs.is_empty() {
        eprintln!("hotkeys: {}", errs.join("; "));
        if errs.len() == 2 {
            bail!("could not register shortcuts: {}. Change them in the Dashboard.", errs.join("; "));
        }
    }
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            match msg.message {
                WM_HOTKEY if msg.wParam.0 == 1 => on_event(HotkeyEvent::Act),
                WM_HOTKEY if msg.wParam.0 == 2 => on_event(HotkeyEvent::Voice),
                WM_VOICE_STOP => on_event(HotkeyEvent::VoiceStop),
                WM_RELOAD_HOTKEYS => {
                    let errs = register_hotkeys();
                    if !errs.is_empty() {
                        eprintln!("hotkeys: {}", errs.join("; "));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn post_to_hotkey_thread(msg: u32) {
    let tid = HOTKEY_THREAD.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Asks the hotkey thread to stop recording (used by the silence detector).
pub fn post_voice_stop() {
    post_to_hotkey_thread(WM_VOICE_STOP);
}

/// Asks the hotkey thread to re-register shortcuts after settings change.
pub fn post_reload_hotkeys() {
    post_to_hotkey_thread(WM_RELOAD_HOTKEYS);
}

/// Opens the Dashboard (a second window of this exe), or focuses it if open.
pub fn open_dashboard() {
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), &HSTRING::from(config::DASHBOARD_TITLE)) {
            if !h.0.is_null() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--dashboard").spawn();
    }
}

fn find_own() -> Option<HWND> {
    unsafe {
        FindWindowW(PCWSTR::null(), &HSTRING::from(config::WINDOW_TITLE))
            .ok()
            .filter(|h| !h.0.is_null())
    }
}

pub fn own_hwnd() -> Option<isize> {
    find_own().map(|h| h.0 as isize)
}

/// Current mouse cursor position in physical screen pixels.
pub fn cursor_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok()?;
        Some((p.x, p.y))
    }
}

/// Current popup window top-left in physical screen pixels.
pub fn window_pos() -> Option<(i32, i32)> {
    let h = find_own()?;
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some((r.left, r.top))
    }
}

/// Moves the popup window to physical screen pixels (x, y) without stealing focus.
pub fn move_popup(x: i32, y: i32) {
    let Some(h) = find_own() else { return };
    unsafe {
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Shows the island at the top-centre of the monitor the mouse is on. It is always
/// re-placed: Windows creates the hidden window at a "random" default spot, and if it
/// was already visible from there the old code kept that spot.
pub fn show_popup() {
    let Some(h) = find_own() else { return };
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mut wr = RECT::default();
        let _ = GetWindowRect(h, &mut wr);
        let ww = wr.right - wr.left;

        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (p.x - ww / 2, 0);
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            x = wa.left + (wa.right - wa.left - ww) / 2;
            y = wa.top;
        }
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
    }
}

/// Shows the island (top-centre) WITHOUT taking focus: for notices and timers,
/// so it never interrupts what you're typing.
pub fn show_popup_quiet() {
    let Some(h) = find_own() else { return };
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mut wr = RECT::default();
        let _ = GetWindowRect(h, &mut wr);
        let ww = wr.right - wr.left;
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (p.x - ww / 2, 0);
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            x = wa.left + (wa.right - wa.left - ww) / 2;
            y = wa.top;
        }
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

/// Docks the island window as a tall panel on the right edge of the monitor under
/// the mouse (size in logical px; height capped to the work area). Takes focus so
/// Esc closes it.
pub fn dock_right(w: f32, h: f32, ppp: f32) -> bool {
    let Some(hw) = find_own() else { return false };
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let wa = mi.rcWork;
        let margin = (12.0 * ppp) as i32;
        let pw = (w * ppp) as i32;
        let ph = ((h * ppp) as i32).min(wa.bottom - wa.top - 2 * margin);
        let (x, y) = (wa.right - pw - margin, wa.top + margin);
        let _ = SetWindowPos(hw, HWND_TOPMOST, x, y, pw, ph, SWP_SHOWWINDOW);
        let _ = ShowWindow(hw, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hw);
    }
    true
}

/// Sets the island window's size (logical px) without moving or showing it.
pub fn resize_popup(w: f32, h: f32, ppp: f32) {
    if let Some(hw) = find_own() {
        unsafe {
            let _ = SetWindowPos(hw, HWND_TOPMOST, 0, 0, (w * ppp) as i32, (h * ppp) as i32, SWP_NOMOVE | SWP_NOACTIVATE);
        }
    }
}

pub fn popup_visible() -> bool {
    find_own().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
}

pub fn hide_popup() {
    if let Some(h) = find_own() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

pub fn focus_window(v: isize) {
    let h = hwnd(v);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn send_ctrl_v() {
    let v = VIRTUAL_KEY(0x56);
    let inputs = [key(VK_CONTROL, false), key(v, false), key(v, true), key(VK_CONTROL, true)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Presses a key with modifiers (hotkey::MOD_* bits), e.g. Ctrl+S.
pub fn send_combo(mods: u32, vk: u32) {
    use crate::hotkey::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};
    let mod_keys: Vec<VIRTUAL_KEY> = [
        (MOD_CONTROL, VK_CONTROL),
        (MOD_SHIFT, VIRTUAL_KEY(0x10)),
        (MOD_ALT, VIRTUAL_KEY(0x12)),
        (MOD_WIN, VIRTUAL_KEY(0x5B)),
    ]
    .iter()
    .filter(|(m, _)| mods & m != 0)
    .map(|(_, k)| *k)
    .collect();
    let mut inputs: Vec<INPUT> = mod_keys.iter().map(|k| key(*k, false)).collect();
    inputs.push(key(VIRTUAL_KEY(vk as u16), false));
    inputs.push(key(VIRTUAL_KEY(vk as u16), true));
    inputs.extend(mod_keys.iter().rev().map(|k| key(*k, true)));
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Volume via the media keys (each press ≈ 2%). "set" = to 0 then up.
pub fn volume(action: &str, level: u32) {
    const UP: u16 = 0xAF;
    const DOWN: u16 = 0xAE;
    const MUTE: u16 = 0xAD;
    let press = |vk: u16, times: u32| {
        for _ in 0..times {
            let inputs = [key(VIRTUAL_KEY(vk), false), key(VIRTUAL_KEY(vk), true)];
            unsafe {
                SendInput(&inputs, size_of::<INPUT>() as i32);
            }
        }
    };
    match action {
        "mute" => press(MUTE, 1),
        "up" => press(UP, (level / 2).max(1)),
        "down" => press(DOWN, (level / 2).max(1)),
        _ => {
            press(DOWN, 50);
            press(UP, level / 2);
        }
    }
}

/// Media playback via Windows media keys (play_pause, next, prev, stop).
pub fn media(action: &str) {
    let vk: u16 = match action {
        "next" => 0xB0,
        "prev" | "previous" => 0xB1,
        "stop" => 0xB2,
        _ => 0xB3, // play_pause
    };
    let inputs = [key(VIRTUAL_KEY(vk), false), key(VIRTUAL_KEY(vk), true)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

pub fn send_enter() {
    let inputs = [key(VK_RETURN, false), key(VK_RETURN, true)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}


pub fn open_file(path: &std::path::Path) -> Result<()> {
    std::process::Command::new("explorer").arg(path).spawn()?;
    Ok(())
}
