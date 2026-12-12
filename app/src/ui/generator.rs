//! The password generator (v2-generator): ⌘G anywhere, or "generate" in the
//! password editor, where "use this" fills the password field.

use lumen_gpui::lumen_core::widgets::Toast;
use lumen_gpui::lumen_core::{Align, Key, Sides, TextRole, Token, Ui, vec2};
use wardlight_vault::Hidden;
use wardlight_vault::generator::{self, PassphraseRules, PasswordRules, Recipe, Strength};

use super::kit;
use crate::state::App;

/// The generator's state. The rules stay for the session; the value is
/// regenerated whenever they change.
pub struct Generator {
    pub open: bool,
    /// 0 password, 1 passphrase.
    pub mode: u8,
    pub pw: PasswordRules,
    pub pp: PassphraseRules,
    pub value: Hidden,
    /// Opened from the password editor: "use this" fills the draft.
    pub for_draft: bool,
}

impl Default for Generator {
    fn default() -> Self {
        let mut g = Self { open: false, mode: 0, pw: PasswordRules::default(), pp: PassphraseRules::default(), value: Hidden::default(), for_draft: false };
        g.roll();
        g
    }
}

impl Generator {
    fn recipe(&self) -> Recipe {
        if self.mode == 1 { Recipe::Passphrase(self.pp.clone()) } else { Recipe::Password(self.pw.clone()) }
    }

    pub fn roll(&mut self) {
        self.value = generator::generate(&self.recipe());
    }

    pub fn show(&mut self, for_draft: bool) {
        self.open = true;
        self.for_draft = for_draft;
        self.roll();
    }
}

/// The value with digits and symbols colored, wrapping.
fn preview(ui: &mut Ui, s: &str, passphrase: bool) {
    let (fg, acc, core) = (ui.color(Token::Foreground), ui.color(Token::Accent), kit::core(ui));
    let mut st = ui.text_style(TextRole::Mono);
    st.size = 20.0;
    st.line_height = 28.0;
    let bg = ui.color(Token::Background);
    let line = ui.color(Token::BorderSubtle);
    ui.begin(
        lumen_gpui::lumen_core::layout::Style {
            dir: lumen_gpui::lumen_core::layout::Dir::Row,
            width: lumen_gpui::lumen_core::layout::Size::FILL,
            pad: Sides::xy(14.0, 12.0),
            wrap: true,
            ..Default::default()
        },
        None,
        lumen_gpui::lumen_core::ui::Sense::NONE,
        lumen_gpui::lumen_core::input::CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, lumen_gpui::lumen_core::math::Corners::all(10.0), bg, 1.0, line))),
    );
    if passphrase {
        ui.text_leaf(s.to_owned(), st, fg, true, false, lumen_gpui::lumen_core::layout::Style { width: lumen_gpui::lumen_core::layout::Size::FILL, ..Default::default() });
    } else {
        // Runs of the same class, so a 64-char password is a handful of leaves.
        let class = |c: char| if c.is_ascii_digit() { 1 } else if c.is_alphanumeric() { 0 } else { 2 };
        let mut run = String::new();
        let mut cur = None;
        let flush = |ui: &mut Ui, run: &mut String, k: Option<u8>| {
            if !run.is_empty() {
                let color = match k {
                    Some(1) => acc,
                    Some(2) => core,
                    _ => fg,
                };
                ui.text_leaf(std::mem::take(run), st, color, false, false, Default::default());
            }
        };
        for c in s.chars() {
            let k = class(c);
            if cur != Some(k) {
                flush(ui, &mut run, cur);
                cur = Some(k);
            }
            run.push(c);
        }
        flush(ui, &mut run, cur);
    }
    ui.end();
}

pub fn dialog(ui: &mut Ui, app: &mut App) {
    if !app.generator.open {
        return;
    }
    let g = &mut app.generator;
    let mut open = true;
    let mut changed = false;
    let mut copy = false;
    let mut use_it = false;
    ui.dialog("generator", &mut open).title("Generate").width(460.0).show(|ui| {
        ui.column().fill_width().gap(14).show(|ui| {
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                if kit::segmented(ui, &mut g.mode, &[(0, "Password"), (1, "Passphrase")]) {
                    changed = true;
                }
                ui.spacer();
                if kit::key_chip(ui, "␣", "again", false) {
                    changed = true;
                }
            });
            preview(ui, g.value.expose(), g.mode == 1);
            let bits = generator::recipe_bits(&g.recipe());
            let s = Strength::from_bits(bits);
            ui.row().gap(12).align(Align::Center).show(|ui| {
                let color = match s {
                    Strength::VeryWeak | Strength::Weak => ui.color(Token::Danger),
                    Strength::Fair => ui.color(Token::Warning),
                    _ => ui.color(Token::Success),
                };
                let on = ((bits / 15.0).round() as usize).clamp(1, 8);
                kit::dither_meter(ui, 8, on, color, vec2(9.0, 9.0));
                let muted = ui.color(Token::TextMuted);
                kit::mono(ui, format!("{} bits · {}", bits.round() as u32, s.label().to_lowercase()), 11.0, muted);
            });
            if g.mode == 0 {
                let mut len = g.pw.length as f32;
                if ui.slider("Length", &mut len, 8.0..=64.0).step(1.0).readout(format!("{}", g.pw.length)).width(f32::INFINITY).changed() {
                    g.pw.length = len.round() as usize;
                    changed = true;
                }
                ui.row().gap(6).wrap().show(|ui| {
                    for (label, v) in [
                        ("a–z", &mut g.pw.lower),
                        ("A–Z", &mut g.pw.upper),
                        ("0–9", &mut g.pw.digits),
                        ("!@#$%", &mut g.pw.symbols),
                        ("avoid Il1O0", &mut g.pw.avoid_ambiguous),
                    ] {
                        if ui.chip(label, v).changed() {
                            changed = true;
                        }
                    }
                });
            } else {
                let mut words = g.pp.words as f32;
                if ui.slider("Words", &mut words, 3.0..=10.0).step(1.0).readout(format!("{}", g.pp.words)).width(f32::INFINITY).changed() {
                    g.pp.words = words.round() as usize;
                    changed = true;
                }
                ui.row().gap(6).wrap().align(Align::Center).show(|ui| {
                    if ui.chip("Capitalize", &mut g.pp.capitalize).changed() {
                        changed = true;
                    }
                    if ui.chip("Add a number", &mut g.pp.include_number).changed() {
                        changed = true;
                    }
                    let mut sep = match g.pp.separator.as_str() {
                        "." => 1u8,
                        " " => 2,
                        "_" => 3,
                        _ => 0,
                    };
                    if kit::segmented_sm(ui, &mut sep, &[(0, "-"), (1, "."), (2, "space"), (3, "_")]) {
                        g.pp.separator = ["-", ".", " ", "_"][sep as usize].into();
                        changed = true;
                    }
                });
            }
            ui.row().fill_width().gap(8).align(Align::Center).show(|ui| {
                ui.spacer();
                if kit::key_chip(ui, "C", "copy", !g.for_draft) {
                    copy = true;
                }
                if g.for_draft && kit::key_chip(ui, "↵", "use this", true) {
                    use_it = true;
                }
            });
        });
    });
    if open && ui.shortcut(Key::Char(' ')) {
        changed = true;
    }
    if open && ui.shortcut(Key::Char('c')) {
        copy = true;
    }
    if open && g.for_draft && ui.key_pressed(Key::Enter) {
        use_it = true;
    }
    if changed {
        g.roll();
    }
    let value = g.value.expose().to_owned();
    if !open {
        g.open = false;
    }
    if copy {
        match app.copy(&value, "generated password") {
            Ok(()) => ui.toast(Toast::new("Copied").description("Cleared from the clipboard in a moment.")),
            Err(e) => ui.toast(Toast::new("Couldn't copy").description(e).danger()),
        }
    }
    if use_it {
        if let Some(d) = app.open_mut().and_then(|o| o.pw.draft.as_mut()) {
            *d.password = value;
        }
        app.generator.open = false;
    }
}
