//! The quick access window: the palette on its own, over other apps. It has
//! no vault of its own; the shell hands it rows and carries out its choices.

use lumen_gpui::lumen_core::input::CursorIcon;
use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Accent, Key, Mode, Token, Ui};

use super::palette::{self, Choice, Item, Row};
use crate::config::{AccentPref, LookPref};

pub const WIDTH: f32 = 680.0;
pub const MAX_LIST: f32 = 440.0;

/// Theme choices, copied from the app's settings.
#[derive(Clone, Copy)]
pub struct Dress {
    pub look: LookPref,
    pub accent: AccentPref,
}

impl Dress {
    pub fn put_on(self, ui: &mut Ui) {
        ui.set_look(super::ward_look(self.look, false));
        let want: Accent = super::accent(self.accent, ui.mode());
        if ui.accent() != want {
            ui.set_accent(want);
        }
    }
}

pub struct Quick {
    pub dress: Dress,
    pub query: String,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub focus: u8,
    pub terminal: &'static str,
    /// The query the rows are for; the shell refills them when it differs.
    pub answered: String,
    pub chosen: Option<(Item, Choice)>,
    pub dismissed: bool,
    /// Says so when the site in front has no login.
    pub nothing: Option<String>,
}

impl Quick {
    pub fn new(dress: Dress, terminal: &'static str, rows: Vec<Row>, nothing: Option<String>) -> Self {
        Self { dress, query: String::new(), rows, sel: 0, focus: 3, terminal, answered: String::new(), chosen: None, dismissed: false, nothing }
    }

    pub fn answer(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.answered = self.query.clone();
        self.sel = 0;
    }
}

pub fn view(ui: &mut Ui, q: &mut Quick) {
    q.dress.put_on(ui);
    let fill = if ui.mode() == Mode::Dark { ui.color(Token::Surface) } else { ui.color(Token::SurfaceRaised) };
    let line = ui.color(Token::BorderStrong);
    ui.begin(
        Style { width: Size::FILL, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        true,
        Some(Box::new(move |cx, r| cx.painter.rrect(r, Corners::all(16.0), fill, 1.0, line))),
    );
    let chosen = palette::panel(ui, &mut q.query, &mut q.focus, &mut q.sel, &q.rows, MAX_LIST, Some(q.nothing.as_deref().unwrap_or("Search logins and servers")), q.terminal);
    ui.end();
    // A test's window over somebody's work: their clicks aren't for it.
    if crate::drive::quiet() {
        return;
    }
    if let Some((i, c)) = chosen
        && let Some(r) = q.rows.get(i)
    {
        q.chosen = Some((r.item, c));
    }
    if ui.key_pressed(Key::Escape) {
        q.dismissed = true;
    }
}
