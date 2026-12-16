//! Lizi's colours, taken from the app icon: peach tile, cream fur, pink headphones,
//! sage-green sweater, teal ear cups, orange tabby, warm brown outlines.
//! Two variants: "dark" (cozy cocoa glass, default) and "light" (peach, like the icon).

use eframe::egui::Color32;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Island glass base colour (alpha comes from settings).
    pub glass: (u8, u8, u8),
    pub text: Color32,
    pub muted: Color32,
    /// Main button fill + its text.
    pub primary: Color32,
    pub on_primary: Color32,
    /// Success / "fast" (sage green).
    pub green: Color32,
    /// Slow / warning (warm orange).
    pub amber: Color32,
    /// Error / listening (headphone pink-red).
    pub red: Color32,
    /// Accent (teal ear cups).
    pub blue: Color32,
    /// Text on a coloured chip.
    pub ink: Color32,
    /// Overlay tint for boxes & secondary buttons (white on dark, brown on light).
    tint: (u8, u8, u8),
    /// Dashboard surfaces.
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub field: Color32,
}

impl Palette {
    /// Translucent overlay: secondary buttons, text boxes, chips.
    pub fn frost(&self, a: u8) -> Color32 {
        let a = if self.dark { a } else { (a as u32 * 6 / 5).min(255) as u8 };
        Color32::from_rgba_unmultiplied(self.tint.0, self.tint.1, self.tint.2, a)
    }
    pub fn glass(&self, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(self.glass.0, self.glass.1, self.glass.2, alpha)
    }
}

pub const COZY_DARK: Palette = Palette {
    dark: true,
    glass: (46, 31, 27), // cocoa
    text: Color32::from_rgb(253, 242, 230), // cream fur
    muted: Color32::from_rgb(214, 182, 164),
    primary: Color32::from_rgb(248, 196, 168), // peach tile
    on_primary: Color32::from_rgb(70, 40, 30),
    green: Color32::from_rgb(156, 204, 150), // sage sweater
    amber: Color32::from_rgb(242, 168, 92), // tabby orange
    red: Color32::from_rgb(240, 120, 140), // pink headphones
    blue: Color32::from_rgb(120, 196, 190), // teal ear cups
    ink: Color32::from_rgb(52, 32, 26),
    tint: (255, 240, 228),
    bg: Color32::from_rgb(33, 23, 21),
    side: Color32::from_rgb(42, 29, 26),
    card: Color32::from_rgb(54, 38, 34),
    field: Color32::from_rgb(64, 46, 41),
};

pub const COZY_LIGHT: Palette = Palette {
    dark: false,
    glass: (253, 236, 224), // light peach
    text: Color32::from_rgb(78, 46, 34), // brown outline
    muted: Color32::from_rgb(146, 104, 86),
    primary: Color32::from_rgb(112, 160, 118), // sage sweater
    on_primary: Color32::from_rgb(255, 250, 242),
    green: Color32::from_rgb(92, 150, 98),
    amber: Color32::from_rgb(214, 128, 52),
    red: Color32::from_rgb(214, 88, 112),
    blue: Color32::from_rgb(62, 150, 146),
    ink: Color32::from_rgb(255, 250, 242),
    tint: (120, 70, 50),
    bg: Color32::from_rgb(253, 246, 238),
    side: Color32::from_rgb(250, 228, 212),
    card: Color32::from_rgb(255, 252, 248),
    field: Color32::from_rgb(248, 236, 226),
};

/// Current palette from settings (`theme`: "dark" or "light").
pub fn pal() -> Palette {
    if crate::settings::get().theme == "light" { COZY_LIGHT } else { COZY_DARK }
}
