//! Lizi's colours, taken from the Lizi website: a black island with white ink on a
//! night-sky card, white buttons, one blue for selection, a soft green for "ready".
//! Two variants: "dark" (Night, the default and the website look) and "light" (Day).

use eframe::egui::Color32;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Island glass base colour (alpha comes from settings).
    pub glass: (u8, u8, u8),
    pub text: Color32,
    pub muted: Color32,
    /// Main button fill + its text (white on black in Night, black on white in Day).
    pub primary: Color32,
    pub on_primary: Color32,
    /// Success / "fast" (status green).
    pub green: Color32,
    /// Slow / warning (amber).
    pub amber: Color32,
    /// Error / recording.
    pub red: Color32,
    /// Accent: selection and "working" (the website's selection blue).
    pub blue: Color32,
    /// Text on a coloured chip.
    pub ink: Color32,
    /// Overlay tint for boxes & secondary buttons (white on dark, ink on light).
    tint: (u8, u8, u8),
    /// Dashboard surfaces.
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub field: Color32,
    /// Rust/UI (shadcn) tokens: hairline borders, input borders, secondary surface
    /// (also the tabs-list / muted background) and the hover "accent" surface.
    pub border: Color32,
    pub input: Color32,
    pub secondary: Color32,
    pub accent: Color32,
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

pub const NIGHT: Palette = Palette {
    dark: true,
    glass: (0, 0, 0), // the island is pure black, like the mascot
    text: Color32::from_rgb(243, 244, 246),
    muted: Color32::from_rgb(143, 150, 164),
    primary: Color32::from_rgb(255, 255, 255),
    on_primary: Color32::from_rgb(0, 0, 0),
    green: Color32::from_rgb(48, 217, 118),
    amber: Color32::from_rgb(255, 182, 72),
    red: Color32::from_rgb(255, 107, 107),
    blue: Color32::from_rgb(58, 138, 255),
    ink: Color32::from_rgb(8, 9, 13),
    tint: (243, 244, 246),
    bg: Color32::from_rgb(8, 9, 13), // night-sky card
    side: Color32::from_rgb(13, 14, 19),
    card: Color32::from_rgb(20, 21, 25), // the website's panel
    field: Color32::from_rgb(31, 33, 40),
    border: Color32::from_rgb(38, 40, 47),
    input: Color32::from_rgb(50, 53, 62),
    secondary: Color32::from_rgb(33, 35, 42),
    accent: Color32::from_rgb(38, 40, 48),
};

pub const DAY: Palette = Palette {
    dark: false,
    glass: (255, 255, 255),
    text: Color32::from_rgb(15, 17, 22),
    muted: Color32::from_rgb(96, 104, 120),
    primary: Color32::from_rgb(0, 0, 0),
    on_primary: Color32::from_rgb(255, 255, 255),
    green: Color32::from_rgb(0, 150, 84),
    amber: Color32::from_rgb(196, 116, 0),
    red: Color32::from_rgb(214, 60, 60),
    blue: Color32::from_rgb(10, 108, 255),
    ink: Color32::from_rgb(255, 255, 255),
    tint: (20, 24, 36),
    bg: Color32::from_rgb(244, 246, 250),
    side: Color32::from_rgb(235, 238, 244),
    card: Color32::from_rgb(255, 255, 255),
    field: Color32::from_rgb(229, 233, 240),
    border: Color32::from_rgb(226, 229, 236),
    input: Color32::from_rgb(214, 218, 227),
    secondary: Color32::from_rgb(241, 243, 247),
    accent: Color32::from_rgb(236, 239, 244),
};

/// Current palette from settings (`theme`: "dark" or "light").
pub fn pal() -> Palette {
    if crate::settings::get().theme == "light" { DAY } else { NIGHT }
}
