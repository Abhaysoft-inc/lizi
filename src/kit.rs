//! Lizi's component kit: egui versions of Rust/UI (rust-ui.com, shadcn-style)
//! components, drawn to the same specs: Button (default / secondary / outline /
//! ghost / destructive; sm / default / lg), Card, Switch, Tabs, Badge, Kbd, and
//! the egui visuals for inputs and selects. Colours come from `theme::pal()`.

use crate::theme::pal;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Rect, Response, RichText, Rounding, Sense, Shadow, Stroke, Ui};

/// rounded-md / rounded-lg / rounded-xl (Rust/UI radius scale).
pub const R_MD: f32 = 8.0;
pub const R_LG: f32 = 10.0;
pub const R_XL: f32 = 14.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Variant {
    Default,
    Secondary,
    Outline,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Size {
    Sm,
    Md,
    Lg,
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Button: `h-8/9/10 px-3/4/6 rounded-md text-sm font-medium`, hover per variant,
/// `active:scale-[0.98]`, disabled at 50% opacity.
pub fn button_ex(ui: &mut Ui, text: &str, variant: Variant, size: Size, enabled: bool) -> Response {
    let (h, px) = match size {
        Size::Sm => (32.0, 12.0),
        Size::Md => (36.0, 16.0),
        Size::Lg => (40.0, 24.0),
    };
    let p = pal();
    let font = FontId::proportional(14.0);
    let fg = match variant {
        Variant::Default => p.on_primary,
        Variant::Destructive => Color32::WHITE,
        _ => p.text,
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let size_v = vec2(galley.size().x + px * 2.0, h);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size_v, sense);
    if ui.is_rect_visible(rect) {
        let hov = enabled && resp.hovered();
        let press = enabled && resp.is_pointer_button_down_on();
        let (fill, stroke) = match variant {
            Variant::Default => (if hov { mix(p.primary, p.bg, 0.10) } else { p.primary }, Stroke::NONE),
            Variant::Secondary => (if hov { mix(p.secondary, p.text, 0.06) } else { p.secondary }, Stroke::NONE),
            Variant::Outline => (if hov { p.accent } else if p.dark { p.input.gamma_multiply(0.3) } else { p.bg }, Stroke::new(1.0_f32, p.input)),
            Variant::Ghost => (if hov { p.accent } else { Color32::TRANSPARENT }, Stroke::NONE),
            Variant::Destructive => (if hov { mix(p.red, p.bg, 0.10) } else { p.red }, Stroke::NONE),
        };
        let r = if press { rect.shrink(0.5) } else { rect }; // active:scale-[0.98]
        let mut fill = fill;
        let mut fg = fg;
        if !enabled {
            fill = fill.gamma_multiply(0.5);
            fg = fg.gamma_multiply(0.5);
        }
        let painter = ui.painter();
        if matches!(variant, Variant::Default | Variant::Secondary | Variant::Outline | Variant::Destructive) {
            // shadow-xs
            painter.rect_filled(r.translate(vec2(0.0, 1.0)), R_MD, Color32::from_black_alpha(if p.dark { 40 } else { 14 }));
        }
        painter.rect(r, R_MD, fill, stroke);
        let top = top_for_centre(&galley, 14.0, r.center().y);
        painter.galley(pos2(r.center().x - galley.size().x / 2.0, top), galley, fg);
        if resp.has_focus() {
            painter.rect_stroke(r.expand(2.0), R_MD + 2.0, Stroke::new(2.0_f32, p.blue.gamma_multiply(0.5))); // focus ring
        }
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn button(ui: &mut Ui, text: &str, variant: Variant) -> bool {
    button_ex(ui, text, variant, Size::Md, true).clicked()
}

/// Button with a keyboard hint inside, e.g. "Paste reply  [Tab]".
pub fn button_kbd(ui: &mut Ui, text: &str, key: &str, variant: Variant, enabled: bool) -> bool {
    let p = pal();
    let font = FontId::proportional(14.0);
    let kfont = FontId::monospace(11.0);
    let fg = if variant == Variant::Default { p.on_primary } else { p.text };
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let kg = ui.painter().layout_no_wrap(key.to_owned(), kfont, fg.gamma_multiply(0.75));
    let kw = kg.size().x + 10.0;
    let w = 14.0 + g.size().x + 8.0 + kw + 10.0;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), sense);
    let hov = enabled && resp.hovered();
    let (fill, stroke) = match variant {
        Variant::Default => (if hov { mix(p.primary, p.bg, 0.10) } else { p.primary }, Stroke::NONE),
        Variant::Outline => (if hov { p.accent } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, p.input)),
        _ => (if hov { p.accent } else { p.secondary }, Stroke::NONE),
    };
    let alpha = if enabled { 1.0 } else { 0.5 };
    let painter = ui.painter();
    painter.rect(rect, R_MD, fill.gamma_multiply(alpha), stroke);
    // Centre text by its glyphs, not its line box: fonts like Segoe UI carry extra
    // leading, which made the label sit lower than the key cap.
    let cy = rect.center().y;
    painter.galley(pos2(rect.left() + 14.0, top_for_centre(&g, 14.0, cy)), g.clone(), fg.gamma_multiply(alpha));
    // <Kbd>: small bordered key cap, centred on the same line
    let kr = Rect::from_min_size(pos2(rect.left() + 14.0 + g.size().x + 8.0, cy - 9.5), vec2(kw, 19.0));
    painter.rect(kr, 4.0, fg.gamma_multiply(0.12 * alpha), Stroke::new(1.0_f32, fg.gamma_multiply(0.25 * alpha)));
    let kx = kr.center().x - kg.size().x / 2.0;
    painter.galley(pos2(kx, top_for_centre(&kg, 11.0, cy)), kg, fg.gamma_multiply(0.8 * alpha));
    let clicked = resp.clicked();
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    clicked
}

/// Galley top y that puts the text's visual middle (half the cap height above the
/// baseline) at `centre_y`, whatever leading the font has.
pub fn top_for_centre(g: &egui::Galley, size: f32, centre_y: f32) -> f32 {
    let baseline = g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y * 0.78, |gl| gl.pos.y);
    centre_y + size * 0.36 - baseline
}

/// Standalone key cap (Rust/UI `Kbd`): small bordered monospace label.
pub fn kbd(ui: &mut Ui, key: &str) -> Response {
    let p = pal();
    let g = ui.painter().layout_no_wrap(key.to_owned(), FontId::monospace(11.5), p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 20.0), Sense::hover());
    ui.painter().rect(rect, 5.0, p.secondary, Stroke::new(1.0_f32, p.border));
    let top = top_for_centre(&g, 11.5, rect.center().y);
    ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, top), g, p.text);
    resp
}

#[derive(Clone, Copy, PartialEq)]
pub enum BadgeVariant {
    Default,
    Secondary,
    Outline,
    Success,
    Warning,
    Destructive,
}

/// Input (Rust/UI `Input`): `h-9 rounded-md border border-input px-3 text-sm`, with a
/// soft focus ring instead of egui's thin blue outline. Same height as a ComboBox
/// row, so fields and dropdowns line up.
pub fn input(ui: &mut Ui, salt: &str, text: &mut String, hint: &str, width: f32) -> Response {
    let p = pal();
    let id = ui.id().with(("kit_input", salt));
    let (rect, frame_resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    let focused = ui.memory(|m| m.has_focus(id));
    let hovered = frame_resp.hovered() || ui.rect_contains_pointer(rect);
    let fill = if p.dark { p.input.gamma_multiply(0.3) } else { p.card };
    if focused {
        ui.painter().rect_stroke(rect.expand(2.0), R_MD + 2.0, Stroke::new(3.0_f32, p.text.gamma_multiply(0.10)));
    }
    let stroke = if focused {
        Stroke::new(1.0_f32, p.muted)
    } else if hovered {
        Stroke::new(1.0_f32, p.muted.gamma_multiply(0.55))
    } else {
        Stroke::new(1.0_f32, p.input)
    };
    ui.painter().rect(rect, R_MD, fill, stroke);
    let inner = rect.shrink2(vec2(12.0, 0.0));
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .id(id)
            .frame(false)
            .hint_text(RichText::new(hint).color(p.muted))
            .font(FontId::proportional(14.0))
            .text_color(p.text)
            .vertical_align(Align::Center)
            .margin(vec2(0.0, 0.0))
            .desired_width(inner.width()),
    );
    if frame_resp.clicked() {
        resp.request_focus();
    }
    resp.on_hover_cursor(egui::CursorIcon::Text)
}

/// "Ctrl+Shift+Space" as a row of key caps; click it to record new keys.
pub fn key_combo(ui: &mut Ui, combo: &str, recording: bool) -> Response {
    let p = pal();
    let font = FontId::monospace(12.0);
    let parts: Vec<String> = if recording { vec!["Press keys…".into()] } else { combo.split('+').map(|s| s.trim().to_string()).collect() };
    let widths: Vec<f32> = parts.iter().map(|k| ui.painter().layout_no_wrap(k.clone(), font.clone(), p.text).size().x + 14.0).collect();
    let total = widths.iter().sum::<f32>() + 4.0 * (parts.len() as f32 - 1.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(total, 26.0), Sense::click());
    let mut x = rect.left();
    for (k, w) in parts.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        let (fill, stroke) = if recording {
            (p.blue.gamma_multiply(0.25), Stroke::new(1.0_f32, p.blue))
        } else if resp.hovered() {
            (p.accent, Stroke::new(1.0_f32, p.muted.gamma_multiply(0.6)))
        } else {
            (p.secondary, Stroke::new(1.0_f32, p.border))
        };
        ui.painter().rect(r, 6.0, fill, stroke);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, k, font.clone(), p.text);
        x += w + 4.0;
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click, then press new keys")
}

/// Badge: `rounded-md px-2 py-0.5 text-xs font-medium`.
pub fn badge(ui: &mut Ui, text: &str, variant: BadgeVariant) -> Response {
    let p = pal();
    let (fill, fg, stroke) = match variant {
        BadgeVariant::Default => (p.primary, p.on_primary, Stroke::NONE),
        BadgeVariant::Secondary => (p.secondary, p.text, Stroke::NONE),
        BadgeVariant::Outline => (Color32::TRANSPARENT, p.text, Stroke::new(1.0_f32, p.border)),
        BadgeVariant::Success => (p.green.gamma_multiply(0.18), p.green, Stroke::new(1.0_f32, p.green.gamma_multiply(0.35))),
        BadgeVariant::Warning => (p.amber.gamma_multiply(0.18), p.amber, Stroke::new(1.0_f32, p.amber.gamma_multiply(0.35))),
        BadgeVariant::Destructive => (p.red.gamma_multiply(0.18), p.red, Stroke::new(1.0_f32, p.red.gamma_multiply(0.35))),
    };
    let g = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.0), fg);
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(16.0, 6.0), Sense::hover());
    ui.painter().rect(rect, 6.0, fill, stroke);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp
}

/// Card: `rounded-xl border bg-card shadow-sm`, padding px-6 (24) / py-6 (here 20 for density).
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal();
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(R_XL))
        .shadow(Shadow { offset: vec2(0.0, 1.0), blur: 3.0, spread: 0.0, color: Color32::from_black_alpha(if p.dark { 60 } else { 12 }) })
        .inner_margin(vec2(22.0, 18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// CardTitle (`leading-none font-semibold`) + CardDescription (`text-sm text-muted-foreground`).
pub fn card_header(ui: &mut Ui, title: &str, description: &str) {
    ui.label(RichText::new(title).size(15.5).strong().color(pal().text));
    if !description.is_empty() {
        ui.add_space(-2.0);
        ui.label(RichText::new(description).size(13.5).color(pal().muted));
    }
    ui.add_space(6.0);
}

/// Switch: track `h-6 w-11 rounded-full` (checked bg-primary, unchecked bg-input),
/// thumb `size-5 rounded-full bg-background shadow-lg`, slides 20 px.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = pal();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, mix(p.input, p.primary, t));
    let x = egui::lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    let c = pos2(x, rect.center().y);
    painter.circle_filled(c + vec2(0.0, 1.0), 10.0, Color32::from_black_alpha(50)); // shadow-lg
    painter.circle_filled(c, 10.0, if p.dark { mix(p.bg, p.on_primary, t) } else { Color32::WHITE });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Tabs (default variant): TabsList `h-8 rounded-lg p-[3px] bg-muted`, TabsTrigger
/// active `bg-background shadow-sm text-foreground`, inactive `text-foreground/60`.
/// Returns true when the selection changed.
pub fn tabs<T: PartialEq + Clone>(ui: &mut Ui, current: &mut T, items: &[(T, &str)]) -> bool {
    let p = pal();
    let font = FontId::proportional(13.5);
    let widths: Vec<f32> = items.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), font.clone(), p.text).size().x + 22.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, R_LG, p.secondary);
    let mut x = rect.left() + 3.0;
    let mut changed = false;
    for ((val, label), w) in items.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(w, rect.height() - 6.0));
        let resp = ui.interact(r, ui.id().with(("tab", label)), Sense::click());
        let active = *current == *val;
        if active {
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.0)), R_MD - 1.0, Color32::from_black_alpha(if p.dark { 60 } else { 16 }));
            ui.painter().rect(r, R_MD - 1.0, if p.dark { p.input } else { p.card }, if p.dark { Stroke::new(1.0_f32, p.input) } else { Stroke::NONE });
        }
        let fg = if active || resp.hovered() { p.text } else { p.text.gamma_multiply(0.6) };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, *label, font.clone(), fg);
        if resp.clicked() && !active {
            *current = val.clone();
            changed = true;
        }
        if !active {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        x += w;
    }
    changed
}

/// Sidebar item: ghost button, full width, left aligned; selected = accent background.
pub fn nav_item(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let fill = if selected { p.accent } else if resp.hovered() { p.accent.gamma_multiply(0.6) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, R_MD, fill);
    let fg = if selected { p.text } else { p.muted };
    ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// egui visuals matching Rust/UI: outline-style buttons/selects (`border-input`,
/// `rounded-md`), inputs with 1 px input border, accent hover, primary selection.
pub fn apply_visuals(v: &mut egui::Visuals) {
    let p = pal();
    v.extreme_bg_color = if p.dark { p.input.gamma_multiply(0.3) } else { p.card }; // text inputs
    v.faint_bg_color = p.secondary;
    v.selection.bg_fill = p.blue.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, p.blue);
    v.window_rounding = Rounding::same(R_LG);
    v.menu_rounding = Rounding::same(R_MD);
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.window_fill = p.card;
    v.popup_shadow = Shadow { offset: vec2(0.0, 4.0), blur: 12.0, spread: 0.0, color: Color32::from_black_alpha(if p.dark { 90 } else { 30 }) };
    let ws = &mut v.widgets;
    for w in [&mut ws.noninteractive, &mut ws.inactive, &mut ws.hovered, &mut ws.active, &mut ws.open] {
        w.rounding = Rounding::same(R_MD);
        w.expansion = 0.0;
    }
    ws.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border); // separators
    ws.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    ws.inactive.weak_bg_fill = if p.dark { p.input.gamma_multiply(0.3) } else { p.card };
    ws.inactive.bg_fill = p.input;
    ws.inactive.bg_stroke = Stroke::new(1.0_f32, p.input);
    ws.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    ws.hovered.weak_bg_fill = p.accent;
    ws.hovered.bg_fill = p.accent;
    ws.hovered.bg_stroke = Stroke::new(1.0_f32, p.input);
    ws.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    ws.active.weak_bg_fill = p.accent;
    ws.active.bg_fill = p.primary;
    ws.active.bg_stroke = Stroke::new(1.0_f32, p.muted);
    ws.active.fg_stroke = Stroke::new(1.0_f32, p.text);
    ws.open.weak_bg_fill = p.accent;
    ws.open.bg_stroke = Stroke::new(1.0_f32, p.input);
}
