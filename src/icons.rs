//! Lizi's icon (the website's black island with two glowing eyes), embedded in the
//! exe (no files needed at runtime).
//! - `assets/lizi_256.png`: the full rounded-square icon (window / taskbar)
//! - `assets/lizi_face_128.png`: round face (tray icon and island avatar,
//!   readable even at 16 px)

use eframe::egui;

static FULL: &[u8] = include_bytes!("../assets/lizi_256.png");
static FACE: &[u8] = include_bytes!("../assets/lizi_face_128.png");

fn decode(bytes: &[u8], size: u32) -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("embedded icon is a valid PNG")
        .to_rgba8();
    let img = if img.width() != size {
        image::imageops::resize(&img, size, size, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

/// Full app icon as RGBA (for the window / taskbar).
pub fn app_icon(size: u32) -> egui::IconData {
    let (rgba, width, height) = decode(FULL, size);
    egui::IconData { rgba, width, height }
}

/// Round face icon as RGBA (tray).
pub fn face_rgba(size: u32) -> Vec<u8> {
    decode(FACE, size).0
}

/// Full logo as an egui texture (setup wizard).
pub fn logo_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let (rgba, w, h) = decode(FULL, 256);
    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    ctx.load_texture("lizi-logo", img, egui::TextureOptions::LINEAR)
}

/// Face as an egui texture (island + Dashboard avatar).
pub fn face_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let (rgba, w, h) = decode(FACE, 128);
    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    ctx.load_texture("lizi-face", img, egui::TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_decode() {
        let px = super::face_rgba(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(px[3], 0); // round: corner transparent
        assert_eq!(px[((16 * 32 + 16) * 4 + 3) as usize], 255); // centre opaque
        let full = super::app_icon(64);
        assert_eq!(full.rgba.len(), 64 * 64 * 4);
    }
}
