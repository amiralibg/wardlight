//! Site marks for logins, from a font shipped with the app
//! (scripts/gen-brand-font.py). Nothing is ever fetched: asking a site for
//! its icon would tell it, and the network, what's in the vault.

use std::collections::HashMap;
use std::sync::LazyLock;

use lumen_gpui::lumen_core::layout::{Size, Style};
use lumen_gpui::lumen_core::math::Corners;
use lumen_gpui::lumen_core::ui::Sense;
use lumen_gpui::lumen_core::{Align, Color, Justify, TextRole, Ui, input::CursorIcon};
use lumen_text::FontFamily;
use wardlight_vault::Entry;

/// Makes the marks available to a view. Call once per lumen view.
pub fn load(ui: &mut Ui) {
    ui.text.add_font(FONT.to_vec());
    ui.text.set_family(FontFamily::Custom, Some("Wardlight Brands"));
}

const FONT: &[u8] = include_bytes!("../../../assets/icon/brands/brands.ttf");
const TABLE: &str = include_str!("../../../assets/icon/brands/brands.tsv");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub glyph: char,
    /// The brand's own color, for the tile.
    pub color: u32,
}

static MARKS: LazyLock<HashMap<&'static str, Mark>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    let rows = || TABLE.lines().map(|l| l.split('\t'));
    let mark = |code: &str, hex: &str| Some(Mark { glyph: char::from_u32(u32::from_str_radix(code, 16).ok()?)?, color: u32::from_str_radix(hex, 16).ok()? });
    // Slugs first: another brand's alias never takes over a name.
    for mut r in rows() {
        if let (Some(slug), Some(code), Some(hex)) = (r.next(), r.next(), r.next())
            && let Some(k) = mark(code, hex)
        {
            m.insert(slug, k);
        }
    }
    for mut r in rows() {
        let (Some(_), Some(code), Some(hex)) = (r.next(), r.next(), r.next()) else { continue };
        let Some(k) = mark(code, hex) else { continue };
        for name in r {
            m.entry(name).or_insert(k);
        }
    }
    m
});

/// Sites whose name and mark differ.
const ALSO: &[(&str, &str)] = &[
    ("mail.proton.me", "protonmail"),
    ("calendar.proton.me", "protoncalendar"),
    ("drive.proton.me", "protondrive"),
    ("steampowered.com", "steam"),
    ("steamcommunity.com", "steam"),
    ("ycombinator.com", "ycombinator"),
    ("t.me", "telegram"),
    ("mail.google.com", "gmail"),
    ("accounts.google.com", "google"),
    ("console.cloud.google.com", "googlecloud"),
    ("appleid.apple.com", "apple"),
    ("icloud.com", "icloud"),
    ("chatgpt.com", "openai"),
    ("npmjs.com", "npm"),
    ("booking.com", "bookingdotcom"),
];

fn key(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// The mark for a login: by its site, then by its title.
pub fn of(e: &Entry) -> Option<Mark> {
    find(e.domain(), &e.title)
}

fn find(domain: &str, title: &str) -> Option<Mark> {
    let domain = domain.to_ascii_lowercase();
    if !domain.is_empty() {
        for (site, slug) in ALSO {
            if domain == *site || domain.strip_suffix(site).is_some_and(|p| p.ends_with('.')) {
                return MARKS.get(slug).copied();
            }
        }
        // `console.hetzner.cloud` → hetzner; `news.bbc.co.uk` → bbc.
        let labels: Vec<&str> = domain.split('.').collect();
        let n = labels.len();
        if n >= 2 && labels.iter().any(|l| l.parse::<u8>().is_err()) {
            let second = labels[n - 2];
            let i = if n >= 3 && labels[n - 1].len() == 2 && ["co", "com", "org", "net", "ac", "gov"].contains(&second) { n - 3 } else { n - 2 };
            if let Some(m) = MARKS.get(key(labels[i]).as_str()) {
                return Some(*m);
            }
        }
        // A site with no mark: its title could name something else entirely
        // ("Steam" the café), so only trust a title without a site.
        return None;
    }
    MARKS.get(key(title).as_str()).copied()
}

/// A steady color for a login without a mark.
fn plain_color(name: &str) -> Color {
    const INKS: [u32; 8] = [0x3D5A98, 0x1F6F5C, 0x7A4B8F, 0x9A4A3C, 0x2F6F8F, 0x6B6A2E, 0x8A3F66, 0x4A5568];
    let h = name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
    Color::hex(INKS[h as usize % INKS.len()])
}

/// The tile next to a login: its site's mark on the site's color, or the
/// first letter.
pub fn tile(ui: &mut Ui, e: &Entry, size: f32) {
    tile_of(ui, of(e), &e.title, size);
}

pub fn tile_of(ui: &mut Ui, mark: Option<Mark>, title: &str, size: f32) {
    let fill = mark.map_or_else(|| plain_color(title), |m| Color::hex(m.color));
    // White marks on everything but the palest colors.
    let ink = if fill.contrast(Color::WHITE) >= 1.9 { Color::WHITE } else { Color::hex(0x171A24) };
    let edge = Color::rgba(1.0, 1.0, 1.0, 0.16);
    let radius = size * 0.26;
    ui.begin(
        Style { width: Size::Fixed(size), height: Size::Fixed(size), align: Align::Center, justify: Justify::Center, ..Style::default() },
        None,
        Sense::NONE,
        CursorIcon::Default,
        false,
        Some(Box::new(move |cx, r| {
            cx.painter.rrect(r, Corners::all(radius), fill, 0.0, Color::TRANSPARENT);
            cx.painter.rrect(r, Corners::all(radius), Color::TRANSPARENT, 0.5, edge);
        })),
    );
    let mut st = ui.text_style(TextRole::BodyStrong);
    let text = match mark {
        Some(m) => {
            st.family = FontFamily::Custom;
            st.weight = 400;
            st.size = (size * 0.56).round();
            m.glyph.to_string()
        }
        None => {
            st.size = (size * 0.44).round();
            title.chars().find(|c| c.is_alphanumeric()).map_or_else(|| "·".into(), |c| c.to_uppercase().collect())
        }
    };
    st.line_height = if mark.is_some() { st.size } else { st.size * 1.2 };
    st.tracking = 0.0;
    ui.text_leaf(text, st, ink, false, false, Style::default());
    ui.end();
}

/// The login's color as a tint for its header.
pub fn tint(e: &Entry) -> Color {
    let c = of(e).map_or_else(|| plain_color(&e.title), |m| Color::hex(m.color));
    // Black and gray brands would only look like dirt.
    let (hi, lo) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    if hi - lo < 0.08 { Color::hex(0x8492D8) } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slug(domain: &str, title: &str) -> Option<&'static str> {
        let m = find(domain, title)?;
        TABLE.lines().find(|l| l.contains(&format!("\t{:x}\t", m.glyph as u32))).and_then(|l| l.split('\t').next())
    }

    #[test]
    fn finds_marks_by_site_then_title() {
        for (domain, title, want) in [
            ("github.com", "", Some("github")),
            ("gist.github.com", "", Some("github")),
            ("console.hetzner.cloud", "", Some("hetzner")),
            ("mail.proton.me", "", Some("protonmail")),
            ("account.proton.me", "", Some("proton")),
            ("store.steampowered.com", "", Some("steam")),
            ("twitter.com", "", Some("x")),
            ("grafana.com", "", Some("grafana")),
            ("", "GitHub", Some("github")),
            ("", "My router", None),
            // The site decides, not the title.
            ("bank.example", "GitHub", None),
            ("192.168.1.1", "", None),
            ("localhost", "", None),
        ] {
            assert_eq!(slug(domain, title), want, "{domain} {title}");
        }
    }

    #[test]
    fn the_table_matches_the_font() {
        assert!(MARKS.len() > 3000);
        assert!(MARKS.values().all(|m| (0xFD000..0xFE000).contains(&(m.glyph as u32))));
    }
}
