//! Wardlight: a desktop password manager and SSH manager.
//!
//! ```sh
//! cargo run --release                 # your vault in the platform data dir
//! cargo run --release -- --demo       # a throwaway demo vault (password: wardlight-demo)
//! WARDLIGHT_TITLEBAR=windows cargo run -- --demo   # preview another OS's title bar
//! wardlight import passwords.csv                  # merge a browser export (see cli.rs)
//! ```

mod backdrop;
mod biometric;
mod cli;
mod clip;
mod config;
mod demo;
mod keychain;
mod pick;
mod sleep;
mod state;
mod titlebar;
mod update;
mod ui;
mod util;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{
    App as GpuiApp, ExternalPaths, KeyBinding, Menu, MenuItem, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent, MouseMoveEvent,
    ParentElement, Render, ScrollWheelEvent, Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowDecorations,
    WindowOptions, canvas, div, point, prelude::FluentBuilder, px, rgb, rgba, size,
};
use lumen_gpui::LumenView;
use lumen_gpui::lumen_core::Mode;

use config::{Paths, ThemePref, WindowGeom};
use state::App;
use titlebar::{BarState, Variant};

struct Shell {
    panel: Entity<LumenView<App>>,
    variant: Variant,
    activity: Rc<Cell<Instant>>,
    /// Monotonic and wall-clock readings at the last tick, to notice sleep.
    clocks: (Instant, SystemTime),
    /// Last displayed whole-minute auto-lock readout (avoids 1-Hz idle repaints).
    last_lock_min: Option<u64>,
    /// Last saved window geometry (persisted when settled).
    last_geom: Option<WindowGeom>,
    _watch: Subscription,
    _timer: Task<()>,
    _quit: Subscription,
}

gpui::actions!(
    wardlight,
    [Quit, Hide, HideOthers, ShowAll, Minimize, CloseWindow, CheckForUpdates, OpenSettings, LockVault, NewItem, OpenGenerator, OpenPalette]
);

/// The macOS menu bar (and the shortcuts every Mac app has).
fn menus(cx: &mut GpuiApp) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    // No Edit menu: its ⌘C/⌘V key equivalents would take those keys before
    // lumen's text fields see them.
    cx.set_menus(vec![
        Menu {
            name: "Wardlight".into(),
            items: vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action("Lock Vault", LockVault),
                MenuItem::separator(),
                MenuItem::action("Hide Wardlight", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit Wardlight", Quit),
            ],
        },
        Menu {
            name: "Vault".into(),
            items: vec![
                MenuItem::action("New Item", NewItem),
                MenuItem::action("Generate Password…", OpenGenerator),
                MenuItem::action("Command Palette…", OpenPalette),
            ],
        },
        Menu { name: "Window".into(), items: vec![MenuItem::action("Minimize", Minimize), MenuItem::action("Close", CloseWindow)] },
    ]);
}

fn build_panel(app: App, window: &mut Window, cx: &mut GpuiApp) -> Entity<LumenView<App>> {
    let mode = match app.settings.theme {
        ThemePref::System => None,
        ThemePref::Light => Some(Mode::Light),
        ThemePref::Dark => Some(Mode::Dark),
    };
    let translucent = app.settings.translucent;
    backdrop::apply(window, translucent, mode.map(|m| m == Mode::Dark));
    cx.new(|cx| {
        let view = LumenView::new(app, ui::root, window, cx).look(ui::ward_look(Default::default(), translucent));
        // Translucent: lumen leaves its background clear and the shell paints
        // a see-through one over the blurred desktop.
        let view = if translucent { view.transparent() } else { view };
        match mode {
            Some(m) => view.mode(m),
            None => view,
        }
    })
}

impl Shell {
    fn new(app: App, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activity = app.activity.clone();
        biometric::set_parent(window);
        let last_geom = app.settings.window;
        let panel = build_panel(app, window, cx);
        let watch = Self::watch(&panel, window, cx);
        let timer = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(1000)).await;
                if this.update_in(cx, |shell, window, cx| shell.tick(window, cx)).is_err() {
                    break;
                }
            }
        });
        panel.read(cx).focus_handle().focus(window);
        // Quitting (⌘Q, the menu, the last window closing) locks first: the
        // vault and key are dropped and our clipboard copy is cleared.
        let quit = cx.on_app_quit(|shell, cx| {
            shell.panel.update(cx, |p, cx| p.update(cx, |app| app.lock()));
            async {}
        });
        Self {
            panel,
            variant: Variant::detect(),
            activity,
            clocks: (Instant::now(), SystemTime::now()),
            last_lock_min: None,
            last_geom,
            _watch: watch,
            _timer: timer,
            _quit: quit,
        }
    }

    fn watch(panel: &Entity<LumenView<App>>, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.observe_in(panel, window, |shell, panel, window, cx| {
            if panel.read(cx).state().theme_changed {
                shell.rebuild(window, cx);
            }
            if panel.read(cx).state().pick.is_some() {
                shell.pick(window, cx);
            }
            cx.notify();
        })
    }

    /// Runs a file dialog the view asked for. Dialogs run here, outside the
    /// lumen frame, on GPUI's foreground executor.
    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut req = None;
        self.panel.update(cx, |p, cx| p.update(cx, |app| req = app.pick.take()));
        let Some(req) = req else { return };
        let purpose = req.purpose;
        let task = pick::run(req);
        cx.spawn_in(window, async move |this, cx| {
            let path = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.panel.update(cx, |p, cx| p.update(cx, |app| app.picked = Some((purpose, path))));
                shell.panel.read(cx).focus_handle().focus(window);
            });
        })
        .detach();
    }

    /// The light/dark preference changed: LumenView pins its mode at
    /// construction, so move the state into a new view.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut taken = None;
        self.panel.update(cx, |p, cx| {
            p.update(cx, |app| {
                app.theme_changed = false;
                app.applied_theme = app.settings.theme;
                app.applied_translucent = app.settings.translucent;
                taken = Some(std::mem::replace(app, App::placeholder()));
            })
        });
        if let Some(app) = taken {
            self.panel = build_panel(app, window, cx);
            self._watch = Self::watch(&self.panel, window, cx);
            self.panel.read(cx).focus_handle().focus(window);
        }
    }

    /// Once a second: auto-lock, lock on sleep, clipboard clearing, updates, window geometry.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Persist window bounds when moved or resized (outside --demo).
        let is_demo = self.panel.read(cx).state().demo;
        if !is_demo && !window.is_maximized() && !window.is_fullscreen() {
            let b = window.bounds();
            let g = WindowGeom { x: f32::from(b.origin.x), y: f32::from(b.origin.y), width: f32::from(b.size.width), height: f32::from(b.size.height) };
            if g.width >= 380.0 && g.height >= 520.0 && self.last_geom != Some(g) {
                self.last_geom = Some(g);
                self.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        app.settings.window = Some(g);
                        app.save_settings();
                    })
                });
            }
        }
        let s = self.panel.read(cx).state();
        let auto = s.settings.check_updates && !s.demo;
        if s.updater.wants_tick(auto) {
            self.panel.update(cx, |p, cx| p.update(cx, |app| {
                app.updater.tick(auto);
            }));
        }
        if self.panel.read(cx).state().next_backup_at().is_some_and(|t| t <= wardlight_vault::time::now_ms()) {
            self.panel.update(cx, |p, cx| p.update(cx, |app| {
                app.auto_backup_if_due();
            }));
        }
        if let update::Status::Ready(path) = &self.panel.read(cx).state().updater.status {
            update::relaunch(path);
            cx.quit();
            return;
        }
        let (i0, w0) = self.clocks;
        let mono = i0.elapsed();
        let wall = SystemTime::now().duration_since(w0).unwrap_or_default();
        self.clocks = (Instant::now(), SystemTime::now());
        let slept = sleep::take() || wall > mono + Duration::from_secs(15);
        let s = self.panel.read(cx).state();
        let lock = s.is_open() && ((slept && s.settings.lock_on_sleep) || s.lock_in().is_some_and(|d| d.is_zero()));
        let clip_due = s.clip.status().is_some_and(|c| c.secs_left == 0);
        let clip_active = s.clip.status().is_some();
        let lock_in = s.lock_in();
        let lock_secs = lock_in.map(|d| d.as_secs());
        let lock_min = lock_secs.map(|sec| sec.div_ceil(60));
        let lock_tick = match lock_secs {
            Some(sec) if sec < 60 => true,
            Some(_) => lock_min != self.last_lock_min,
            None => false,
        };
        self.last_lock_min = lock_min;
        if lock || clip_due {
            self.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    if lock {
                        app.lock();
                    }
                    app.clip.tick();
                })
            });
        } else if clip_active || lock_tick {
            // Only repaint when the clipboard bar is active or the visible auto-lock text changed.
            self.panel.update(cx, |p, cx| p.refresh(cx));
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Lock immediately on the first frame after an OS sleep notification so
        // an unlocked vault is never painted on wake.
        if sleep::take() && self.panel.read(cx).state().settings.lock_on_sleep {
            self.panel.update(cx, |p, cx| p.update(cx, |app| app.lock()));
        }
        let s = self.panel.read(cx).state();
        let st = BarState {
            chrome: s.chrome,
            unlocked: s.is_open(),
            crumb: s.crumb(),
            narrow: window.viewport_size().width < px(680.),
            compact: window.viewport_size().width < px(1100.),
            translucent: s.applied_translucent,
        };
        let bg = if s.applied_translucent { rgba((s.chrome.bg << 8) | backdrop::alpha(s.chrome.dark)) } else { rgb(s.chrome.bg) };
        let (p1, p2) = (self.panel.clone(), self.panel.clone());
        let bar = titlebar::bar(
            self.variant,
            &st,
            window,
            move |window, cx| {
                p1.update(cx, |p, cx| p.update(cx, |app| app.palette = app.is_open()));
                p1.read(cx).focus_handle().focus(window);
            },
            move |_, cx| p2.update(cx, |p, cx| p.update(cx, |app| app.lock())),
        );
        let act = self.activity.clone();
        let act_keys = self.activity.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(bg)
            // Any input counts as activity for auto-lock.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let (a, b, c) = (act.clone(), act.clone(), act.clone());
                        window.on_mouse_event(move |_: &MouseMoveEvent, _, _, _| a.set(Instant::now()));
                        window.on_mouse_event(move |_: &MouseDownEvent, _, _, _| b.set(Instant::now()));
                        window.on_mouse_event(move |_: &ScrollWheelEvent, _, _, _| c.set(Instant::now()));
                    },
                )
                .absolute()
                .size_0(),
            )
            .capture_key_down(move |_: &KeyDownEvent, _, _| act_keys.set(Instant::now()))
            // A file dropped on the window goes to Backups → import.
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, window, cx| {
                let Some(path) = paths.paths().first().cloned() else { return };
                shell.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        if app.is_open() {
                            app.picked = Some((state::PickFor::BackupImport, Some(path)));
                            if let Some(o) = app.open_mut() {
                                o.section = state::Section::Backups;
                            }
                        }
                    })
                });
                shell.panel.read(cx).focus_handle().focus(window);
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|shell, _: &CheckForUpdates, _, cx| {
                shell.panel.update(cx, |p, cx| p.update(cx, |app| app.updater.check_now()));
            }))
            .on_action(cx.listener(|shell, _: &OpenSettings, _, cx| {
                shell.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        if let Some(o) = app.open_mut() {
                            o.section = state::Section::Settings;
                        }
                    })
                });
            }))
            .on_action(cx.listener(|shell, _: &LockVault, _, cx| {
                shell.panel.update(cx, |p, cx| p.update(cx, |app| app.lock()));
            }))
            .on_action(cx.listener(|shell, _: &NewItem, _, cx| {
                shell.panel.update(cx, |p, cx| {
                    p.update(cx, |app| ui::trigger_new(app))
                });
            }))
            .on_action(cx.listener(|shell, _: &OpenGenerator, _, cx| {
                shell.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        if app.is_open() {
                            let in_ed = app.open().is_some_and(|o| o.section == state::Section::Passwords && o.pw.draft.is_some());
                            app.generator.show(in_ed);
                        }
                    })
                });
            }))
            .on_action(cx.listener(|shell, _: &OpenPalette, window, cx| {
                shell.panel.update(cx, |p, cx| p.update(cx, |app| app.palette = app.is_open()));
                shell.panel.read(cx).focus_handle().focus(window);
            }))
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.panel.clone()))
            .when_some(titlebar::resize_edges(window), |d, edges| d.child(edges))
    }
}

impl App {
    /// A stand-in while the real state moves to a rebuilt view.
    fn placeholder() -> Self {
        App::new(Paths::in_dir(&std::env::temp_dir().join("wardlight-placeholder")), true)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("import") {
        std::process::exit(cli::run(&args[2..]));
    }
    let demo = args.iter().any(|a| a == "--demo");
    let vault_arg = args.iter().position(|a| a == "--vault").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    // Screenshot mode, demo only: `--demo --open hosts:write --theme light --translucent --window 1280x800`.
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let open_at = flag("--open").filter(|_| demo);
    let theme_arg = flag("--theme").filter(|_| demo);
    let import_arg = flag("--import").filter(|_| demo).map(PathBuf::from);
    let window_arg = flag("--window").filter(|_| demo).and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))
    });

    let paths = if demo {
        let dir = std::env::temp_dir().join(format!("wardlight-demo-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let paths = Paths::in_dir(&dir);
        let file = wardlight_vault::VaultFile::new(&paths.vault);
        if !file.exists() {
            // Cheaper KDF settings: this vault holds nothing real.
            let kdf = wardlight_vault::KdfParams { m_cost_kib: 16 * 1024, t_cost: 2, p_cost: 1 };
            let v = if args.iter().any(|a| a == "--empty") { wardlight_vault::Vault::default() } else { demo::vault() };
            if let Err(e) = file.create(demo::PASSWORD, kdf, &v) {
                eprintln!("wardlight: couldn't create the demo vault: {e}");
            }
        }
        demo::seed_ssh_dir(&paths.ssh);
        let translucent = args.iter().any(|a| a == "--translucent");
        if theme_arg.is_some() || translucent {
            let mut st = config::Settings::load(&paths.settings);
            if let Some(t) = &theme_arg {
                st.theme = if t == "light" { ThemePref::Light } else { ThemePref::Dark };
            }
            st.translucent |= translucent;
            let _ = st.save(&paths.settings);
        }
        paths
    } else if let Some(v) = vault_arg {
        let dir = v.parent().map(PathBuf::from).unwrap_or_default();
        Paths { vault: v, ssh: Paths::platform().ssh, ..Paths::in_dir(&dir) }
    } else {
        Paths::platform()
    };

    biometric::probe();
    sleep::install();
    let variant = Variant::detect();
    let saved_geom = if demo || window_arg.is_some() { None } else { config::Settings::load(&paths.settings).window };
    lumen_gpui::application().run(move |cx: &mut GpuiApp| {
        menus(cx);
        // One window: closing it quits (and locks).
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = match saved_geom {
            Some(g) if g.width >= 380.0 && g.height >= 520.0 => Bounds::new(point(px(g.x), px(g.y)), size(px(g.width), px(g.height))),
            _ => Bounds::centered(None, size(px(1280.), px(800.)), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Wardlight".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(12.))),
            }),
            // Linux: ask the compositor to let us draw the decorations.
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(380.), px(520.))),
            app_id: Some("wardlight".into()),
            ..Default::default()
        };
        let _ = variant;
        let window = cx.open_window(options, |window, cx| {
            let mut app = App::new(paths.clone(), demo);
            if let Some(o) = &open_at {
                let (section, extra) = o.split_once(':').unwrap_or((o.as_str(), ""));
                app.open_at = state::Section::ALL.into_iter().find(|s| s.slug().replace(' ', "-") == section || s.name().eq_ignore_ascii_case(section));
                app.auto_write = extra == "write";
                if let Some(q) = extra.strip_prefix("palette") {
                    app.palette = true;
                    app.palette_query = q.trim_start_matches('=').to_owned();
                }
                if extra == "generate" {
                    app.generator.show(false);
                }
                app.picked = import_arg.clone().map(|p| (state::PickFor::BackupImport, Some(p)));
                app.auto_unlock(demo::PASSWORD);
            }
            cx.new(|cx| Shell::new(app, window, cx))
        });
        match window {
            Err(e) => {
                eprintln!("wardlight: couldn't open a window: {e}");
                cx.quit();
            }
            // macOS may snap a new window into a remembered tile; screenshot
            // mode sets its size again once that has happened.
            Ok(handle) => {
                if let Some(sz) = window_arg {
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_millis(1200)).await;
                        let _ = handle.update(cx, |_, window, _| window.resize(sz));
                    })
                    .detach();
                }
            }
        }
        cx.activate(true);
    });
}
