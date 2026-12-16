//! Notification-area icon (the "show hidden icons" tray), like Ollama's.
//! Left click: show the island. Right click: menu with Show / Quit.

use crate::platform;
use crate::types::{Phase, Shared};
use eframe::egui;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
pub struct Tray {
    _icon: tray_icon::TrayIcon,
}

#[cfg(not(windows))]
pub struct Tray;

fn show_banner(shared: &Shared, ctx: &egui::Context) {
    shared.set(Phase::Banner(Instant::now() + Duration::from_secs(4)));
    platform::show_popup();
    ctx.request_repaint();
}

/// A 32×32 "eye" icon drawn in code (purple-blue disc, white iris, dark pupil).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    let r_out = size as f32 * 0.48;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 - c, y as f32 - c);
            let d = (dx * dx + dy * dy).sqrt();
            let cover = |r: f32| (r - d + 0.5).clamp(0.0, 1.0); // anti-aliased edge
            let t = y as f32 / size as f32;
            // Background disc: vertical gradient.
            let (mut r, mut g, mut b) = (120.0 - 40.0 * t, 90.0 + 30.0 * t, 255.0);
            let mut a = cover(r_out);
            // White iris ring.
            let iris = cover(size as f32 * 0.26);
            r = r + (255.0 - r) * iris;
            g = g + (255.0 - g) * iris;
            b = b + (255.0 - b) * iris;
            // Dark pupil.
            let pupil = cover(size as f32 * 0.13);
            r *= 1.0 - pupil * 0.9;
            g *= 1.0 - pupil * 0.9;
            b *= 1.0 - pupil * 0.8;
            a = a.max(0.0);
            let i = ((y * size + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[r as u8, g as u8, b as u8, (a * 255.0) as u8]);
        }
    }
    px
}

#[cfg(windows)]
pub fn create(shared: Arc<Shared>, ctx: egui::Context) -> Option<Tray> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let dash = MenuItem::new("Dashboard && settings…", true, None);
    let show = MenuItem::new("Show Drishti", true, None);
    let quit = MenuItem::new("Quit Drishti", true, None);
    let menu = Menu::new();
    menu.append_items(&[&dash, &show, &PredefinedMenuItem::separator(), &quit]).ok()?;

    let icon = Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(format!("Drishti: press {}", crate::config::act_hotkey()))
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;

    let (show_id, quit_id, dash_id) = (show.id().clone(), quit.id().clone(), dash.id().clone());
    {
        let (shared, ctx) = (shared.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == quit_id {
                crate::stt::stop_server();
                std::process::exit(0);
            } else if e.id == show_id {
                show_banner(&shared, &ctx);
            } else if e.id == dash_id {
                platform::open_dashboard();
            }
        }));
    }
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        match e {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                show_banner(&shared, &ctx)
            }
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => platform::open_dashboard(),
            _ => {}
        }
    }));

    Some(Tray { _icon: tray })
}

#[cfg(not(windows))]
pub fn create(_shared: Arc<Shared>, _ctx: egui::Context) -> Option<Tray> {
    let _ = show_banner;
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_has_pixels() {
        let px = super::icon_rgba(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0); // corner is transparent
        let centre = ((16 * 32 + 16) * 4 + 3) as usize;
        assert_eq!(px[centre], 255);
    }
}
