//! Wardlight's own primitives, drawn with lumen's layout and painter so they
//! follow the active look, light/dark mode and motion settings.
//!
//! One rule runs through them: amber light means *live* (an open session, a
//! running code, what Return will do). Everything else is quiet ink. Mono is
//! for text you would type into a terminal, and nothing else.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Mode, Rect, Sides, TextRole, Token, Ui, Vec2, vec2};

/// The light: lit lanterns, countdowns. For shapes, not small text on white.
pub fn core(ui: &Ui) -> Color {
    if ui.mode() == Mode::Dark { Color::hex(0xFFB547) } else { Color::hex(0xD98412) }
}

/// The light as text, readable on any of our surfaces.
pub fn lit_text(ui: &Ui) -> Color {
    if ui.mode() == Mode::Dark { Color::hex(0xFFC46B) } else { Color::hex(0x8F5200) }
}

/// The list column's fill, between the sidebar and the page.
pub fn list_fill(ui: &Ui, translucent: bool) -> Color {
    let c = if ui.mode() == Mode::Dark { Color::hex(0x141722) } else { Color::hex(0xF1F2F6) };
    if translucent { c.with_alpha(0.45) } else { c }
}

pub fn rim(ui: &Ui) -> Color {
    if ui.mode() == Mode::Dark { Color::hex(0xAEBBFF) } else { Color::hex(0x25306A) }
}

/// A one-line text leaf with an explicit style tweak.
pub fn text(ui: &mut Ui, s: impl Into<String>, role: TextRole, size: Option<f32>, color: Color) {
    let mut st = ui.text_style(role);
    if let Some(sz) = size {
        st.line_height = st.line_height * sz / st.size;
        st.size = sz;
    }
    ui.text_leaf(s, st, color, false, true, Style::default());
}

/// Secondary text: captions, metadata, hints.
pub fn small(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
    text(ui, s, TextRole::Body, Some(size.max(12.5)), color);
}

/// Text you would type: addresses, commands, fingerprints.
pub fn code(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
    text(ui, s, TextRole::Mono, Some(size), color);
}

/// Wrapping body text that fills the width.
pub fn para(ui: &mut Ui, s: impl Into<String>, color: Color) {
    let st = ui.text_style(TextRole::Body);
    ui.text_leaf(s, st, color, true, false, Style { width: Size::FILL, ..Style::default() });
}

/// A circle outline holding a letter or an icon. `on` (0..1) blends to the accent.
pub fn ring_glyph(ui: &mut Ui, letter: &str, icon: Option<&str>, size: f32, on: f32) {
    let line = ui.color(Token::Border);
    let acc = ui.color(Token::Accent);
    let stroke = line.mix(acc, on);
    let width = if size > 48.0 { 1.5 } else { 1.0 };
    ui.begin(
        Style { width: Size::Fixed(size), height: Size::Fixed(size), align: Align::Center, justify: Justify::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            cx.painter.circle(r.center(), r.width() / 2.0 - width / 2.0, Color::TRANSPARENT, width, stroke);
        })),
    );
    let fg = ui.color(Token::TextSecondary).mix(acc, on);
    match icon {
        Some(name) => {
            ui.icon_leaf(name, (size * 0.42).round(), fg);
        }
        None => {
            let mut st = ui.text_style(TextRole::BodyStrong);
            st.size = (size * 0.4).round();
            st.line_height = st.size * 1.2;
            ui.text_leaf(letter.to_owned(), st, fg, false, false, Style::default());
        }
    }
    ui.end();
}

/// A button with its shortcut, e.g. `Copy  C`. Returns true when clicked.
/// The label is shown with a capital; `esc` isn't worth a hint.
pub fn key_chip(ui: &mut Ui, key: &str, label: &str, primary: bool) -> bool {
    key_chip_state(ui, key, label, primary, false)
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Like [`key_chip`], briefly showing `✓ Copied` when `copied` is true.
pub fn key_chip_copied(ui: &mut Ui, key: &str, label: &str, primary: bool, copied: bool) -> bool {
    if copied { key_chip_state(ui, key, "✓ copied", primary, true) } else { key_chip_state(ui, key, label, primary, false) }
}

fn key_chip_state(ui: &mut Ui, key: &str, label: &str, primary: bool, success: bool) -> bool {
    button(ui, ("key_chip", key, label), None, label, key, primary, success)
}

/// Wardlight's button. Amber is for the one thing Return does.
pub fn button(ui: &mut Ui, id: impl std::hash::Hash, icon: Option<&str>, label: &str, key: &str, primary: bool, success: bool) -> bool {
    let id = ui.make_id(id);
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.12, 0.2, Ease::Out);
    let down = ui.fade(id, 1, ix.pressed, 0.06, 0.16, Ease::Out);
    let (fill, border, fg) = if primary {
        let (a, h) = (ui.color(Token::Accent), ui.color(Token::AccentHover));
        (a.mix(h, hover), Color::TRANSPARENT, ui.color(Token::AccentForeground))
    } else {
        let c = ui.color(Token::SurfaceRaised);
        (c.over(ui.color(Token::Hover).multiply_alpha(hover)), ui.color(Token::Border), ui.color(Token::Foreground))
    };
    let fg = if success && !primary { ui.color(Token::Success) } else { fg };
    ui.begin(
        Style { dir: Dir::Row, height: Size::Fixed(32.0), pad: Sides::xy(12.0, 0.0), gap: 8.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            let r = r.expand(-0.5 * down);
            cx.painter.rrect(r, Corners::all(9.0), fill.multiply_alpha(1.0 - 0.10 * down), 1.0, border);
        })),
    );
    if let Some(i) = icon {
        ui.icon_leaf(i, 15.0, fg);
    }
    let mut st = ui.text_style(TextRole::BodyStrong);
    st.size = 13.5;
    st.line_height = 18.0;
    ui.text_leaf(capital(label), st, fg, false, false, Style::default());
    if !key.is_empty() && key != "esc" {
        let mut st = ui.text_style(TextRole::Body);
        st.size = 12.5;
        st.line_height = 18.0;
        ui.text_leaf(key.to_owned(), st, fg.multiply_alpha(if primary { 0.62 } else { 0.55 }), false, false, Style::default());
    }
    ui.end();
    ix.clicked
}

/// A tooltip, for controls that are only a picture.
pub fn tip(ui: &mut Ui, id: lumen_gpui::lumen_core::Id, text: &str, shortcut: Option<String>) {
    if !text.is_empty() {
        ui.tooltip_for(id, lumen_gpui::lumen_core::ui::TooltipSpec { text: text.into(), shortcut, placement: lumen_gpui::lumen_core::ui::Placement::Bottom, gap: 6.0 });
    }
}

/// A quiet square button with only an icon. `hint` names it on hover.
pub fn icon_button(ui: &mut Ui, id: impl std::hash::Hash, icon: &str, hint: &str) -> bool {
    icon_button_in(ui, id, icon, hint, false)
}

/// The same with a surface behind it, for placing over a scene.
pub fn icon_button_in(ui: &mut Ui, id: impl std::hash::Hash, icon: &str, hint: &str, raised: bool) -> bool {
    let id = ui.make_id(("icon_button", id));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let hov = ui.color(Token::Hover);
    let (fill, border) = if raised { (ui.color(Token::SurfaceRaised), ui.color(Token::Border)) } else { (Color::TRANSPARENT, Color::TRANSPARENT) };
    let fg = ui.color(Token::TextSecondary).mix(ui.color(Token::Foreground), hover);
    ui.begin(
        Style { width: Size::Fixed(32.0), height: Size::Fixed(32.0), align: Align::Center, justify: Justify::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            cx.painter.rrect(r, Corners::all(9.0), fill, 1.0, border);
            cx.painter.rrect(r, Corners::all(9.0), hov.multiply_alpha(hover), 0.0, Color::TRANSPARENT);
        })),
    );
    ui.icon_leaf(icon, 16.0, fg);
    ui.end();
    tip(ui, id, hint, None);
    ix.clicked
}

/// True while a recent copy flash (1.3 s) is active; requests a repaint to clear it.
pub fn is_copied(ui: &mut Ui, state: Option<(&'static str, f64)>, key: &str) -> bool {
    let Some((k, at)) = state else { return false };
    if k != key {
        return false;
    }
    let left = 1.3 - (ui.time() - at);
    if left > 0.0 {
        ui.request_repaint_after(left.min(0.25));
        true
    } else {
        false
    }
}

/// 30 ticks in a ring. `lit` ticks (fractional) take `lit_color`, the rest
/// the border color. `shift` offsets the whole ring horizontally (shake).
pub fn tick_ring(ui: &mut Ui, size: f32, lit: f32, lit_color: Color, label: Option<String>, shift: f32) {
    let off = ui.color(Token::Border);
    let n = 30;
    ui.begin(
        Style { width: Size::Fixed(size), height: Size::Fixed(size), align: Align::Center, justify: Justify::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            let c = r.center() + vec2(shift, 0.0);
            let (r1, r2) = (r.width() * 0.36, r.width() * 0.47);
            let w = (size * 0.045).clamp(1.1, 3.2);
            for i in 0..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let dir = vec2(a.cos(), a.sin());
                let t = (lit - i as f32).clamp(0.0, 1.0);
                let col = off.mix(lit_color, t);
                cx.painter.polyline(&[c + dir * r1, c + dir * r2], w, col);
            }
        })),
    );
    if let Some(l) = label {
        let col = ui.color(Token::TextSecondary);
        text(ui, l, TextRole::BodyStrong, Some(if size >= 60.0 { 19.0 } else { 13.0 }), col);
    }
    ui.end();
}

/// A meter of dithered blocks: `on` of `n` blocks filled with a 2-px checker
/// of `color`, the rest the track color.
pub fn dither_meter(ui: &mut Ui, n: usize, on: usize, color: Color, block: Vec2) {
    let track = ui.color(Token::Track);
    let w = n as f32 * (block.x + 2.0) - 2.0;
    ui.leaf(
        Style::default(),
        vec2(w, block.y),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            for i in 0..n {
                let x0 = r.min.x + i as f32 * (block.x + 2.0);
                let cell = Rect::from_min_size(vec2(x0, r.min.y), block);
                if i < on {
                    dither(cx.painter, cell, color);
                } else {
                    cx.painter.rect(cell, track);
                }
            }
        })),
    );
}

/// Fills `r` with a 50% checker of 2-px squares.
pub fn dither(p: &mut lumen_gpui::lumen_core::paint::Painter, r: Rect, color: Color) {
    let s = 2.0;
    let mut y = r.min.y;
    let mut row = 0;
    while y < r.max.y {
        let mut x = r.min.x + if row % 2 == 0 { 0.0 } else { s };
        while x < r.max.x {
            let cell = Rect { min: vec2(x, y), max: vec2((x + s).min(r.max.x), (y + s).min(r.max.y)) };
            p.rect(cell, color);
            x += 2.0 * s;
        }
        y += s;
        row += 1;
    }
}

/// The page beside the list: fills the rest.
pub fn panel<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let fill = ui.color(Token::Surface);
    ui.begin(
        Style { width: Size::FILL, height: Size::FILL, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| cx.painter.rect(r, fill))),
    );
    let out = f(ui);
    ui.end();
    out
}

/// The list column between the sidebar and the page.
pub fn list_column<R>(ui: &mut Ui, width: Option<f32>, translucent: bool, f: impl FnOnce(&mut Ui) -> R) -> R {
    let fill = list_fill(ui, translucent);
    let line = ui.color(Token::BorderSubtle);
    // Without a sidebar the list sits under the window's buttons.
    let top = if width.is_none() && cfg!(target_os = "macos") { 42.0 } else { 14.0 };
    ui.begin(
        Style {
            width: width.map_or(Size::FILL, Size::Fixed),
            height: Size::FILL,
            pad: Sides { left: 10.0, right: 10.0, top, bottom: 0.0 },
            ..Style::default()
        },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| {
            cx.painter.rect(r, fill);
            cx.painter.rect(Rect { min: r.min, max: vec2(r.min.x + 1.0, r.max.y) }, line);
            cx.painter.rect(Rect { min: vec2(r.max.x - 1.0, r.min.y), max: r.max }, line);
        })),
    );
    let out = f(ui);
    ui.end();
    out
}

/// A heading over a run of list rows, with an optional note on the right.
pub fn list_group(ui: &mut Ui, title: &str, right: &str) {
    let c = ui.color(Token::TextMuted);
    ui.row().fill_width().pad(Sides { left: 10.0, right: 10.0, top: 14.0, bottom: 5.0 }).align(Align::Center).show(|ui| {
        text(ui, title, TextRole::BodyStrong, Some(12.5), c);
        ui.spacer();
        if !right.is_empty() {
            small(ui, right, 12.5, c);
        }
    });
}

/// A label/value/actions row with a hairline on top (the detail view's rows).
pub fn kv_row(ui: &mut Ui, key: &str, value: impl FnOnce(&mut Ui), actions: impl FnOnce(&mut Ui)) {
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        Style {
            dir: Dir::Row,
            width: Size::FILL,
            min: vec2(0.0, 56.0),
            pad: Sides::xy(0.0, 12.0),
            gap: 16.0,
            align: Align::Center,
            ..Style::default()
        },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line))),
    );
    let label = ui.color(Token::TextSecondary);
    ui.column().width(116.0).show(|ui| text(ui, capital(key), TextRole::Body, Some(14.0), label));
    ui.column().fill_width().gap(6).show(value);
    ui.row().gap(6).align(Align::Center).show(actions);
    ui.end();
}

/// Heading for sidebar groups.
pub fn group_label(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::TextMuted);
    ui.row().pad(Sides { left: 10.0, right: 10.0, top: 18.0, bottom: 5.0 }).show(|ui| text(ui, s, TextRole::BodyStrong, Some(12.5), c));
}

/// The Wardlight shield, drawn with the painter (flat: rim stroke + keyhole).
/// `scale` is pixels per mark unit (the mark is designed on a 64 grid).
pub fn paint_mark(p: &mut lumen_gpui::lumen_core::paint::Painter, center: Vec2, scale: f32, rim: Color, core: Color, alpha: f32) {
    paint_shield(p, center, scale, rim.multiply_alpha(alpha));
    paint_keyhole(p, center, scale, core.multiply_alpha(alpha));
}

/// Just the shield's rim.
pub fn paint_shield(p: &mut lumen_gpui::lumen_core::paint::Painter, center: Vec2, scale: f32, rim: Color) {
    let at = |x: f32, y: f32| center + vec2((x - 32.0) * scale, (y - 32.0) * scale);
    let mut pts = Vec::with_capacity(80);
    let cubic = |pts: &mut Vec<Vec2>, p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32)| {
        for i in 1..=14 {
            let t = i as f32 / 14.0;
            let u = 1.0 - t;
            let x = u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p3.0;
            let y = u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p3.1;
            pts.push(at(x, y));
        }
    };
    pts.push(at(32.0, 6.0));
    cubic(&mut pts, (32.0, 6.0), (39.0, 9.5), (46.0, 11.0), (53.0, 11.5));
    pts.push(at(53.0, 29.0));
    cubic(&mut pts, (53.0, 29.0), (53.0, 43.0), (44.0, 52.5), (32.0, 58.0));
    cubic(&mut pts, (32.0, 58.0), (20.0, 52.5), (11.0, 43.0), (11.0, 29.0));
    pts.push(at(11.0, 11.5));
    cubic(&mut pts, (11.0, 11.5), (18.0, 11.0), (25.0, 9.5), (32.0, 6.0));
    // Overlap the first segment so the stroke's closing joint has no notch.
    pts.push(at(33.05, 6.52));
    p.polyline(&pts, 5.0 * scale, rim);
}

/// The keyhole: a disc and a trapezoid stem.
pub fn paint_keyhole(p: &mut lumen_gpui::lumen_core::paint::Painter, center: Vec2, scale: f32, k: Color) {
    let at = |x: f32, y: f32| center + vec2((x - 32.0) * scale, (y - 32.0) * scale);
    p.circle(at(32.0, 28.0), 7.0 * scale, k, 0.0, Color::TRANSPARENT);
    let quad = [at(28.4, 33.0), at(35.6, 33.0), at(37.8, 43.0), at(26.2, 43.0)];
    p.mesh(&quad.map(|v| (v, k)), &[0, 1, 2, 0, 2, 3]);
    // Meshes have hard edges; a line on top smooths them.
    p.polyline(&[quad[0], quad[3], quad[2], quad[1]], 1.0, k);
}

/// What sits inside a ward's shield.
#[derive(Clone, Copy)]
pub enum WardCore {
    Keyhole,
    Icon(&'static str),
}

/// The ward illustration (v2-illustrations): 30 ticks around the shield.
/// `lit` ticks (fractional) take `lit_color`; `on` 0..1 blends the shield
/// and core from unlit gray to the accent and amber.
pub fn ward(ui: &mut Ui, size: f32, lit: f32, lit_color: Color, on: f32, core_kind: WardCore) {
    // Border is translucent; the shield's stroke overlaps itself at its
    // corners and closing joint, which would paint those spots twice.
    // Flatten it onto the background first.
    let off = ui.color(Token::Background).over(ui.color(Token::Border));
    let rim_c = off.mix(rim(ui), on);
    let core_c = off.mix(core(ui), on);
    let icon_c = off.mix(ui.color(Token::Accent), on);
    let heavy = size > 120.0;
    ui.begin(
        Style { width: Size::Fixed(size), height: Size::Fixed(size), align: Align::Center, justify: Justify::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            let c = r.center();
            let (r1, r2) = (size * 0.36, size * 0.47);
            let w = if heavy { 2.5 } else { 2.0 };
            for i in 0..30 {
                let a = i as f32 / 30.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let d = vec2(a.cos(), a.sin());
                let t = (lit - i as f32).clamp(0.0, 1.0);
                cx.painter.polyline(&[c + d * r1, c + d * r2], w, off.mix(lit_color, t));
            }
            let scale = size * 0.56 / 64.0;
            paint_shield(cx.painter, c, scale, rim_c);
            if matches!(core_kind, WardCore::Keyhole) {
                paint_keyhole(cx.painter, c, scale, core_c);
            }
        })),
    );
    if let WardCore::Icon(name) = core_kind {
        ui.icon_leaf(name, (size * 0.2).round(), icon_c);
    }
    ui.end();
}

/// Centered text that wraps (titles and descriptions under illustrations).
pub fn centered(ui: &mut Ui, s: impl Into<String>, role: TextRole, color: Color, max_w: f32) {
    let st = ui.text_style(role);
    let n = ui.text_leaf(s, st, color, true, false, Style { width: Size::FILL, max: vec2(max_w, f32::INFINITY), ..Style::default() });
    ui.set_text_align(n, lumen_text::TextAlign::Center);
}

/// An empty state: the unlit ward with a title and a line of help.
pub fn empty(ui: &mut Ui, size: f32, core_kind: WardCore, title: &str, desc: &str) {
    empty_actions(ui, size, core_kind, title, desc, |_| {});
}

/// An empty state with optional action chips below the description.
pub fn empty_actions(ui: &mut Ui, size: f32, core_kind: WardCore, title: &str, desc: &str, actions: impl FnOnce(&mut Ui)) {
    ui.column().fill_width().align(Align::Center).gap(8).pad(Sides::xy(16.0, 12.0)).show(|ui| {
        ward(ui, size, 0.0, Color::TRANSPARENT, 0.0, core_kind);
        let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
        ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).show(|ui| {
            centered(ui, title, TextRole::BodyStrong, fg, 320.0);
            if !desc.is_empty() {
                centered(ui, desc, TextRole::Body, sec, 320.0);
            }
        });
        ui.row().gap(8).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).align(Align::Center).show(actions);
    });
}

/// Centered max-width column inside a detail or settings panel so controls
/// never drift across ultra-wide windows.
pub fn panel_column(ui: &mut Ui, max_w: f32, pad: Sides, f: impl FnOnce(&mut Ui)) {
    ui.column().fill_width().align(Align::Center).pad(pad).show(|ui| {
        ui.begin(
            Style { width: Size::FILL, max: vec2(max_w, f32::INFINITY), ..Style::default() },
            None,
            Sense::NONE,
            CursorIcon::Default,
            false,
            None,
        );
        f(ui);
        ui.end();
    });
}

/// A link: blue, because amber is for what's live. Underlined on hover.
pub fn link(ui: &mut Ui, key: impl std::hash::Hash, label: &str, size: f32) -> bool {
    let id = ui.make_id(("link", key));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.08, 0.16, Ease::Out);
    let acc = if ui.mode() == Mode::Dark { Color::hex(0xB4C0FF) } else { Color::hex(0x33429A) };
    ui.begin(
        Style { dir: Dir::Row, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| {
            if hover > 0.01 {
                cx.painter.rect(Rect { min: vec2(r.min.x, r.max.y - 1.0), max: vec2(r.max.x, r.max.y) }, acc.multiply_alpha(hover));
            }
        })),
    );
    text(ui, label.to_owned(), TextRole::Body, Some(size), acc);
    ui.end();
    ix.clicked
}

/// Scrolls `scroll_key` so row `pos` (height `row_h`) stays within the viewport.
pub fn scroll_into_view(ui: &mut Ui, scroll_key: &str, item_id: impl std::hash::Hash, pos: usize, row_h: f32) {
    let sid = ui.scroll_id(scroll_key);
    let Some(sr) = ui.rect_of(sid) else { return };
    let vh = sr.height();
    if vh <= 1.0 {
        return;
    }
    let iid = ui.make_id(("item", item_id));
    if let Some(ir) = ui.rect_of(iid) {
        if ir.min.y < sr.min.y + 4.0 {
            ui.scroll_to(sid, (pos as f32 * row_h - 6.0).max(0.0));
        } else if ir.max.y > sr.max.y - 4.0 {
            ui.scroll_to(sid, ((pos + 1) as f32 * row_h - vh + 10.0).max(0.0));
        }
    } else {
        ui.scroll_to(sid, (pos as f32 * row_h - vh * 0.4).max(0.0));
    }
}

/// A subtle ghost chip (no border until hovered), matching the v2 sort control.
pub fn ghost_chip(ui: &mut Ui, key: &str, label: &str) -> bool {
    let id = ui.make_id(("ghost_chip", key, label));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.18, Ease::Out);
    let hov = ui.color(Token::Hover);
    let border = ui.color(Token::BorderSubtle).multiply_alpha(hover);
    let fg = ui.color(Token::TextMuted).mix(ui.color(Token::Foreground), hover);
    ui.begin(
        Style { dir: Dir::Row, height: Size::Fixed(24.0), pad: Sides::xy(7.0, 0.0), gap: 5.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(6.0), Color::TRANSPARENT.mix(hov, hover), 1.0, border))),
    );
    if !key.is_empty() {
        small(ui, key, 11.0, fg);
    }
    small(ui, label, 11.0, fg);
    ui.end();
    ix.clicked
}

/// Segmented control with track-relative pill animation (stays anchored on
/// window resize and sidebar collapse). Returns true when the value changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    segmented_sized(ui, value, options, false)
}

/// Compact segmented control for side panes and dense toolbars.
pub fn segmented_sm<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    segmented_sized(ui, value, options, true)
}

fn segmented_sized<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[(T, &str)], small: bool) -> bool {
    use lumen_gpui::lumen_core::theme::Elevation;
    let key: Vec<&str> = options.iter().map(|o| o.1).collect();
    let group = ui.make_id(("ward_segmented", small, key));
    let mo = ui.motion();
    let ids: Vec<_> = options.iter().map(|o| group.with(o.1)).collect();
    let old = *value;
    let mut ixs = Vec::with_capacity(options.len());
    for (i, &(v, _)) in options.iter().enumerate() {
        let ix = ui.interact(ids[i], Sense::CLICK, false);
        if ix.clicked {
            *value = v;
        }
        ixs.push(ix);
    }
    let changed = *value != old;
    let sel = options.iter().position(|o| o.0 == *value);
    let sel_id = sel.map(|i| ids[i]);
    let pressed_sel = sel.is_some_and(|i| ixs[i].pressed);
    let squeeze = ui.spring(group, 0, if pressed_sel { 1.0 } else { 0.0 }, if pressed_sel { mo.snappy } else { mo.bouncy });
    let dark = if ui.mode() == Mode::Dark { 1.0 } else { 0.0 };
    let track = ui.color(Token::Pressed);
    let pill = ui.color(Token::SurfaceRaised).over(Color::WHITE.with_alpha(0.12 * dark));
    let shadows = Elevation::Knob.shadows(dark, ui.color(Token::ShadowInk));
    let h = if small { 26.0 } else { 32.0 };
    let pad_x = if small { 9.0 } else { 12.0 };
    let radius = if small { 7.0 } else { 9.0 };
    let inner_r = radius - 2.0;
    let smooth = mo.smooth;
    let reduced = ui.reduced_motion();
    let anim_key = group.with("pill");

    let node = ui.begin(
        Style { dir: Dir::Row, height: Size::Fixed(h + 4.0), pad: Sides::all(2.0), gap: 0.0, align: Align::Center, ..Style::default() },
        Some(group),
        Sense::NONE,
        CursorIcon::Default,
        false,
        None,
    );
    ui.set_paint(
        node,
        Box::new(move |cx, r| {
            cx.painter.rrect(r, Corners::all(radius), track, 0.0, Color::TRANSPARENT);
            let Some(s) = sel_id.and_then(|id| cx.rects.get(&id).copied()) else { return };
            let rel_x = s.min.x - r.min.x;
            let (x, w) = if reduced {
                (rel_x, s.width())
            } else {
                let first = cx.anims.spring_state(anim_key, 0).is_none();
                let x = cx.anims.spring_from(anim_key, 0, rel_x, rel_x, smooth);
                let w = cx.anims.spring_from(anim_key, 1, s.width(), s.width(), smooth);
                if first { (rel_x, s.width()) } else { (x, w) }
            };
            let pr = Rect::from_xywh(r.min.x + x, s.min.y, w, s.height()).expand(-0.75 * squeeze);
            cx.painter.shadows(pr, Corners::all(inner_r), &shadows);
            cx.painter.rrect_unsnapped(pr, Corners::all(inner_r), [pill; 2], 0.0, Color::TRANSPARENT);
        }),
    );
    let mut ts = ui.text_style(TextRole::Body);
    if small {
        ts.size = 12.0;
        ts.line_height = 16.0;
    } else {
        ts.size = 13.0;
        ts.line_height = 18.0;
    }
    for (i, &(_, label)) in options.iter().enumerate() {
        let ix = ixs[i];
        let selected = sel == Some(i);
        let hv = ui.fade(ix.id, 1, ix.hovered && !selected, mo.hover_in, mo.hover_out, Ease::Linear);
        let st = ui.fade(ix.id, 2, selected, mo.selected, mo.selected, Ease::Out);
        let fg = ui.color(Token::TextSecondary).mix(ui.color(Token::Foreground), hv.max(st));
        let hover_fill = ui.color(Token::Hover).multiply_alpha(hv);
        ui.begin(
            Style {
                dir: Dir::Row,
                height: Size::FILL,
                min: vec2(if small { 34.0 } else { 44.0 }, 0.0),
                pad: Sides::xy(pad_x, 0.0),
                align: Align::Center,
                justify: Justify::Center,
                ..Style::default()
            },
            Some(ix.id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                if hover_fill.a > 0.0 {
                    cx.painter.rrect(r, Corners::all(inner_r), hover_fill, 0.0, Color::TRANSPARENT);
                }
            })),
        );
        ui.text_leaf(label.to_owned(), ts, fg, false, false, Style::default());
        ui.end();
    }
    ui.end();
    changed
}

/// The first item in a section lights the ward: ticks one after another
/// over 0.6 s, then the shield and keyhole. Returns false once it's done.
pub fn lighting(ui: &mut Ui, since: f64, core_kind: WardCore, title: &str) -> bool {
    let t = (ui.time() - since) as f32;
    if t > 1.4 {
        return false;
    }
    let p = if ui.reduced_motion() { 1.0 } else { (t / 0.6).min(1.0) };
    ui.request_repaint_after(1.0 / 60.0);
    let acc = ui.color(Token::Accent);
    ui.column().fill_width().align(Align::Center).gap(8).pad(Sides::xy(16.0, 12.0)).show(|ui| {
        ward(ui, 132.0, p * 30.0, acc, ((t - 0.45) / 0.25).clamp(0.0, 1.0), core_kind);
        let fg = ui.color(Token::Foreground);
        ui.row().pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).show(|ui| centered(ui, title, TextRole::BodyStrong, fg, 320.0));
    });
    true
}


/// `⌘X` on macOS, `Ctrl+X` elsewhere.
pub fn cmd(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl+{key}") }
}

/// Cubic ease-out entrance for the `n`th list row, shown since `since`.
pub fn appear(ui: &mut Ui, since: f64, n: usize) -> f32 {
    let t = (((ui.time() - since) as f32 - n.min(14) as f32 * 0.03) / 0.28).clamp(0.0, 1.0);
    let a = if ui.reduced_motion() { 1.0 } else { 1.0 - (1.0 - t).powi(3) };
    if a < 1.0 {
        ui.request_repaint_after(1.0 / 60.0);
    }
    a
}

/// The small light beside a server: lit, answering, no reply, or unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Lit,
    Up,
    Down,
    Unknown,
}

pub fn dot(ui: &mut Ui, d: Dot) {
    let (up, down, quiet) = (ui.color(Token::Success), ui.color(Token::Danger), ui.color(Token::TextMuted));
    let light = Color::hex(0xFFB547);
    ui.leaf(
        Style::default(),
        vec2(18.0, 18.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            let c = r.center();
            let none = Color::TRANSPARENT;
            match d {
                Dot::Lit => {
                    cx.painter.circle(c, 8.0, light.with_alpha(0.22), 0.0, none);
                    cx.painter.circle(c, 4.0, light, 0.0, none);
                }
                Dot::Up => cx.painter.circle(c, 4.0, up, 0.0, none),
                Dot::Down => cx.painter.circle(c, 4.25, none, 1.5, down),
                Dot::Unknown => cx.painter.circle(c, 4.25, none, 1.5, quiet.with_alpha(0.55)),
            }
        })),
    );
}

/// One list row: what `lead` draws, a title, a line under it and a note on
/// the right. `id` must be unique in the list. Returns true when clicked.
#[allow(clippy::too_many_arguments)]
pub fn item_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    lead: impl FnOnce(&mut Ui),
    title: &str,
    sub: &str,
    typed: bool,
    flag: Option<(&str, Color)>,
    selected: bool,
    appear: f32,
) -> bool {
    let id = ui.make_id(("item", id));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let sel = ui.fade(id, 1, selected, 0.14, 0.14, Ease::Out);
    let ink = ui.color(Token::TextSecondary);
    let (hov, sel_c) = (ink.with_alpha(0.07), ink.with_alpha(0.16));
    let offset = vec2(0.0, (1.0 - appear) * 8.0);
    ui.column().fill_width().layer(appear, offset).show(|ui| {
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(52.0), pad: Sides::xy(10.0, 0.0), gap: 12.0, align: Align::Center, ..Style::default() },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                let fill = Color::TRANSPARENT.mix(hov, hover).mix(sel_c, sel);
                cx.painter.rrect(r, Corners::all(10.0), fill, 0.0, Color::TRANSPARENT);
            })),
        );
        lead(ui);
        ui.column().fill_width().gap(1).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let mut st = ui.text_style(TextRole::BodyStrong);
            st.size = 14.0;
            st.line_height = 18.0;
            ui.text_leaf(title.to_owned(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
            if !sub.is_empty() {
                let c = ui.color(Token::TextSecondary);
                let mut ms = ui.text_style(if typed { TextRole::Mono } else { TextRole::Body });
                ms.size = if typed { 12.0 } else { 12.5 };
                ms.line_height = 17.0;
                ui.text_leaf(sub.to_owned(), ms, c, false, true, Style { width: Size::FILL, ..Style::default() });
            }
        });
        if let Some((f, c)) = flag {
            small(ui, f, 12.5, c);
        }
        ui.end();
    });
    ix.clicked
}

/// How strong a password is, in a word, with four bars.
pub fn strength_meter(ui: &mut Ui, pw: &str) {
    use wardlight_vault::generator::{self, Strength};
    let (on, color) = match generator::strength(pw) {
        Strength::VeryWeak => (1, ui.color(Token::Danger)),
        Strength::Weak => (1, ui.color(Token::Danger)),
        Strength::Fair => (2, lit_text(ui)),
        Strength::Strong => (3, ui.color(Token::Success)),
        _ => (4, ui.color(Token::Success)),
    };
    let on = if pw.is_empty() { 0 } else { on };
    let track = ui.color(Token::Track);
    ui.leaf(
        Style::default(),
        vec2(4.0 * 18.0 + 9.0, 5.0),
        None,
        Sense::NONE,
        CursorIcon::Default,
        Some(Box::new(move |cx, r| {
            for i in 0..4 {
                let x = r.min.x + i as f32 * 21.0;
                let c = if i < on { color } else { track };
                cx.painter.rrect(Rect { min: vec2(x, r.min.y), max: vec2(x + 18.0, r.max.y) }, Corners::all(2.5), c, 0.0, Color::TRANSPARENT);
            }
        })),
    );
}

/// A label above a field (dialogs).
pub fn field_label(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::TextSecondary);
    text(ui, capital(s), TextRole::Body, Some(13.0), c);
}

/// A flat tinted note with an icon: amber for cautions, red for danger.
pub fn note(ui: &mut Ui, icon: &str, text: impl Into<String>, danger: bool) {
    let tint = if danger { ui.color(Token::Danger) } else { core(ui) };
    let fill = tint.with_alpha(if ui.mode() == Mode::Dark { 0.13 } else { 0.11 });
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(12.0, 10.0), gap: 8.0, align: Align::Start, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(10.0), fill, 0.0, Color::TRANSPARENT))),
    );
    let ic = if danger { tint } else { ui.color(Token::TextSecondary) };
    ui.icon_leaf(icon, 14.0, ic);
    let sec = ui.color(Token::TextSecondary);
    let mut st = ui.text_style(TextRole::Body);
    st.size = 12.5;
    st.line_height = 18.0;
    ui.text_leaf(text, st, sec, true, false, Style { width: Size::FILL, ..Style::default() });
    ui.end();
}

/// A mono block on the background color (public keys, commands).
pub fn code_block(ui: &mut Ui, s: impl Into<String>) {
    let bg = ui.color(Token::Background);
    let line = ui.color(Token::BorderSubtle);
    let sec = ui.color(Token::TextSecondary);
    ui.begin(
        Style { width: Size::FILL, pad: Sides::xy(12.0, 10.0), ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(10.0), bg, 1.0, line))),
    );
    let mut st = ui.text_style(TextRole::Mono);
    st.size = 11.5;
    st.line_height = 18.0;
    ui.text_leaf(s, st, sec, true, false, Style { width: Size::FILL, ..Style::default() });
    ui.end();
}

/// Secondary text that wraps and fills the width.
pub fn wrap_text(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
    wrapped(ui, s, TextRole::Body, size.max(12.5), color);
}

/// Typed text (addresses, fingerprints) that wraps.
pub fn code_wrap(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
    wrapped(ui, s, TextRole::Mono, size, color);
}

fn wrapped(ui: &mut Ui, s: impl Into<String>, role: TextRole, size: f32, color: Color) {
    let mut st = ui.text_style(role);
    st.line_height = (st.line_height * size / st.size).round();
    st.size = size;
    ui.text_leaf(s, st, color, true, false, Style { width: Size::FILL, ..Style::default() });
}

#[cfg(test)]
mod tests {
    /// A misspelled icon name draws nothing, so check the ones we use.
    #[test]
    fn icons_exist() {
        let ts = lumen_text::TextSystem::new();
        for name in [
            "activity", "file-down", "map", "pencil", "trash-2", "play", "fingerprint", "user-round", "server", "sliders-horizontal", "download", "chevron-right", "chevron-left", "lock", "check", "copy", "plus", "x",
            "star", "star-off", "arrow-up-right", "key-round", "archive", "search", "wand-sparkles", "terminal", "arrow-right", "triangle-alert",
        ] {
            assert!(ts.icon_char(name).is_some(), "no icon called {name}");
        }
    }
}
