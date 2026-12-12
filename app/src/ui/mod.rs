//! The lumen side of Wardlight: everything under the title bar.

pub mod kit;
mod backups;
pub mod generator;
mod hosts;
mod keys;
mod palette;
mod passwords;
mod settings;
mod shell;
mod unlock;
mod update;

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

/// The base look with Wardlight's near-black dark canvas and cool light one.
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
    let d = look.neutrals_mut(Mode::Dark);
    d.background = Color::hex(0x030304);
    d.surface = Color::hex(0x0B0B0E);
    d.surface_raised = Color::hex(0x131317);
    d.surface_muted = Color::hex(0x0F0F12);
    d.track = Color::hex(0x1A1A1F);
    d.control = if translucent { Color::rgba(1.0, 1.0, 1.0, 0.055) } else { Color::hex(0x131317) };
    d.control_border = Color::rgba(1.0, 1.0, 1.0, 0.12);
    d.border_subtle = Color::rgba(1.0, 1.0, 1.0, 0.07);
    d.border = Color::rgba(1.0, 1.0, 1.0, 0.12);
    d.border_strong = Color::rgba(1.0, 1.0, 1.0, 0.20);
    d.text_secondary = Color::hex(0x959BAD);
    d.text_muted = Color::hex(0x80869B);
    let l = look.neutrals_mut(Mode::Light);
    l.background = Color::hex(0xECEEF3);
    l.surface = Color::hex(0xFFFFFF);
    l.surface_muted = Color::hex(0xF6F7FA);
    l.control = if translucent { Color::rgba(0.0, 0.0, 0.0, 0.045) } else { Color::hex(0xFFFFFF) };
    l.control_border = Color::rgba(0.0, 0.0, 0.0, 0.14);
    l.text_secondary = Color::hex(0x5B6072);
    l.text_muted = Color::hex(0x666B7C);
    look
}

fn accent(pref: AccentPref, mode: Mode) -> Accent {
    match pref {
        AccentPref::Ward => Accent::Custom(if mode == Mode::Dark { 0xAEBBFF } else { 0x25306A }),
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
        shell::status_bar(ui, app, fit);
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
