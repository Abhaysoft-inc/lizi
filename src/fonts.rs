//! Windows fonts for the island and Dashboard: Segoe UI for text, Consolas for code,
//! plus Nirmala UI as a fallback so Hindi / Devanagari (and other Indian scripts) render.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// First file that exists wins. `LIZI_FONT_DIR` overrides the folder (handy for testing).
fn read_any(names: &[&str]) -> Option<Vec<u8>> {
    let dir = std::env::var("LIZI_FONT_DIR").unwrap_or_else(|_| "C:\\Windows\\Fonts".into());
    names.iter().find_map(|n| std::fs::read(std::path::Path::new(&dir).join(n)).ok())
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, files: &[&str], family: FontFamily, primary: bool| {
        if let Some(bytes) = read_any(files) {
            fonts.font_data.insert(name.into(), FontData::from_owned(bytes)); // .ttc → face 0
            let list = fonts.families.entry(family).or_default();
            if primary {
                list.insert(0, name.into());
            } else {
                list.push(name.into());
            }
        }
    };
    add("segoe", &["segoeui.ttf"], FontFamily::Proportional, true);
    add("consolas", &["consola.ttf"], FontFamily::Monospace, true);
    // Devanagari, Bengali, Tamil, Telugu, Gujarati… (Windows 11: .ttc, Windows 10: .ttf)
    add("nirmala", &["Nirmala.ttc", "Nirmala.ttf", "NirmalaUI.ttf"], FontFamily::Proportional, false);
    add("nirmala_mono", &["Nirmala.ttc", "Nirmala.ttf", "NirmalaUI.ttf"], FontFamily::Monospace, false);
    ctx.set_fonts(fonts);
}
