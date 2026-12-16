//! Dynamic-Island-style UI: a translucent glass pill at the top of the screen
//! that grows into a card with the suggestion. Nothing happens without a click.

use crate::actions;
use crate::config;
use crate::platform;
use crate::types::{Action, Phase, Proposal, Shared};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, FontData, FontDefinitions, FontFamily, Id, Key, Layout,
    Rect, RichText, Rounding, Sense, Stroke, Ui, UiBuilder,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------- look ----------
// Dark glass theme.
const TEXT: Color32 = Color32::from_rgb(245, 245, 247);
const MUTED: Color32 = Color32::from_rgb(160, 160, 170);
const GREEN: Color32 = Color32::from_rgb(52, 199, 89);
const AMBER: Color32 = Color32::from_rgb(255, 179, 64);
const RED: Color32 = Color32::from_rgb(255, 69, 58);
const BLUE: Color32 = Color32::from_rgb(10, 132, 255);

/// Glass opacity 0–255, from the Dashboard (env DRISHTI_GLASS_ALPHA overrides).
fn glass() -> Color32 {
    let a = std::env::var("DRISHTI_GLASS_ALPHA")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| crate::settings::get().glass_alpha);
    Color32::from_rgba_unmultiplied(16, 16, 20, a)
}

/// Translucent white for text boxes / secondary buttons on the dark glass.
fn frost(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}

const PILL_H: f32 = 40.0;
const TOP_GAP: f32 = 10.0;
const ANIM: f32 = 0.22;

pub struct App {
    shared: Arc<Shared>,
    seen_gen: u64,
    edit: String,
    content_h: f32,
    _tray: Option<crate::tray::Tray>,
}

#[derive(Clone, Copy)]
enum Click {
    None,
    Cancel,
    PasteRun,
    RunNewWindow,
    Paste,
    Copy,
    SaveTable,
    CopyTable,
}

/// Segoe UI / Consolas from Windows, if present, for a cleaner native look.
fn setup_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, path, family) in [
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf", FontFamily::Proportional),
        ("consolas", "C:\\Windows\\Fonts\\consola.ttf", FontFamily::Monospace),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), FontData::from_owned(bytes));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::TRANSPARENT;
    v.extreme_bg_color = frost(14); // text boxes
    v.selection.bg_fill = BLUE.linear_multiply(0.6);
    v.selection.stroke = Stroke::new(1.0_f32, BLUE);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.noninteractive,
        &mut v.widgets.open,
    ] {
        w.rounding = Rounding::same(10.0);
        w.bg_stroke = Stroke::new(1.0_f32, frost(18));
    }
    v.widgets.inactive.weak_bg_fill = frost(22);
    v.widgets.hovered.weak_bg_fill = frost(40);
    v.widgets.active.weak_bg_fill = frost(60);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 6.0);
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.5));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(11.5));
        s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.5));
    });
}

/// Glass background: translucent fill, soft shadow, top sheen, hairline border.
fn paint_glass(ui: &Ui, rect: Rect, radius: f32) {
    let p = ui.painter();
    // Soft shadow (a few expanding, fading layers).
    for i in 1..=6 {
        let g = i as f32 * 3.0;
        p.rect_filled(
            rect.translate(vec2(0.0, 6.0)).expand(g),
            radius + g,
            Color32::from_black_alpha((26 - i * 4) as u8),
        );
    }
    p.rect_filled(rect, radius, glass());
    // Gloss: a vertex-coloured mesh that fades from the top edge, following the
    // rounded corners exactly.
    let gloss_h = (rect.height() * 0.55).min(40.0);
    let n = 16;
    let mut mesh = egui::epaint::Mesh::default();
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let dy = gloss_h * f;
        let inset = if dy < radius { radius - (radius * radius - (radius - dy).powi(2)).max(0.0).sqrt() } else { 0.0 };
        let y = rect.min.y + dy;
        let a = (20.0 * (1.0 - f).powi(2)) as u8;
        let c = frost(a);
        mesh.colored_vertex(pos2(rect.min.x + inset, y), c);
        mesh.colored_vertex(pos2(rect.max.x - inset, y), c);
        if i > 0 {
            let b = (i * 2) as u32;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(rect, radius, Stroke::new(1.0_f32, frost(34)));
    // Bright top edge, like light hitting glass.
    p.line_segment(
        [pos2(rect.min.x + radius, rect.min.y + 0.5), pos2(rect.max.x - radius, rect.min.y + 0.5)],
        Stroke::new(1.0_f32, frost(70)),
    );
}

/// Preview only: a colourful fake desktop behind the island.
fn paint_demo_wallpaper(ctx: &egui::Context) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let r = ctx.screen_rect();
    let mut mesh = egui::epaint::Mesh::default();
    let (tl, tr, bl, br) = (
        Color32::from_rgb(40, 60, 140),
        Color32::from_rgb(200, 80, 120),
        Color32::from_rgb(20, 120, 110),
        Color32::from_rgb(240, 170, 60),
    );
    mesh.colored_vertex(r.left_top(), tl);
    mesh.colored_vertex(r.right_top(), tr);
    mesh.colored_vertex(r.left_bottom(), bl);
    mesh.colored_vertex(r.right_bottom(), br);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(egui::Shape::mesh(mesh));
    for i in 0..14 {
        let y = 30.0 + i as f32 * 34.0;
        p.text(pos2(30.0, y), egui::Align2::LEFT_TOP, "fn main() { let window = capture(); ocr(window); }",
            egui::FontId::monospace(14.0), Color32::from_white_alpha(200));
    }
}

fn dot(ui: &mut Ui, color: Color32, pulse: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    let mut c = color;
    if pulse {
        let t = ui.input(|i| i.time) as f32;
        let a = 0.55 + 0.45 * (t * 5.0).sin().abs();
        c = color.linear_multiply(a);
        ui.ctx().request_repaint();
    }
    ui.painter().circle_filled(r.center(), 4.5, c);
}

/// Five animated bars driven by the live mic level (like the iPhone island).
fn voice_bars(ui: &mut Ui, level: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(46.0, 22.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let amp = (level * 14.0).clamp(0.18, 1.0);
    for i in 0..5 {
        let phase = t * 9.0 + i as f32 * 1.3;
        let k = 0.35 + 0.65 * (0.5 + 0.5 * phase.sin());
        let h = (rect.height() * amp * k).max(3.0);
        let x = rect.min.x + 4.0 + i as f32 * 9.0;
        let r = Rect::from_center_size(pos2(x, rect.center().y), vec2(4.0, h));
        ui.painter().rect_filled(r, 2.0, RED.linear_multiply(0.9));
    }
}

fn pill_button(ui: &mut Ui, text: &str, primary: bool, enabled: bool) -> bool {
    let (fill, fg) = if primary {
        (Color32::from_rgb(245, 245, 247), Color32::from_rgb(10, 10, 12))
    } else {
        (frost(26), TEXT)
    };
    let b = egui::Button::new(RichText::new(text).color(fg))
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(999.0))
        .min_size(vec2(0.0, 30.0));
    ui.add_enabled(enabled, b).clicked()
}

fn chip(ui: &mut Ui, text: &str, fill: Color32, fg: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.0), fg);
    let size = galley.size() + vec2(18.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
}

/// Small painted status line (avoids missing glyphs in some fonts).
fn status_line(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.0, color);
        ui.label(RichText::new(text).size(11.5).color(color));
    });
}

const INK: Color32 = Color32::from_rgb(12, 12, 14);

impl App {
    pub fn new(shared: Arc<Shared>, ctx: &egui::Context, tray: Option<crate::tray::Tray>) -> Self {
        setup_style(ctx);
        Self { shared, seen_gen: u64::MAX, edit: String::new(), content_h: PILL_H, _tray: tray }
    }

    fn close(&self) {
        self.shared.set(Phase::Idle);
        platform::hide_popup();
    }

    fn execute(&self, p: &Proposal, click: Click, ctx: &egui::Context) {
        let edit = self.edit.clone();
        let p = p.clone();
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        self.close();
        std::thread::spawn(move || {
            let res = match (&p.action, click) {
                (Action::Command { .. }, Click::PasteRun) => actions::paste_into(p.target_hwnd, &edit, true),
                (Action::Command { shell, .. }, Click::RunNewWindow) => actions::run_in_new_console(&edit, shell),
                (Action::Reply { .. }, Click::Paste) => actions::paste_into(p.target_hwnd, &edit, false),
                (Action::Table { rows }, Click::SaveTable) => actions::save_table(rows).map(|_| ()),
                (Action::Table { rows }, Click::CopyTable) => actions::copy(&actions::table_tsv(rows)),
                (_, Click::Copy) => actions::copy(&edit),
                _ => Ok(()),
            };
            if let Err(e) = res {
                shared.set(Phase::Error(format!("Action failed: {e:#}")));
                platform::show_popup();
                ctx.request_repaint();
            }
        });
    }

    // ---------- island contents ----------

    fn pill_row(ui: &mut Ui, color: Color32, pulse: bool, text: &str, right: Option<(&str, Color32, Color32)>) {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, PILL_H), Layout::left_to_right(Align::Center), |ui| {
            dot(ui, color, pulse);
            ui.label(RichText::new(text).strong());
            if let Some((t, fill, fg)) = right {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| chip(ui, t, fill, fg));
            }
        });
    }

    fn proposal(&mut self, ui: &mut Ui, p: &Proposal) -> Click {
        let mut click = Click::None;
        let secs = p.timings.total_ms / 1000.0;
        let tcol = if secs < 1.5 { GREEN } else { AMBER };

        ui.horizontal(|ui| {
            dot(ui, GREEN, false);
            ui.label(RichText::new(p.task.label()).strong().size(15.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                chip(ui, &format!("{secs:.2} s"), tcol, INK);
            });
        });
        if let Some(h) = &p.heard {
            egui::Frame::none()
                .fill(BLUE.linear_multiply(0.22))
                .rounding(Rounding::same(12.0))
                .inner_margin(vec2(10.0, 5.0))
                .show(ui, |ui| ui.label(RichText::new(format!("“{h}”")).italics().color(TEXT)));
        }
        if !p.summary.is_empty() {
            ui.label(RichText::new(&p.summary).color(MUTED));
        }

        let ctrl_enter = ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter));
        let box_frame = egui::Frame::none()
            .fill(Color32::from_black_alpha(70))
            .rounding(Rounding::same(12.0))
            .inner_margin(vec2(10.0, 8.0));

        match &p.action {
            Action::Command { shell, .. } => {
                box_frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("›").monospace().color(GREEN));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.edit)
                                .font(egui::TextStyle::Monospace)
                                .frame(false)
                                .desired_width(f32::INFINITY),
                        );
                    });
                });
                let reason = p.blocked.clone().or_else(|| crate::safety::check(&self.edit));
                if let Some(r) = &reason {
                    status_line(ui, RED, r);
                }
                let ok = reason.is_none();
                ui.horizontal(|ui| {
                    if pill_button(ui, "Run   Ctrl+Enter", true, ok) || (ctrl_enter && ok) {
                        click = Click::PasteRun;
                    }
                    if pill_button(ui, &format!("New {shell} window"), false, ok) {
                        click = Click::RunNewWindow;
                    }
                    if pill_button(ui, "Copy", false, true) {
                        click = Click::Copy;
                    }
                    if pill_button(ui, "Cancel", false, true) {
                        click = Click::Cancel;
                    }
                });
            }
            Action::Table { rows } => {
                box_frame.show(ui, |ui| {
                    egui::ScrollArea::both().max_height(190.0).show(ui, |ui| {
                        egui::Grid::new("tbl").striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                            for (i, row) in rows.iter().take(20).enumerate() {
                                for cell in row {
                                    let t = RichText::new(cell).size(12.5);
                                    ui.label(if i == 0 { t.strong() } else { t.color(MUTED) });
                                }
                                ui.end_row();
                            }
                        });
                    });
                });
                if rows.len() > 20 {
                    ui.label(RichText::new(format!("+{} more rows", rows.len() - 20)).small().color(MUTED));
                }
                ui.horizontal(|ui| {
                    if pill_button(ui, "Open in Excel   Ctrl+Enter", true, true) || ctrl_enter {
                        click = Click::SaveTable;
                    }
                    if pill_button(ui, "Copy", false, true) {
                        click = Click::CopyTable;
                    }
                    if pill_button(ui, "Cancel", false, true) {
                        click = Click::Cancel;
                    }
                });
            }
            Action::Reply { .. } | Action::Copy { .. } => {
                let is_reply = matches!(p.action, Action::Reply { .. });
                box_frame.show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.edit)
                            .frame(false)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.horizontal(|ui| {
                    if is_reply {
                        if pill_button(ui, "Paste reply   Ctrl+Enter", true, true) || ctrl_enter {
                            click = Click::Paste;
                        }
                        if pill_button(ui, "Copy", false, true) {
                            click = Click::Copy;
                        }
                    } else if pill_button(ui, "Copy   Ctrl+Enter", true, true) || ctrl_enter {
                        click = Click::Copy;
                    }
                    if pill_button(ui, "Cancel", false, true) {
                        click = Click::Cancel;
                    }
                });
                if is_reply {
                    ui.label(RichText::new("Pasted into the chat box, never sent.").small().color(MUTED));
                }
            }
        }

        ui.add_space(2.0);
        ui.label(RichText::new(p.timings.line()).font(egui::FontId::monospace(11.0)).color(MUTED));
        status_line(ui, GREEN, &format!("on-device · {} · no network", p.timings.model));
        click
    }
}

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // fully transparent window
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close();
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close();
        }

        let (phase, generation) = self.shared.get();
        if generation != self.seen_gen {
            self.seen_gen = generation;
            if let Phase::Ready(p) = &phase {
                self.edit = match &p.action {
                    Action::Command { cmd, .. } => cmd.clone(),
                    Action::Reply { text } | Action::Copy { text } => text.clone(),
                    Action::Table { .. } => String::new(),
                };
            }
        }

        // Banner auto-hides.
        if let Phase::Banner(until) = phase {
            let now = Instant::now();
            if now >= until {
                self.close();
                return;
            }
            ctx.request_repaint_after(until - now);
        }

        let screen = ctx.screen_rect();
        let (target_w, radius) = match &phase {
            Phase::Idle => (220.0, 20.0),
            Phase::Banner(_) => (500.0, 20.0),
            Phase::Working { .. } => (300.0, 20.0),
            Phase::Listening(_) => (340.0, 20.0),
            Phase::Error(_) => (480.0, 22.0),
            Phase::Ready(_) => (screen.width() - 40.0, 26.0),
        };
        let expanded = matches!(phase, Phase::Ready(_) | Phase::Error(_));
        let pad = if expanded { vec2(18.0, 14.0) } else { vec2(16.0, 0.0) };

        // Animate size: the pill "morphs" into the card.
        let w = ctx.animate_value_with_time(Id::new("island_w"), target_w, ANIM);
        let target_h = if expanded { self.content_h + pad.y * 2.0 } else { PILL_H };
        let h = ctx.animate_value_with_time(Id::new("island_h"), target_h.max(PILL_H), ANIM);
        let r = ctx.animate_value_with_time(Id::new("island_r"), radius, ANIM);
        let island = Rect::from_min_size(pos2((screen.width() - w) / 2.0, TOP_GAP), vec2(w, h));

        // Click outside the island = dismiss.
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_click() && i.pointer.interact_pos().map_or(false, |p| !island.contains(p))
        });
        if clicked_outside {
            self.close();
            return;
        }

        if std::env::var("DRISHTI_DEMO_BG").is_ok() {
            paint_demo_wallpaper(ctx);
        }

        let mut click = Click::None;
        let mut close_err = false;
        egui::Area::new(Id::new("island")).fixed_pos(pos2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            paint_glass(ui, island, r);
            ui.set_clip_rect(island.shrink(1.0));

            let content_w = target_w - pad.x * 2.0;
            let inner_rect = Rect::from_min_size(
                pos2((screen.width() - target_w) / 2.0 + pad.x, TOP_GAP + pad.y),
                vec2(content_w, if expanded { 2000.0 } else { PILL_H }),
            );
            let resp = ui.allocate_new_ui(UiBuilder::new().max_rect(inner_rect), |ui| {
                ui.set_width(content_w);
                match &phase {
                    Phase::Idle => Self::pill_row(ui, MUTED, false, "Drishti", None),
                    Phase::Banner(_) => {
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(w, PILL_H), Layout::left_to_right(Align::Center), |ui| {
                            dot(ui, GREEN, false);
                            ui.label(RichText::new("Drishti is ready").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                chip(ui, &format!("Voice  {}", config::voice_hotkey()), frost(30), TEXT);
                                chip(ui, &config::act_hotkey(), frost(30), TEXT);
                            });
                        });
                    }
                    Phase::Working { since, label } => {
                        let t = format!("{:.2} s", since.elapsed().as_secs_f64());
                        Self::pill_row(
                            ui,
                            BLUE,
                            true,
                            label,
                            Some((&t, frost(22), MUTED)),
                        );
                        ui.ctx().request_repaint_after(Duration::from_millis(30));
                    }
                    Phase::Listening(since) => {
                        let level = self.shared.level();
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(w, PILL_H), Layout::left_to_right(Align::Center), |ui| {
                            dot(ui, RED, true);
                            ui.label(RichText::new("Listening…").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                chip(
                                    ui,
                                    &format!("{:.1} s", since.elapsed().as_secs_f32()),
                                    frost(22),
                                    MUTED,
                                );
                                voice_bars(ui, level);
                            });
                        });
                        ui.ctx().request_repaint_after(Duration::from_millis(30));
                    }
                    Phase::Error(msg) => {
                        ui.horizontal(|ui| {
                            dot(ui, RED, false);
                            ui.label(RichText::new("Something went wrong").strong());
                        });
                        ui.label(RichText::new(msg).color(MUTED));
                        if pill_button(ui, "Close   Esc", false, true) {
                            close_err = true;
                        }
                    }
                    Phase::Ready(p) => click = self.proposal(ui, p),
                }
            });
            if expanded {
                self.content_h = resp.response.rect.height();
            }
        });

        // Keep animating until the island reaches its size.
        if (w - target_w).abs() > 0.5 || (h - target_h.max(PILL_H)).abs() > 0.5 {
            ctx.request_repaint();
        }

        if close_err {
            self.close();
        }
        if let Phase::Ready(p) = &phase {
            match click {
                Click::None => {}
                Click::Cancel => self.close(),
                c => self.execute(p, c, ctx),
            }
        }
    }
}
