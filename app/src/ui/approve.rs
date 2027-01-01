//! The approval window: an app wants to use one of your SSH keys.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Key, Mode, Sides, TextRole, Token, Ui, vec2};

use super::quick::Dress;
use super::{kit, scene};
use crate::agent::{Answer, Prompt};

/// Shorter without the switch.
pub fn size(p: &Prompt) -> (f32, f32) {
    (420.0, if p.can_remember { 356.0 } else { 318.0 })
}

pub struct Approve {
    pub dress: Dress,
    pub prompt: Prompt,
    pub remember: bool,
    /// Ask for a fingerprint before saying yes.
    pub sensor: Option<&'static str>,
    /// Yes was pressed; the shell runs the fingerprint prompt.
    pub wants_finger: bool,
    pub checking: bool,
    pub error: Option<String>,
    /// When the window first drew.
    pub opened: Option<f64>,
    pub answer: Option<Answer>,
}

impl Approve {
    pub fn yes(&self) -> Answer {
        if self.remember && self.prompt.can_remember { Answer::UntilLock } else { Answer::Once }
    }
}

pub fn view(ui: &mut Ui, a: &mut Approve) {
    a.dress.put_on(ui);
    let fill = if ui.mode() == Mode::Dark { ui.color(Token::Surface) } else { ui.color(Token::SurfaceRaised) };
    let line = ui.color(Token::BorderStrong);
    let warm = if ui.mode() == Mode::Dark { 0.5 } else { 0.75 };
    ui.begin(
        Style { width: Size::FILL, height: Size::FILL, pad: Sides { left: 28.0, right: 28.0, top: 30.0, bottom: 22.0 }, align: Align::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| {
            cx.painter.rrect(r, Corners::all(18.0), fill, 1.0, line);
            scene::glow(cx.painter, vec2(r.center().x, r.min.y + 88.0), 190.0, 130.0, warm, |v| v);
        })),
    );
    // The ring is how long the app will wait.
    let core = kit::core(ui);
    kit::ward(ui, 116.0, a.prompt.left() * 30.0, core, 1.0, kit::WardCore::Keyhole);
    ui.request_repaint_after(1.0);
    let (fg, sec) = (ui.color(Token::Foreground), ui.color(Token::TextSecondary));
    ui.column().fill_width().align(Align::Center).gap(6).pad(Sides { left: 0.0, right: 0.0, top: 18.0, bottom: 20.0 }).show(|ui| {
        let mut st = ui.text_style(TextRole::Heading2);
        (st.size, st.line_height) = (21.0, 27.0);
        ui.text_leaf(a.prompt.title.clone(), st, fg, false, true, Style::default());
        kit::centered(ui, a.error.clone().unwrap_or_else(|| a.prompt.detail.clone()), TextRole::Body, if a.error.is_some() { ui.color(Token::Danger) } else { sec }, 350.0);
    });
    let (mut yes, mut no) = (false, false);
    ui.row().fill_width().gap(10).show(|ui| {
        ui.column().width(120.0).show(|ui| no = wide(ui, "Deny", None, false));
        let label = match a.sensor {
            Some(_) if a.checking => "Waiting…".to_owned(),
            Some(s) => s.to_owned(),
            None => "Allow".into(),
        };
        ui.column().fill_width().show(|ui| yes = wide(ui, &label, a.sensor.map(|_| "fingerprint"), true));
    });
    if a.prompt.can_remember {
        ui.row().gap(10).pad(Sides { left: 0.0, right: 0.0, top: 18.0, bottom: 0.0 }).align(Align::Center).show(|ui| {
            ui.switch("", &mut a.remember);
            kit::text(ui, format!("Don’t ask {} again until I lock", a.prompt.app), TextRole::Body, Some(13.5), sec);
        });
    }
    ui.end();
    if crate::drive::quiet() {
        return;
    }
    // A Return meant for the terminal must not approve what just appeared.
    let opened = *a.opened.get_or_insert(ui.time());
    let settled = ui.time() - opened > 0.8;
    if (yes || (settled && ui.key_pressed(Key::Enter))) && !a.checking {
        if a.sensor.is_some() {
            a.wants_finger = true;
        } else {
            a.answer = Some(a.yes());
        }
    }
    if no || ui.key_pressed(Key::Escape) || a.prompt.left() <= 0.0 {
        a.answer = Some(Answer::Deny);
    }
}

/// A full-width button, 42 pt tall.
fn wide(ui: &mut Ui, label: &str, icon: Option<&str>, primary: bool) -> bool {
    use lumen_gpui::lumen_core::layout::Dir;
    use lumen_gpui::lumen_core::{Ease, Justify};
    let id = ui.make_id(("wide", primary));
    let ix = ui.interact(id, Sense::CLICK, false);
    let hover = ui.fade(id, 0, ix.hovered, 0.12, 0.2, Ease::Out);
    let (fill, border, fg) = if primary {
        (ui.color(Token::Accent).mix(ui.color(Token::AccentHover), hover), Color::TRANSPARENT, ui.color(Token::AccentForeground))
    } else {
        (ui.color(Token::SurfaceRaised).over(ui.color(Token::Hover).multiply_alpha(hover)), ui.color(Token::Border), ui.color(Token::Foreground))
    };
    ui.begin(
        Style { dir: Dir::Row, width: Size::FILL, height: Size::Fixed(42.0), gap: 9.0, align: Align::Center, justify: Justify::Center, ..Style::default() },
        Some(id),
        Sense::CLICK,
        CursorIcon::Pointer,
        false,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(11.0), fill, 1.0, border))),
    );
    if let Some(i) = icon {
        ui.icon_leaf(i, 18.0, fg);
    }
    kit::text(ui, label, TextRole::BodyStrong, Some(14.0), fg);
    ui.end();
    ix.clicked
}
