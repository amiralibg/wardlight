//! The lumen side of Wardlight: everything under the title bar.

pub mod kit;
pub mod approve;
mod backups;
pub mod brands;
pub mod generator;
mod hosts;
mod keys;
pub mod palette;
mod passwords;
pub mod quick;
pub mod scene;
mod servers;
mod settings;
mod shell;
mod unlock;
mod update;

pub use settings::{BrowserDo, do_browser};
pub use hosts::{connect, keep_config as keep_ssh_config};

use lumen_gpui::lumen_core::{Accent, Color, Look, Mode, Token, Ui};

use crate::config::{AccentPref, LookPref};
use crate::state::{App, Phase, Section};

/// How much room the window has (the lumen demos' responsive pattern):
/// wide shows every pane, medium collapses the sidebar to an icon rail,
/// narrow shows one pane at a time with a back button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    Wide,
    Medium,
    Narrow,
}

impl Fit {
    pub fn of(ui: &Ui) -> Fit {
        let w = ui.screen_size().x;
        if w >= 1040.0 {
            Fit::Wide
        } else if w >= 680.0 {
            Fit::Medium
        } else {
            Fit::Narrow
        }
    }
}

impl Fit {
    pub fn sidebar(self) -> f32 {
        match self {
            Fit::Wide => 216.0,
            Fit::Medium => 92.0,
            Fit::Narrow => 0.0,
        }
    }

    /// The list column, or `None` when it has the window to itself.
    pub fn list(self) -> Option<f32> {
        match self {
            Fit::Wide => Some(330.0),
            Fit::Medium => Some(290.0),
            Fit::Narrow => None,
        }
    }

    /// What's left for the page. Worked out rather than measured: a measured
    /// width is the last frame's, and a window at rest draws no next one.
    pub fn page(self, ui: &Ui) -> f32 {
        ui.screen_size().x - self.sidebar() - self.list().unwrap_or(0.0)
    }
}

/// The base look in Wardlight's inks: night blue, and cool paper by day.
pub fn ward_look(pref: LookPref, translucent: bool) -> Look {
    let mut look = match pref {
        LookPref::Native => Look::native(),
        LookPref::Lumen => Look::lumen(),
        LookPref::Mac => Look::mac(),
        LookPref::Windows => Look::windows(),
        LookPref::Gnome => Look::gnome(),
    };
    // The Mac and Windows looks size controls for dense toolbars (24 pt
    // fields); Wardlight's forms want roomier ones, without making segmented
    // controls and selects feel bloated.
    let c = &mut look.control;
    for (i, min) in [26.0_f32, 32.0, 40.0].into_iter().enumerate() {
        c.height[i] = c.height[i].max(min);
        c.pad_x[i] = c.pad_x[i].max([9.0, 12.0, 16.0][i]);
        c.radius[i] = c.radius[i].max([6.0, 8.0, 10.0][i]);
    }
    if translucent {
        look.input.filled = 1.0;
    }
    // Ink, in three steps: sidebar, list (kit::list_fill), page.
    let ink = |v: u32, a: f32| Color::hex(v).with_alpha(a);
    let d = look.neutrals_mut(Mode::Dark);
    d.background = Color::hex(0x10121A);
    d.surface = Color::hex(0x181C28);
    d.surface_raised = Color::hex(0x202534);
    d.surface_muted = Color::hex(0x141722);
    d.inverse_surface = Color::hex(0x2A3043);
    d.inverse_foreground = Color::hex(0xEEF0F6);
    d.track = Color::hex(0x2B3142);
    d.control = if translucent { ink(0xC8D4FF, 0.07) } else { Color::hex(0x202534) };
    d.control_border = ink(0xC8D4FF, 0.16);
    d.border_subtle = ink(0xC8D4FF, 0.09);
    d.border = ink(0xC8D4FF, 0.16);
    d.border_strong = ink(0xC8D4FF, 0.24);
    d.foreground = Color::hex(0xEEF0F6);
    d.text_secondary = Color::hex(0xA9B0C3);
    d.text_muted = Color::hex(0x868EA4);
    let l = look.neutrals_mut(Mode::Light);
    l.background = Color::hex(0xE7E9F0);
    l.surface = Color::hex(0xFBFBFD);
    l.surface_raised = Color::hex(0xFFFFFF);
    l.surface_muted = Color::hex(0xF1F2F6);
    l.inverse_surface = Color::hex(0x171A24);
    l.inverse_foreground = Color::hex(0xEEF0F6);
    l.track = Color::hex(0xDCDFE8);
    l.control = if translucent { ink(0x1E2850, 0.05) } else { Color::hex(0xFFFFFF) };
    l.control_border = ink(0x1E2850, 0.18);
    l.border_subtle = ink(0x1E2850, 0.10);
    l.border = ink(0x1E2850, 0.18);
    l.border_strong = ink(0x1E2850, 0.26);
    l.foreground = Color::hex(0x171A24);
    l.text_secondary = Color::hex(0x4E5568);
    l.text_muted = Color::hex(0x646C82);
    look
}

fn accent(pref: AccentPref, _mode: Mode) -> Accent {
    match pref {
        // The light itself, in both modes.
        AccentPref::Ward => Accent::Custom(0xFFB547),
        AccentPref::Blue => Accent::Blue,
        AccentPref::Violet => Accent::Violet,
        AccentPref::Green => Accent::Green,
        AccentPref::Amber => Accent::Amber,
        AccentPref::Rose => Accent::Rose,
    }
}

fn apply_theme(ui: &mut Ui, app: &mut App) {
    ui.set_look(ward_look(app.settings.look, app.applied_translucent));
    let want = accent(app.settings.accent, ui.mode());
    if ui.accent() != want {
        ui.set_accent(want);
    }
    if app.settings.theme != app.applied_theme || app.settings.translucent != app.applied_translucent {
        app.theme_changed = true;
    }
    let hex = |c: Color| c.to_hex() & 0xFF_FFFF;
    let bg = ui.color(Token::Background);
    app.chrome = crate::state::Chrome {
        dark: ui.mode() == Mode::Dark,
        bg: hex(ui.color(Token::Background)),
        fg: hex(ui.color(Token::Foreground)),
        muted: hex(ui.color(Token::TextMuted)),
        line: hex(bg.over(ui.color(Token::BorderSubtle))),
        field: hex(bg.over(ui.color(Token::Border))),
        accent: hex(ui.color(Token::Accent)),
        ok: hex(ui.color(Token::Success)),
        core: hex(kit::core(ui)),
    };
}

/// The whole lumen view.
pub fn root(ui: &mut Ui, app: &mut App) {
    let probe = perf::start();
    root_inner(ui, app);
    perf::end(ui, probe);
}

/// `WARDLIGHT_PERF=1`: redraw continuously and print how long building a
/// frame takes (the lumen side; GPUI's layout and paint come on top).
mod perf {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use lumen_gpui::lumen_core::Ui;

    thread_local! {
        static ON: bool = std::env::var_os("WARDLIGHT_PERF").is_some();
        static SAMPLES: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    }

    pub fn start() -> Option<Instant> {
        ON.with(|on| on.then(Instant::now))
    }

    pub fn end(ui: &mut Ui, t: Option<Instant>) {
        let Some(t) = t else { return };
        let d = t.elapsed();
        ui.request_repaint_after(0.0);
        SAMPLES.with(|s| {
            let mut s = s.borrow_mut();
            s.push(d);
            if s.len() == 240 {
                s.sort();
                let avg = s.iter().sum::<Duration>() / s.len() as u32;
                eprintln!("frame build: avg {:.2} ms, p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms", ms(avg), ms(s[120]), ms(s[228]), ms(s[239]));
                s.clear();
            }
        });
    }

    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }
}

fn root_inner(ui: &mut Ui, app: &mut App) {
    apply_theme(ui, app);
    let now = ui.time();
    if app.poll(now) {
        ui.request_repaint_after(1.0 / 60.0);
    }
    let fit = Fit::of(ui);
    app.narrow = fit == Fit::Narrow;
    match app.phase {
        Phase::Onboarding(_) => unlock::create(ui, app),
        Phase::Locked(_) => unlock::unlock(ui, app),
        Phase::Open(_) => main(ui, app, fit),
    }
    for (title, text) in std::mem::take(&mut app.notices) {
        ui.toast(lumen_gpui::lumen_core::widgets::Toast::new(title).description(text).danger());
    }
    update::dialog(ui, app);
    if app.is_open() {
        generator::dialog(ui, app);
    }
}

fn main(ui: &mut Ui, app: &mut App, fit: Fit) {
    shortcuts(ui, app);
    let Some(section) = app.open().map(|o| o.section) else { return };
    ui.column().fill().show(|ui| {
        ui.row().fill().show(|ui| {
            shell::sidebar(ui, app, fit);
            match section {
                Section::Passwords => passwords::view(ui, app, fit),
                Section::SshKeys => keys::view(ui, app, fit),
                Section::SshHosts => hosts::view(ui, app, fit),
                Section::Backups => backups::view(ui, app, fit),
                Section::Settings => settings::view(ui, app),
            }
        });
        shell::narrow_nav(ui, app, fit);
        shell::clipboard(ui, app);
    });
    palette::view(ui, app, run_command);
}

/// Triggers "New item" for the active section (menu bar or ⌘N).
pub fn trigger_new(app: &mut App) {
    if !app.is_open() {
        return;
    }
    match app.open().map(|o| o.section) {
        Some(Section::SshKeys) => run_command(app, "new-key", 0.0),
        Some(Section::SshHosts) => run_command(app, "new-host", 0.0),
        _ => run_command(app, "new-entry", 0.0),
    }
}

fn run_command(app: &mut App, cmd: &str, now: f64) {
    let go = |app: &mut App, s| {
        if let Some(o) = app.open_mut() {
            o.section = s;
        }
    };
    match cmd {
        "go-passwords" => go(app, Section::Passwords),
        "go-keys" => go(app, Section::SshKeys),
        "go-hosts" => go(app, Section::SshHosts),
        "go-backups" => go(app, Section::Backups),
        "go-settings" => go(app, Section::Settings),
        "go-integrations" => {
            if let Some(o) = app.open_mut() {
                o.section = Section::Settings;
                o.prefs.tab = crate::state::SettingsTab::Integrations;
            }
        }
        "new-entry" => {
            go(app, Section::Passwords);
            passwords::new_entry(app);
        }
        "new-key" => keys::start_generate(app, now),
        "new-host" => hosts::new_host(app),
        "import-key" => keys::start_import(app),
        "generate" => {
            let in_editor = app.open().is_some_and(|o| o.section == Section::Passwords && o.pw.draft.is_some());
            app.generator.show(in_editor);
        }
        "export-backup" => backups::start_export(app),
        "import-backup" => backups::start_import(app),
        "check-updates" => app.updater.check_now(),
        "write-config" => {
            go(app, Section::SshHosts);
            if let Some(o) = app.open_mut() {
                o.hosts.auto_write = true;
            }
        }
        "lock" => app.lock(),
        _ => {}
    }
}

fn shortcuts(ui: &mut Ui, app: &mut App) {
    if ui.shortcut_pressed('k') {
        app.palette = !app.palette;
    }
    if ui.shortcut_pressed('g') {
        run_command(app, "generate", ui.time());
    }
    if ui.shortcut_pressed('l') {
        app.lock();
        return;
    }
    if ui.shortcut_pressed('n') {
        let now = ui.time();
        match app.open().map(|o| o.section) {
            Some(Section::SshKeys) => run_command(app, "new-key", now),
            Some(Section::SshHosts) => run_command(app, "new-host", now),
            _ => run_command(app, "new-entry", now),
        }
    }
    for s in Section::ALL {
        let ch = s.shortcut().chars().next().unwrap();
        if ui.shortcut_pressed(ch)
            && let Some(o) = app.open_mut()
        {
            o.section = s;
        }
    }
}
