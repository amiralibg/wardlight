//! Wardlight's own primitives, drawn with lumen's layout and painter so they
//! follow the active look, light/dark mode and motion settings. Flat colors
//! only.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Dir, Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Ease, Justify, Mode, Rect, Sides, TextRole, Token, Ui, Vec2, vec2};

/// The amber of the keyhole: used only for "live" things (codes, countdowns).
pub fn core(ui: &Ui) -> Color {
    if ui.mode() == Mode::Dark { Color::hex(0xFFB547) } else { Color::hex(0xE8822A) }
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

/// Mono, small: labels, metadata, key hints.
pub fn mono(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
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

/// A key hint chip, e.g. `C copy`. Clickable; returns true when clicked.
pub fn key_chip(ui: &mut Ui, key: &str, label: &str, primary: bool) -> bool {
    let id = ui.make_id(("key_chip", key, label));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.12, 0.2, Ease::Out);
    let (fill, border, fg, dim) = if primary {
        let a = ui.color(Token::Accent);
        (
            a.mix(ui.color(Token::AccentHover), hover),
            a,
            ui.color(Token::AccentForeground),
            ui.color(Token::AccentForeground).with_alpha(0.65),
        )
    } else {
        let h = ui.color(Token::Hover);
        (Color::TRANSPARENT.mix(h, hover), ui.color(Token::Border), ui.color(Token::TextSecondary), ui.color(Token::TextMuted))
    };
    ui.begin(
        Style { dir: Dir::Row, height: Size::Fixed(22.0), pad: Sides::xy(7.0, 0.0), gap: 6.0, align: Align::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(5.0), fill, 1.0, border))),
    );
    if !key.is_empty() {
        let mut st = ui.text_style(TextRole::Mono);
        st.size = 10.5;
        st.weight = 600;
        st.line_height = 14.0;
        ui.text_leaf(key.to_owned(), st, dim, false, false, Style::default());
    }
    let mut st = ui.text_style(TextRole::Mono);
    st.size = 10.5;
    st.weight = 500;
    st.line_height = 14.0;
    ui.text_leaf(label.to_owned(), st, fg, false, false, Style::default());
    ui.end();
    ix.clicked
}

/// 30 ticks in a ring. `lit` ticks (fractional) take `lit_color`, the rest
/// the border color. `shift` offsets the whole ring horizontally (shake).
pub fn tick_ring(ui: &mut Ui, size: f32, lit: f32, lit_color: Color, label: Option<String>, shift: f32) {
    let off = ui.color(Token::Border);
    let n = 30;
    let heavy = size > 80.0;
    ui.begin(
        Style { width: Size::Fixed(size), height: Size::Fixed(size), align: Align::Center, justify: Justify::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            let c = r.center() + vec2(shift, 0.0);
            let (r1, r2) = (r.width() * 0.36, r.width() * 0.47);
            let w = if heavy { 2.5 } else { 2.0 };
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
        mono(ui, l, if heavy { 15.0 } else { 11.0 }, col);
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

/// The detail panel: Surface fill with hairlines on its left and top edges, filling the rest.
pub fn panel<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let fill = ui.color(Token::Surface);
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        Style { width: Size::FILL, height: Size::FILL, margin_top: 2.0, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| {
            cx.painter.rect(r, fill);
            cx.painter.rect(Rect { min: r.min, max: vec2(r.min.x + 1.0, r.max.y) }, line);
            cx.painter.rect(Rect { min: r.min, max: vec2(r.max.x, r.min.y + 1.0) }, line);
        })),
    );
    let out = f(ui);
    ui.end();
    out
}

/// A label/value/actions row with a hairline on top (the detail view's rows).
pub fn kv_row(ui: &mut Ui, key: &str, value: impl FnOnce(&mut Ui), actions: impl FnOnce(&mut Ui)) {
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        Style {
            dir: Dir::Row,
            width: Size::FILL,
            min: vec2(0.0, 52.0),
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
    let muted = ui.color(Token::TextMuted);
    ui.column().width(112.0).show(|ui| mono(ui, key, 11.0, muted));
    ui.column().fill_width().gap(6).show(value);
    ui.row().gap(6).align(Align::Center).show(actions);
    ui.end();
}

/// Small mono caps heading for sidebar groups.
pub fn group_label(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::TextMuted);
    ui.row().pad(Sides { left: 10.0, right: 10.0, top: 14.0, bottom: 6.0 }).show(|ui| mono(ui, s.to_uppercase(), 10.5, c));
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
    ui.column().fill_width().align(Align::Center).gap(8).pad(Sides::xy(16.0, 12.0)).show(|ui| {
        ward(ui, size, 0.0, Color::TRANSPARENT, 0.0, core_kind);
        let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
        ui.column().fill_width().align(Align::Center).gap(4).pad(Sides { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 }).show(|ui| {
            centered(ui, title, TextRole::BodyStrong, fg, 320.0);
            if !desc.is_empty() {
                centered(ui, desc, TextRole::Body, sec, 320.0);
            }
        });
    });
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

/// What a list row shows on its left.
pub enum Glyph<'a> {
    Letter(&'a str),
    Icon(&'a str),
}

/// One list row: ring glyph, title, mono subtitle, a mono flag on the right.
/// `id` must be unique in the list. Returns true when clicked.
#[allow(clippy::too_many_arguments)]
pub fn item_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    glyph: Glyph,
    title: &str,
    sub: &str,
    flag: Option<(&str, Color)>,
    selected: bool,
    appear: f32,
) -> bool {
    let id = ui.make_id(("item", id));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.1, 0.2, Ease::Out);
    let sel = ui.fade(id, 1, selected, 0.14, 0.14, Ease::Out);
    let (hov, sel_c) = (ui.color(Token::Hover), ui.color(Token::Accent).with_alpha(0.10));
    let offset = vec2(0.0, (1.0 - appear) * 8.0);
    ui.column().fill_width().layer(appear, offset).show(|ui| {
        ui.begin(
            Style { dir: Dir::Row, width: Size::FILL, pad: Sides::xy(10.0, 8.0), gap: 11.0, align: Align::Center, ..Style::default() },
            Some(id),
            Sense::CLICK,
            CursorIcon::Pointer,
            false,
            Some(Box::new(move |cx, r| {
                let fill = Color::TRANSPARENT.mix(hov, hover).mix(sel_c, sel);
                cx.painter.rrect(r, Corners::all(10.0), fill, 0.0, Color::TRANSPARENT);
            })),
        );
        match glyph {
            Glyph::Letter(l) => ring_glyph(ui, l, None, 34.0, sel),
            Glyph::Icon(i) => ring_glyph(ui, "", Some(i), 34.0, sel),
        }
        ui.column().fill_width().gap(1).show(|ui| {
            let fg = ui.color(Token::Foreground);
            let st = ui.text_style(TextRole::BodyStrong);
            ui.text_leaf(title.to_owned(), st, fg, false, true, Style { width: Size::FILL, ..Style::default() });
            let muted = ui.color(Token::TextMuted);
            let mut ms = ui.text_style(TextRole::Mono);
            ms.size = 11.5;
            ms.line_height = 16.0;
            ui.text_leaf(sub.to_owned(), ms, muted, false, true, Style { width: Size::FILL, ..Style::default() });
        });
        if let Some((f, c)) = flag {
            mono(ui, f, 10.5, c);
        }
        ui.end();
    });
    ix.clicked
}

/// Dithered strength meter and bit count for a password or passphrase.
pub fn strength_meter(ui: &mut Ui, pw: &str) {
    use wardlight_vault::generator::{self, Strength};
    let bits = generator::estimate_bits(pw);
    let on = if pw.is_empty() { 0 } else { ((bits / 15.0).round() as usize).clamp(1, 8) };
    let color = match generator::strength(pw) {
        Strength::VeryWeak | Strength::Weak => ui.color(Token::Danger),
        Strength::Fair => ui.color(Token::Warning),
        _ => ui.color(Token::Success),
    };
    dither_meter(ui, 8, on, color, vec2(9.0, 9.0));
    let c = ui.color(Token::TextMuted);
    mono(ui, format!("{} bits", bits.round() as u32), 11.0, c);
}

/// A small mono label above a field (dialogs).
pub fn field_label(ui: &mut Ui, s: &str) {
    let c = ui.color(Token::TextMuted);
    mono(ui, s, 11.0, c);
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

/// Short form of a `SHA256:…` fingerprint for list rows.
pub fn short_fp(fp: &str) -> String {
    let body = fp.strip_prefix("SHA256:").unwrap_or(fp);
    let n = body.chars().count();
    if n <= 10 {
        return fp.to_owned();
    }
    let head: String = body.chars().take(4).collect();
    let tail: String = body.chars().skip(n - 3).collect();
    format!("SHA256:{head}…{tail}")
}

/// Mono text that wraps and fills the width.
pub fn mono_wrap(ui: &mut Ui, s: impl Into<String>, size: f32, color: Color) {
    let mut st = ui.text_style(TextRole::Mono);
    st.line_height = (st.line_height * size / st.size).round();
    st.size = size;
    ui.text_leaf(s, st, color, true, false, Style { width: Size::FILL, ..Style::default() });
}
