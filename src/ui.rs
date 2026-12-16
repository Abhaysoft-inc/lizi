//! Dynamic-Island-style UI: a translucent glass pill at the top of the screen
//! that grows into a card with the suggestion. Nothing happens without a click.

use crate::actions;
use crate::config;
use crate::platform;
use crate::types::{Action, Phase, Proposal, Shared};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Id, Key, Layout,
    Rect, RichText, Rounding, Sense, Stroke, Ui, UiBuilder,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------- look ----------
use crate::theme::pal;

/// Island glass: palette colour + opacity from the Dashboard (env LIZI_GLASS_ALPHA overrides).
fn glass() -> Color32 {
    let a = std::env::var("LIZI_GLASS_ALPHA")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| crate::settings::get().glass_alpha);
    pal().glass(a)
}

const PILL_H: f32 = 40.0;
/// The island window's normal size (logical px); main.rs creates it this size.
pub const ISLAND_W: f32 = 680.0;
pub const ISLAND_H: f32 = 480.0;
/// The summary panel docked on the right edge (logical px; height is capped to the screen).
const SIDE_W: f32 = 380.0;
const SIDE_H: f32 = 640.0;
/// Width of the small "Summarize this page?" card.
const ASK_W: f32 = 420.0;
const TOP_GAP: f32 = 10.0;
const ANIM: f32 = 0.22;

pub struct App {
    shared: Arc<Shared>,
    seen_gen: u64,
    /// Last time the user touched the card (hover, keys, focus): auto-hide counts from here.
    last_touch: Instant,
    edit: String,
    form_fields: Vec<crate::types::FormField>,
    content_h: f32,
    moving: bool,
    drag_offset: (i32, i32),
    _tray: Option<crate::tray::Tray>,
    /// Which theme the egui style was built for (re-applied when it changes).
    styled_dark: bool,
    /// The window is currently the tall summary panel on the right edge.
    docked: bool,
    /// Last known points-per-pixel scale, to size the window in physical pixels.
    ppp: f32,
}

#[derive(Clone, Copy)]
enum Click {
    None,
    Cancel,
    PasteRun,
    Paste,
    Copy,
    SaveTable,
    SaveNote,
    AutoFillForm,
    SaveProfile,
    PasteField(usize),
    CopyField(usize),
    RunPlan,
    /// "Summarize this page?" → yes.
    Summarize,
}

/// Segoe UI / Consolas from Windows, if present, for a cleaner native look.
fn setup_style(ctx: &egui::Context) {
    crate::fonts::install(ctx);

    let mut v = if pal().dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(pal().text);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::TRANSPARENT;
    v.extreme_bg_color = pal().frost(14); // text boxes
    v.selection.bg_fill = pal().blue.linear_multiply(0.6);
    v.selection.stroke = Stroke::new(1.0_f32, pal().blue);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.noninteractive,
        &mut v.widgets.open,
    ] {
        w.rounding = Rounding::same(10.0);
        w.bg_stroke = Stroke::new(1.0_f32, pal().frost(18));
    }
    v.widgets.inactive.weak_bg_fill = pal().frost(22);
    v.widgets.hovered.weak_bg_fill = pal().frost(40);
    v.widgets.active.weak_bg_fill = pal().frost(60);
    // Rust/UI rounding, borders and selects, on the transparent island.
    crate::kit::apply_visuals(&mut v);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::TRANSPARENT;
    v.extreme_bg_color = Color32::TRANSPARENT;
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
        let c = Color32::from_white_alpha(if pal().dark { a } else { a.saturating_mul(2) });
        mesh.colored_vertex(pos2(rect.min.x + inset, y), c);
        mesh.colored_vertex(pos2(rect.max.x - inset, y), c);
        if i > 0 {
            let b = (i * 2) as u32;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.rect_stroke(rect, radius, Stroke::new(1.0_f32, if pal().dark { Color32::from_white_alpha(28) } else { Color32::from_black_alpha(46) }));
    // Bright top edge, like light hitting glass.
    p.line_segment(
        [pos2(rect.min.x + radius, rect.min.y + 0.5), pos2(rect.max.x - radius, rect.min.y + 0.5)],
        Stroke::new(1.0_f32, Color32::from_white_alpha(if pal().dark { 70 } else { 220 })),
    );
}

/// Preview only (LIZI_DEMO_BG): a calm night-sky backdrop (the website's card) behind
/// the island, so screenshots show the glass without a busy wallpaper.
fn paint_demo_wallpaper(ctx: &egui::Context) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let r = ctx.screen_rect();
    let (top, bottom, glow) = if pal().dark {
        (Color32::from_rgb(29, 38, 56), Color32::from_rgb(8, 9, 13), (96, 126, 190))
    } else {
        (Color32::from_rgb(246, 248, 252), Color32::from_rgb(214, 222, 238), (255, 255, 255))
    };
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(egui::Shape::mesh(mesh));
    // Soft glow: one radial gradient (triangle fan, colour fades to clear at the edge).
    let c = pos2(r.right() - r.width() * 0.2, r.bottom() - r.height() * 0.1);
    let rad = r.width() * 0.6;
    let centre = Color32::from_rgba_unmultiplied(glow.0, glow.1, glow.2, if pal().dark { 46 } else { 120 });
    let mut fan = egui::epaint::Mesh::default();
    fan.colored_vertex(c, centre);
    let n = 96;
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        fan.colored_vertex(pos2(c.x + rad * a.cos(), c.y + rad * a.sin()), Color32::TRANSPARENT);
        if i > 0 {
            fan.add_triangle(0, i as u32, i as u32 + 1);
        }
    }
    p.add(egui::Shape::mesh(fan));
}

static AVATAR: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();

/// Lizi's face (24 px) with a small status dot (green = ready, teal = working,
/// pink = listening / error). `pulse` makes the dot breathe.
/// Round ghost button with a drawn × (no glyph: some fonts lack it).
fn close_button(ui: &mut Ui) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(r.center(), 14.0, pal().frost(30));
    }
    let c = r.center();
    let d = 5.0;
    let s = Stroke::new(1.6_f32, if resp.hovered() { pal().text } else { pal().muted });
    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
    p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Close (Esc)")
}

fn dot(ui: &mut Ui, color: Color32, pulse: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
    let mut c = color;
    if pulse {
        let t = ui.input(|i| i.time) as f32;
        let a = 0.55 + 0.45 * (t * 5.0).sin().abs();
        c = color.linear_multiply(a);
        ui.ctx().request_repaint();
    }
    let p = ui.painter();
    if let Some(tex) = AVATAR.get() {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(tex.id(), r.shrink(1.0), uv, Color32::WHITE);
        let d = pos2(r.right() - 3.5, r.bottom() - 3.5);
        p.circle_filled(d, 5.0, glass().to_opaque());
        p.circle_filled(d, 3.6, c);
    } else {
        p.circle_filled(r.center(), 4.5, c);
    }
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
        ui.painter().rect_filled(r, 2.0, pal().text.linear_multiply(0.9));
    }
}


fn chip(ui: &mut Ui, text: &str, fill: Color32, fg: Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(12.0), fg);
    let size = galley.size() + vec2(18.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// Small painted status line (avoids missing glyphs in some fonts).
fn status_line(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.0, color);
        ui.label(RichText::new(text).size(11.5).color(color));
    });
}


impl App {
    pub fn new(shared: Arc<Shared>, ctx: &egui::Context, tray: Option<crate::tray::Tray>) -> Self {
        setup_style(ctx);
        let _ = AVATAR.set(crate::icons::face_texture(ctx));
        Self {
            shared,
            seen_gen: u64::MAX,
            last_touch: Instant::now(),
            edit: String::new(),
            form_fields: Vec::new(),
            content_h: PILL_H,
            moving: false,
            drag_offset: (0, 0),
            _tray: tray,
            styled_dark: pal().dark,
            docked: false,
            ppp: 1.0,
        }
    }

    fn close(&mut self) {
        self.moving = false;
        self.shared.set(Phase::Idle);
        platform::hide_popup();
        if self.docked {
            // Back to the normal island size for the next time it opens.
            self.docked = false;
            platform::resize_popup(ISLAND_W, ISLAND_H, self.ppp);
        }
    }

    /// Turns the window into the tall panel on the right edge of the screen.
    fn dock(&mut self, ctx: &egui::Context) {
        if self.docked {
            return;
        }
        self.docked = true;
        if !platform::dock_right(SIDE_W, SIDE_H, self.ppp) {
            // No native placement (non-Windows previews): just resize.
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(SIDE_W, SIDE_H)));
        }
    }

    /// The summary panel: a tall card filling the docked window, with a close button.
    fn side_panel(&mut self, ctx: &egui::Context, p: &Proposal, text: &str) -> bool {
        let mut close = false;
        let screen = ctx.screen_rect();
        let card = screen.shrink(8.0);
        egui::Area::new(Id::new("side")).fixed_pos(pos2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            paint_glass(ui, card, 22.0);
            let inner = card.shrink2(vec2(20.0, 16.0));
            ui.allocate_new_ui(UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner.width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Summary").strong().size(16.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if close_button(ui).clicked() {
                            close = true;
                        }
                    });
                });
                if !p.summary.is_empty() {
                    ui.add_space(-4.0);
                    ui.label(RichText::new(&p.summary).color(pal().muted).size(12.5));
                }
                ui.add_space(10.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        let body = line.trim_start_matches(['•', '-', '*']).trim();
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new("•").color(pal().muted).size(14.0));
                            ui.add(egui::Label::new(RichText::new(body).size(14.0)).wrap());
                        });
                        ui.add_space(8.0);
                    }
                });
            });
        });
        close
    }

    fn execute(&mut self, p: &Proposal, click: Click, ctx: &egui::Context) {
        let edit = self.edit.clone();
        let fields = self.form_fields.clone();
        let p = p.clone();
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        if !matches!(click, Click::CopyField(_)) {
            self.close();
        }
        // Remember what you approved: it teaches Lizi your style and fixes.
        match (&p.action, click) {
            (Action::Reply { .. }, Click::Paste | Click::Copy) => {
                let exchange = format!("They said: {} | I replied: {}", p.context, edit);
                // Kept for the Memory page; the reply prompt only sees the facts below.
                crate::memory::remember(crate::memory::kind::REPLY, &p.process, &p.title, &exchange, false);
                crate::memory::learn_facts(&p.process, &p.title, &exchange);
            }
            (Action::Form { .. }, Click::AutoFillForm | Click::SaveProfile) => {
                let _ = crate::profile::merge_fields(&fields);
            }
            (Action::Plan { steps }, Click::RunPlan) => crate::memory::remember(
                crate::memory::kind::TASK,
                &p.process,
                &p.title,
                &format!(
                    "Asked: {} | Did: {}",
                    p.heard.clone().unwrap_or_default(),
                    steps.iter().map(|s| s.label()).collect::<Vec<_>>().join("; ")
                ),
                false,
            ),
            (Action::Command { .. }, Click::PasteRun) => crate::memory::remember(
                crate::memory::kind::FIX,
                &p.process,
                &p.title,
                &format!("Error: {} | Fixed with: {}", p.context, edit),
                false,
            ),
            _ => {}
        }
        if let (Action::AskSummary { text }, Click::Summarize) = (&p.action, click) {
            // Yes: summarize the page that was on screen, then show it in the side panel.
            let (text, shared, ctx) = (text.clone(), shared.clone(), ctx.clone());
            std::thread::spawn(move || {
                let t0 = Instant::now();
                shared.set(Phase::Working { since: t0, label: "Summarizing…" });
                platform::show_popup();
                ctx.request_repaint();
                let llm = crate::llm::Llm::new();
                let ctx_none = crate::tasks::Ctx { request: None, memory: None };
                let phase = match crate::tasks::pdf_summary(&llm, &text, &ctx_none) {
                    Ok((summary, action, model)) => {
                        let mut q = p.clone();
                        q.summary = summary;
                        q.action = action;
                        q.timings.model = model;
                        q.timings.model_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        Phase::Ready(Box::new(q))
                    }
                    Err(e) => Phase::Error(crate::llm::friendly(&e)),
                };
                shared.set(phase);
                ctx.request_repaint();
            });
            return;
        }
        std::thread::spawn(move || {
            let res = match (&p.action, click) {
                (Action::Command { .. }, Click::PasteRun) => actions::paste_into(p.target_hwnd, &edit, true),
                (Action::Reply { .. } | Action::Copy { .. }, Click::Paste) => actions::paste_into(p.target_hwnd, &edit, false),
                (Action::Table { rows }, Click::SaveTable) => actions::save_table(rows).map(|_| ()),
                (Action::Copy { .. }, Click::SaveNote) => actions::save_note(&p.summary, &edit).map(|_| ()),
                (Action::Form { .. }, Click::AutoFillForm) => {
                    let vals: Vec<String> = fields.iter().map(|f| f.value.clone()).collect();
                    actions::autofill_form(p.target_hwnd, &vals)
                }
                (Action::Form { .. }, Click::SaveProfile) => crate::profile::merge_fields(&fields).map(|n| {
                    shared.set(Phase::Notice(
                        format!("Saved {n} field{} to profile", if n == 1 { "" } else { "s" }),
                        Instant::now() + Duration::from_secs(3),
                    ));
                    platform::show_popup_quiet();
                    ctx.request_repaint();
                }),
                (Action::Form { .. }, Click::PasteField(i)) => {
                    let val = fields.get(i).map(|f| f.value.as_str()).unwrap_or("");
                    actions::paste_into(p.target_hwnd, val, false)
                }
                (Action::Form { .. }, Click::CopyField(i)) => {
                    let val = fields.get(i).map(|f| f.value.as_str()).unwrap_or("");
                    actions::copy(val)
                }
                (Action::Plan { steps }, Click::RunPlan) => {
                    // Notices appear without stealing focus from the app being typed into.
                    let notify_later: Arc<dyn Fn(String) + Send + Sync> = {
                        let (shared, ctx) = (shared.clone(), ctx.clone());
                        Arc::new(move |m: String| {
                            shared.set(Phase::Notice(m, Instant::now() + Duration::from_secs(6)));
                            platform::show_popup_quiet();
                            ctx.request_repaint();
                        })
                    };
                    let nl = notify_later.clone();
                    let notify = move |m: String| {
                        // "Done" is shorter-lived than timer alerts.
                        nl(m);
                    };
                    std::thread::sleep(Duration::from_millis(150)); // let the island hide
                    let ex = crate::agent::Exec { target_hwnd: p.target_hwnd, notify: &notify, notify_later };
                    crate::agent::execute(steps, &ex).map(|_| ())
                }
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

    /// The response card: title + time, one line of context, the content, two buttons.
    /// Tab = approve, Esc = cancel. (Detailed timings live in Dashboard → History.)
    fn proposal(&mut self, ui: &mut Ui, p: &Proposal) -> Click {
        // Take Tab before any text box sees it, so Tab always means "approve".
        let tab = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab));
        let mut click = Click::None;
        let secs = p.timings.total_ms / 1000.0;
        let tcol = if secs < 1.5 { pal().green } else { pal().amber };

        ui.horizontal(|ui| {
            dot(ui, pal().green, false);
            ui.label(RichText::new(p.task.label()).strong().size(15.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Hover the time for the breakdown (kept off the card to keep it clean).
                let mem = match p.memories_used {
                    0 => String::new(),
                    n => format!("\n{n} memor{} used", if n == 1 { "y" } else { "ies" }),
                };
                let _ = tcol;
                crate::kit::badge(ui, &format!("{secs:.2} s"), if secs < 1.5 { crate::kit::BadgeVariant::Success } else { crate::kit::BadgeVariant::Warning })
                    .on_hover_text(format!("{}\nmodel: {}{mem}", p.timings.line(), p.timings.model));
            });
        });
        // One line of context: what you said (voice) or what it understood.
        let context = p.heard.as_ref().map(|h| format!("“{h}”")).unwrap_or_else(|| p.summary.clone());
        if !context.is_empty() {
            ui.label(RichText::new(context).color(pal().muted));
        }

        let box_frame = egui::Frame::none()
            .fill(if pal().dark { Color32::from_black_alpha(70) } else { pal().frost(40) })
            .rounding(Rounding::same(12.0))
            .inner_margin(vec2(10.0, 8.0));

        let (primary, approve, enabled) = match &p.action {
            Action::Command { shell, .. } => {
                // Prompt hints which shell the command is for.
                let prompt = match shell.as_str() {
                    "cmd" => ">",
                    "bash" => "$",
                    _ => "PS›",
                };
                box_frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(prompt).monospace().color(pal().green));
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
                    status_line(ui, pal().red, r);
                }
                ("Run", Click::PasteRun, reason.is_none())
            }
            Action::Plan { steps } => {
                box_frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (i, st) in steps.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{}", i + 1)).color(pal().blue).strong());
                            ui.label(st.label());
                        });
                    }
                });
                ("Run", Click::RunPlan, true)
            }
            Action::Table { rows } => {
                box_frame.show(ui, |ui| {
                    egui::ScrollArea::both().max_height(190.0).show(ui, |ui| {
                        egui::Grid::new("tbl").striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                            for (i, row) in rows.iter().take(20).enumerate() {
                                for cell in row {
                                    let t = RichText::new(cell).size(12.5);
                                    ui.label(if i == 0 { t.strong() } else { t.color(pal().muted) });
                                }
                                ui.end_row();
                            }
                        });
                    });
                });
                ("Open in Excel", Click::SaveTable, true)
            }
            Action::Form { .. } => {
                let mut field_click = Click::None;
                box_frame.show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                        for (i, f) in self.form_fields.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&f.label).small().color(pal().muted));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let has_val = !f.value.trim().is_empty();
                                    ui.add_enabled_ui(has_val, |ui| {
                                        if crate::kit::button(ui, "Copy", crate::kit::Variant::Ghost) {
                                            field_click = Click::CopyField(i);
                                        }
                                        if crate::kit::button(ui, "Paste", crate::kit::Variant::Outline) {
                                            field_click = Click::PasteField(i);
                                        }
                                    });
                                });
                            });
                            ui.add(
                                egui::TextEdit::singleline(&mut f.value)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Type value…"),
                            );
                        }
                    });
                });
                if !matches!(field_click, Click::None) {
                    return field_click;
                }
                ("Auto-fill", Click::AutoFillForm, self.form_fields.iter().any(|f| !f.value.trim().is_empty()))
            }
            Action::AskSummary { .. } => ("Summarize", Click::Summarize, true),
            Action::Summary { .. } => ("Close", Click::Cancel, true), // shown in the side panel instead
            Action::Reply { .. } | Action::Copy { .. } => {
                let rows = if p.task == crate::types::Task::PdfSummary { 5 } else { 2 };
                box_frame.show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.edit)
                            .frame(false)
                            .desired_rows(rows)
                            .desired_width(f32::INFINITY),
                    );
                });
                if matches!(p.action, Action::Reply { .. }) {
                    ("Paste reply", Click::Paste, true)
                } else {
                    ("Copy", Click::Copy, true)
                }
            }
        };

        ui.horizontal(|ui| {
            if crate::kit::button_kbd(ui, primary, "Tab", crate::kit::Variant::Default, enabled) || (tab && enabled) {
                click = approve;
            }
            if matches!(p.action, Action::Copy { .. }) {
                let has_edit = !self.edit.trim().is_empty();
                ui.add_enabled_ui(has_edit, |ui| {
                    if crate::kit::button(ui, "Paste", crate::kit::Variant::Outline) {
                        click = Click::Paste;
                    }
                    if p.task == crate::types::Task::PdfSummary
                        && crate::kit::button(ui, "Save note", crate::kit::Variant::Outline)
                    {
                        click = Click::SaveNote;
                    }
                });
            }
            if matches!(p.action, Action::Form { .. }) {
                let has_any = self.form_fields.iter().any(|f| !f.value.trim().is_empty());
                ui.add_enabled_ui(has_any, |ui| {
                    if crate::kit::button(ui, "Save profile", crate::kit::Variant::Outline) {
                        click = Click::SaveProfile;
                    }
                });
            }
            if crate::kit::button_kbd(ui, "Cancel", "Esc", crate::kit::Variant::Outline, true) {
                click = Click::Cancel;
            }
        });
        click
    }
}

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // fully transparent window
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if pal().dark != self.styled_dark {
            self.styled_dark = pal().dark;
            setup_style(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close();
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.moving {
                self.moving = false;
            } else {
                self.close();
            }
        }

        let (phase, generation) = self.shared.get();
        if generation != self.seen_gen {
            self.seen_gen = generation;
            self.last_touch = Instant::now();
            if let Phase::Ready(p) = &phase {
                self.edit = match &p.action {
                    Action::Command { cmd, .. } => cmd.clone(),
                    Action::Reply { text } | Action::Copy { text } => text.clone(),
                    Action::Table { .. } | Action::Form { .. } | Action::Plan { .. } | Action::AskSummary { .. } => String::new(),
                    Action::Summary { text } => text.clone(),
                };
                self.form_fields = match &p.action {
                    Action::Form { fields } => fields.clone(),
                    _ => Vec::new(),
                };
            }
        }

        self.ppp = ctx.pixels_per_point();

        // Something else arrived while the summary panel was docked: back to the island.
        let is_summary = matches!(&phase, Phase::Ready(p) if matches!(p.action, Action::Summary { .. }));
        if self.docked && !is_summary {
            self.docked = false;
            platform::resize_popup(ISLAND_W, ISLAND_H, self.ppp);
            if !matches!(phase, Phase::Idle) {
                platform::show_popup();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(ISLAND_W, ISLAND_H)));
        }

        // A finished summary: the tall panel on the right edge (no auto-hide; it's for reading).
        if let Phase::Ready(p) = &phase {
            if let Action::Summary { text } = &p.action {
                let (p, text) = (p.clone(), text.clone());
                self.dock(ctx);
                if self.side_panel(ctx, &p, &text) {
                    self.close();
                }
                return;
            }
        }

        // Reply / result cards hide after N idle seconds (Dashboard → Appearance).
        // Any hover, key press or typing in the card restarts the count.
        if matches!(phase, Phase::Ready(_) | Phase::Error(_)) && !self.moving {
            let secs = crate::settings::get().auto_hide_secs;
            let busy = ctx.input(|i| i.pointer.has_pointer() || !i.events.is_empty()) || ctx.memory(|m| m.focused().is_some());
            if busy {
                self.last_touch = Instant::now();
            }
            if secs > 0 {
                let deadline = self.last_touch + std::time::Duration::from_secs(secs as u64);
                let now = Instant::now();
                if now >= deadline {
                    self.close();
                    return;
                }
                ctx.request_repaint_after(deadline - now);
            }
        }

        // Banner auto-hides.
        if let Phase::Banner(until) | Phase::Notice(_, until) = phase {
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
            Phase::Notice(..) => (360.0, 20.0),
            Phase::Error(_) => (480.0, 22.0),
            Phase::Ready(p) if matches!(p.action, Action::AskSummary { .. }) => (ASK_W, 24.0),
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
        let top_zone = Rect::from_min_size(island.min, vec2(island.width(), 38.0_f32.min(island.height())));

        let mut just_stopped_moving = false;
        if self.moving {
            if let Some((cx, cy)) = platform::cursor_pos() {
                platform::move_popup(cx - self.drag_offset.0, cy - self.drag_offset.1);
            }
            ctx.set_cursor_icon(egui::CursorIcon::Move);
            ctx.request_repaint();
            if ctx.input(|i| i.pointer.primary_clicked()) {
                self.moving = false;
                just_stopped_moving = true;
            }
        }

        // Click outside the island = dismiss (disabled while moving with mouse).
        let clicked_outside = !self.moving
            && !just_stopped_moving
            && ctx.input(|i| {
                i.pointer.any_click() && i.pointer.interact_pos().map_or(false, |p| !island.contains(p))
            });
        if clicked_outside {
            self.close();
            return;
        }

        if std::env::var("LIZI_DEMO_BG").is_ok() {
            paint_demo_wallpaper(ctx);
        }

        let mut click = Click::None;
        let mut close_err = false;
        egui::Area::new(Id::new("island")).fixed_pos(pos2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            paint_glass(ui, island, r);
            if self.moving {
                ui.painter().rect_stroke(island, r, Stroke::new(1.5_f32, pal().blue.linear_multiply(0.85)));
            }

            let top_resp = ui.interact(top_zone, Id::new("island_top_move"), Sense::click_and_drag());
            if top_resp.double_clicked() {
                if self.moving {
                    self.moving = false;
                } else if let (Some((cx, cy)), Some((wx, wy))) = (platform::cursor_pos(), platform::window_pos()) {
                    self.moving = true;
                    self.drag_offset = (cx - wx, cy - wy);
                    ctx.request_repaint();
                }
            } else if !self.moving && top_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if !self.moving && top_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }

            ui.set_clip_rect(island.shrink(1.0));

            let content_w = target_w - pad.x * 2.0;
            let inner_rect = Rect::from_min_size(
                pos2((screen.width() - target_w) / 2.0 + pad.x, TOP_GAP + pad.y),
                vec2(content_w, if expanded { 2000.0 } else { PILL_H }),
            );
            let resp = ui.allocate_new_ui(UiBuilder::new().max_rect(inner_rect), |ui| {
                ui.set_width(content_w);
                match &phase {
                    Phase::Idle => Self::pill_row(ui, pal().muted, false, "Lizi", None),
                    Phase::Banner(_) => {
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(w, PILL_H), Layout::left_to_right(Align::Center), |ui| {
                            dot(ui, pal().green, false);
                            ui.label(RichText::new("Lizi is ready").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                crate::kit::kbd(ui, &config::voice_hotkey());
                                ui.label(RichText::new("voice").color(pal().muted).size(12.0));
                                crate::kit::kbd(ui, &config::act_hotkey());
                            });
                        });
                    }
                    Phase::Working { since, label } => {
                        let t = format!("{:.2} s", since.elapsed().as_secs_f64());
                        Self::pill_row(
                            ui,
                            pal().blue,
                            true,
                            label,
                            Some((&t, pal().frost(22), pal().muted)),
                        );
                        ui.ctx().request_repaint_after(Duration::from_millis(30));
                    }
                    Phase::Notice(text, _) => Self::pill_row(ui, pal().green, false, text, None),
                    Phase::Listening(since) => {
                        let level = self.shared.level();
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(w, PILL_H), Layout::left_to_right(Align::Center), |ui| {
                            dot(ui, pal().red, true);
                            ui.label(RichText::new("Listening…").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                chip(
                                    ui,
                                    &format!("{:.1} s", since.elapsed().as_secs_f32()),
                                    pal().frost(22),
                                    pal().muted,
                                );
                                voice_bars(ui, level);
                            });
                        });
                        ui.ctx().request_repaint_after(Duration::from_millis(30));
                    }
                    Phase::Error(msg) => {
                        ui.horizontal(|ui| {
                            dot(ui, pal().red, false);
                            ui.label(RichText::new("Something went wrong").strong());
                        });
                        ui.label(RichText::new(msg).color(pal().muted));
                        if crate::kit::button_kbd(ui, "Close", "Esc", crate::kit::Variant::Outline, true) {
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
