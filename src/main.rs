// No console window in release builds.
#![cfg_attr(not(windows), allow(dead_code))] // stubs on non-Windows leave some code unused
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod agent;
mod audio;
mod chat;
mod claude;
mod config;
mod dashboard;
mod demo;
mod fonts;
mod hotkey;
mod icons;
mod kit;
mod llm;
mod memory;
mod metrics;
mod onboarding;
mod pipeline;
mod platform;
mod profile;
mod prompts;
mod router;
mod safety;
mod settings;
mod stt;
mod table;
mod tasks;
mod theme;
mod tray;
mod types;
mod ui;

use eframe::egui;
use std::sync::Arc;
use types::{Phase, Shared};

fn main() -> eframe::Result<()> {
    platform::init_dpi();
    settings::migrate_old_data(); // keep settings + memory from the "Drishti" days

    // `lizi.exe --dashboard`: the settings / stats window (opened from the tray).
    if std::env::args().any(|a| a == "--dashboard") {
        return dashboard::run();
    }
    // `lizi.exe --onboarding`: the setup wizard.
    if std::env::args().any(|a| a == "--onboarding") {
        return onboarding::run();
    }
    // Only one tray app at a time: a second launch just opens the Dashboard.
    if platform::own_hwnd().is_some() {
        platform::open_dashboard();
        return Ok(());
    }
    // First run: show the setup wizard (its own window/process) and wait for it.
    let first_run = !settings::get().onboarded && std::env::var("LIZI_DEMO").is_err();
    if first_run {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--onboarding").status();
        }
        settings::reload();
    }

    // Local speech-to-text server, if a `whisper` folder is set up (see README → Voice).
    if !settings::get().voice_enabled {
        // Voice off: don't start whisper-server.
    } else if let Some(status) = stt::start_server_if_available() {
        eprintln!("{status}");
    }

    let shared = Arc::new(Shared::default());
    let llm = Arc::new(llm::Llm::new());

    // Load models into VRAM now so the first hotkey press is fast.
    {
        let llm = llm.clone();
        std::thread::spawn(move || {
            let (text, code) = (config::text_model(), config::code_model());
            if let Err(e) = llm.warm_up(&text) {
                eprintln!("warm-up failed for {text}: {e:#}");
            }
            if code != text {
                let _ = llm.warm_up(&code);
            }
            memory::warm_up(); // loads the small embedding model + opens memory.db
        });
    }

    let options = eframe::NativeOptions {
        // Borderless, transparent, always on top, not in the taskbar (tray only).
        viewport: egui::ViewportBuilder::default()
            .with_title(config::WINDOW_TITLE)
            .with_inner_size([680.0, 480.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_visible(false),
        ..Default::default()
    };

    eframe::run_native(
        config::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let (s, l) = (shared.clone(), llm.clone());
            let demo = std::env::var("LIZI_DEMO").ok().and_then(|k| demo::phase(&k));
            // Hotkey thread: owns the Win32 message loop and runs the pipeline.
            if demo.is_none() {
                std::thread::spawn(move || {
                    platform::init_thread();
                    let mut ctl = pipeline::Controller::new(s.clone(), l, ctx.clone());
                    let res = platform::hotkey_loop(|ev| ctl.on_event(ev));
                    if let Err(e) = res {
                        s.set(Phase::Error(format!("{e:#}")));
                        platform::show_popup();
                        ctx.request_repaint();
                    }
                });
            }
            // Apply Dashboard changes live: watch settings.json.
            {
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    let mut last = settings::modified();
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(700));
                        let now = settings::modified();
                        if now != last {
                            last = now;
                            settings::reload();
                            platform::post_reload_hotkeys();
                            if settings::get().memory_enabled {
                                std::thread::spawn(|| memory::warm_up());
                            }
                            ctx.request_repaint();
                        }
                    }
                });
            }

            // Tray icon lives on this (UI) thread, whose event loop pumps its messages.
            let tray = tray::create(shared.clone(), cc.egui_ctx.clone());

            // Show the "ready" pill at launch, at the top of the screen.
            shared.set(demo.unwrap_or_else(|| {
                // Right after setup, stay a little longer so it's easy to spot.
                let secs = if first_run { 7 } else { 4 };
                Phase::Banner(std::time::Instant::now() + std::time::Duration::from_secs(secs))
            }));
            {
                // The window may not exist for a moment after start (slow GPU init),
                // so keep trying until it does, then show it top-centre.
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        ctx.request_repaint();
                        if platform::own_hwnd().is_some() {
                            std::thread::sleep(std::time::Duration::from_millis(150));
                            platform::show_popup();
                            ctx.request_repaint();
                            return;
                        }
                    }
                });
            }
            Ok(Box::new(ui::App::new(shared, &cc.egui_ctx, tray)))
        }),
    )
}
