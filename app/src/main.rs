//! Wardlight: a desktop password manager and SSH manager.
//!
//! ```sh
//! cargo run --release                 # your vault in the platform data dir
//! cargo run --release -- --demo       # a throwaway demo vault (password: wardlight-demo)
//! WARDLIGHT_TITLEBAR=windows cargo run -- --demo   # preview another OS's title bar
//! wardlight import passwords.csv                  # merge a browser export (see cli.rs)
//! ```

mod agent;
mod backdrop;
mod biometric;
mod browser;
mod cli;
mod clip;
mod config;
mod demo;
mod desktop;
mod drive;
mod enclave;
mod keychain;
mod live;
mod pick;
mod sleep;
mod state;
mod titlebar;
mod update;
mod ui;
mod util;

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    AnyWindowHandle, App as GpuiApp, ExternalPaths, KeyBinding, Menu, MenuItem, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent, MouseMoveEvent,
    ParentElement, Render, ScrollWheelEvent, Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowDecorations,
    WindowKind, WindowOptions, canvas, div, point, prelude::FluentBuilder, px, rgb, rgba, size,
};
use lumen_gpui::LumenView;
use lumen_gpui::lumen_core::Mode;

use agent::{Agent, Answer, Event};
use browser::{Act, Front};
use config::{Paths, ThemePref, WindowGeom};
use desktop::Call;
use state::App;
use wardlight_browser::server::Event as BrowserEvent;
use wardlight_browser::setup;
use titlebar::{BarState, Variant};
use ui::approve::Approve;
use ui::quick::Quick;

struct Shell {
    /// The agent's prompts waiting for the approval window, which shows one
    /// at a time.
    asks: VecDeque<agent::Prompt>,
    approve: Option<(AnyWindowHandle, Entity<LumenView<Approve>>, Subscription)>,
    quick: Option<(AnyWindowHandle, Entity<LumenView<Quick>>, Vec<Subscription>)>,
    /// Open quick access once the vault is unlocked, and put the main window
    /// away again if it was hidden.
    quick_next: Option<bool>,
    /// The site quick access was opened over.
    front: Option<Front>,
    /// Waiting for the browser to say what's in front, before the window
    /// opens over it.
    quick_wait: bool,
    /// What it said, kept while the vault is unlocked.
    quick_seen: Option<browser::Seen>,
    /// The browser to give the screen back to once the vault is open, and
    /// whether the main window was hidden.
    back_to: Option<(i32, bool)>,
    /// Demo: take any connected browser for the one in front.
    any_front: bool,
    /// The main window is off the screen.
    hidden: bool,
    desktop: desktop::Desktop,
    quick_key: config::QuickKey,
    _events: Vec<Task<()>>,
    /// The same ones the app has.
    live: live::Live,
    tunnels: live::Tunnels,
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
        let mut view = LumenView::new(app, ui::root, window, cx).look(ui::ward_look(Default::default(), translucent));
        ui::brands::load(view.ui());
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
    fn new(app: App, events: Option<UnboundedReceiver<Event>>, browsers: Option<UnboundedReceiver<BrowserEvent>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let quick_key = panel.read(cx).state().settings.quick_key;
        let (desktop, mut calls, error) = desktop::start(quick_key);
        panel.update(cx, |p, cx| p.update(cx, |app| app.quick_error = error));
        let mut tasks = vec![cx.spawn_in(window, async move |this, cx| {
            while let Some(c) = calls.next().await {
                if this.update_in(cx, |shell, window, cx| shell.call(c, window, cx)).is_err() {
                    break;
                }
            }
        })];
        if let Some(mut events) = events {
            tasks.push(cx.spawn_in(window, async move |this, cx| {
                while let Some(e) = events.next().await {
                    if this.update_in(cx, |shell, window, cx| shell.agent_event(e, window, cx)).is_err() {
                        break;
                    }
                }
            }));
        }
        if let Some(mut events) = browsers {
            tasks.push(cx.spawn_in(window, async move |this, cx| {
                while let Some(e) = events.next().await {
                    if this.update_in(cx, |shell, window, cx| shell.browser_event(e, window, cx)).is_err() {
                        break;
                    }
                }
            }));
        }
        // Closing the window puts it away; ssh can still ask for keys.
        if desktop::STAYS {
            let me = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = me.update(cx, |shell, _| shell.put_away(window));
                false
            });
        }
        // Quitting (⌘Q, the menu, the last window closing) locks first: the
        // vault and key are dropped and our clipboard copy is cleared.
        let quit = cx.on_app_quit(|shell, cx| {
            shell.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    app.lock();
                    // Closes the tunnels and removes the agent's socket.
                    app.tunnels.close_all();
                    app.agent = None;
                    app.browsers = Default::default();
                })
            });
            async {}
        });
        Self {
            asks: VecDeque::new(),
            approve: None,
            quick: None,
            quick_next: None,
            front: None,
            quick_wait: false,
            quick_seen: None,
            back_to: None,
            any_front: false,
            hidden: false,
            desktop,
            quick_key,
            _events: tasks,
            live: panel.read(cx).state().live.clone(),
            tunnels: panel.read(cx).state().tunnels.clone(),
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
            if panel.read(cx).state().is_open()
                && let Some(was_hidden) = shell.quick_next.take()
            {
                if was_hidden {
                    shell.put_away(window);
                }
                let s = panel.read(cx).state();
                let front = shell.quick_seen.take().and_then(|seen| s.browsers.front(seen, &s.open()?.vault));
                shell.open_quick(front, window, cx);
            }
            if panel.read(cx).state().is_open()
                && let Some((pid, was_hidden)) = shell.back_to.take()
            {
                if was_hidden {
                    shell.put_away(window);
                }
                desktop::give_back(pid);
            }
            if !panel.read(cx).state().browser_acts.is_empty() {
                let mut acts = Vec::new();
                panel.update(cx, |p, cx| p.update(cx, |app| acts = std::mem::take(&mut app.browser_acts)));
                shell.browser_acts(acts, window, cx);
            }
            // Locking takes the open request with it.
            if !panel.read(cx).state().is_open() {
                shell.close_quick(cx);
                for p in shell.asks.drain(..) {
                    p.answer(Answer::Deny);
                }
                if let Some((_, view, _)) = &shell.approve {
                    view.read(cx).state().prompt.answer(Answer::Deny);
                    shell.close_approve(cx);
                }
            }
            let want = panel.read(cx).state().settings.quick_key;
            if want != shell.quick_key {
                shell.quick_key = want;
                let error = shell.desktop.set_key(want).err();
                panel.update(cx, |p, cx| p.update(cx, |app| app.quick_error = error));
            }
            cx.notify();
        })
    }

    fn put_away(&mut self, window: &mut Window) {
        desktop::hide(window);
        self.hidden = true;
    }

    fn bring_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if drive::quiet() {
            self.hidden = false;
            return;
        }
        cx.activate(true);
        desktop::show(window);
        self.hidden = false;
        self.panel.read(cx).focus_handle().focus(window);
        self.panel.update(cx, |p, cx| p.refresh(cx));
    }

    /// `--demo --drive` (drive.rs).
    fn drive(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "quick" => self.call(Call::Quick, window, cx),
            "choose" => {
                let Some((_, view, _)) = &self.quick else { return };
                let n = arg.parse().unwrap_or(0);
                view.clone().update(cx, |v, cx| {
                    v.update(cx, |q| q.chosen = q.rows.get(n).map(|r| (r.item, ui::palette::Choice::Main)));
                });
            }
            "allow" | "deny" => {
                let Some((_, view, _)) = &self.approve else { return };
                view.clone().update(cx, |v, cx| v.update(cx, |a| a.answer = Some(if cmd == "allow" { a.yes() } else { Answer::Deny })));
            }
            "set-up" | "turn-off" => {
                let Some(b) = setup::Browser::ALL.into_iter().find(|b| b.name().eq_ignore_ascii_case(arg)) else { return };
                self.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        let what = if cmd == "set-up" { ui::BrowserDo::SetUp } else { ui::BrowserDo::Off };
                        if let Err(e) = ui::do_browser(app, b, what) {
                            eprintln!("wardlight: {e}");
                        }
                    })
                });
            }
            // "Open and fill" without opening it.
            "expect" => self.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    if let Some(id) = app.open().and_then(|o| o.vault.entries.iter().find(|e| e.title == arg)).map(|e| e.id) {
                        app.browsers.expect(id);
                    }
                })
            }),
            // Settings, logins: for pictures
            "show" => self.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    let (arg, y) = arg.split_once(" at ").unwrap_or((arg, ""));
                    app.settings_at = y.parse().ok();
                    let (sec, extra) = arg.split_once(':').unwrap_or((arg, ""));
                    if let Some(o) = app.open_mut() {
                        o.section = state::Section::ALL.into_iter().find(|s| s.slug() == sec).unwrap_or(o.section);
                        if o.section == state::Section::Settings {
                            let (tab_s, guide_s) = extra.split_once('+').unwrap_or((extra, ""));
                            if let Some(tab) = state::SettingsTab::from_slug(tab_s) {
                                o.prefs.tab = tab;
                            }
                            if !guide_s.is_empty() {
                                for g in ["ardia", "zen", "chrome", "ssh", "git", "import"] {
                                    if g == guide_s {
                                        o.prefs.guides.insert(g);
                                    }
                                }
                            }
                        }
                    }
                })
            }),
            "lock" => self.call(Call::Lock, window, cx),
            "unlock" => {
                self.panel.update(cx, |p, cx| p.update(cx, |app| app.auto_unlock(demo::PASSWORD)));
                // Unlocking finishes in a frame, and a covered window draws none.
                let (panel, began) = (self.panel.clone(), Instant::now());
                cx.spawn(async move |_, cx| {
                    let mut open = false;
                    while !open && began.elapsed() < Duration::from_secs(10) {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        let _ = panel.update(cx, |p, cx| {
                            p.update(cx, |app| {
                                app.poll(began.elapsed().as_secs_f64());
                                open = app.is_open();
                            })
                        });
                    }
                })
                .detach();
            }
            // add <title>|<user name>|<address>
            "add" => {
                let mut f = arg.split('|').map(str::to_owned);
                let mut e = wardlight_vault::Entry::new(f.next().unwrap_or_default());
                e.username = f.next().unwrap_or_default();
                e.url = f.next().unwrap_or_default();
                e.password = format!("pw-{}", e.username).into();
                self.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        if let Some(o) = app.open_mut() {
                            o.vault.entries.push(e);
                            app.persist();
                        }
                    })
                });
            }
            "state" => {
                let s = self.panel.read(cx).state();
                let quick = self.quick.as_ref().map(|(_, v, _)| {
                    let q = v.read(cx).state();
                    let rows: Vec<_> = q.rows.iter().map(|r| serde_json::json!([r.group, r.title, r.sub, r.fill])).collect();
                    serde_json::json!({ "rows": rows, "nothing": q.nothing })
                });
                let asks = self.approve.as_ref().map(|(_, v, _)| v.read(cx).state().prompt.title.clone());
                println!("{}", serde_json::json!({ "open": s.is_open(), "quick": quick, "asks": asks, "waiting": s.unlock_for, "copied": s.clip.status().is_some(), "fills": s.opens_and_fills, "browsers": s.browsers.pids() }));
            }
            _ => eprintln!("wardlight: don't know how to {cmd}"),
        }
    }

    fn call(&mut self, c: Call, window: &mut Window, cx: &mut Context<Self>) {
        match c {
            Call::Show => self.bring_back(window, cx),
            Call::Lock => self.panel.update(cx, |p, cx| p.update(cx, |app| app.lock())),
            Call::Quit => cx.quit(),
            Call::Quick if self.quick.is_some() => self.close_quick(cx),
            Call::Quick if self.quick_wait => {}
            Call::Quick => self.quick(window, cx),
        }
    }

    /// The shortcut: first ask the browser in front for its page, while it
    /// still is in front. It gets a moment, and then quick access opens
    /// without it.
    fn quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let front = if self.any_front { Some(None) } else { desktop::front_app().map(Some) };
        let mut asked = false;
        if let Some(pid) = front {
            self.panel.update(cx, |p, cx| p.update(cx, |app| asked = app.browsers.ask_front(pid)));
        }
        if !asked {
            return self.quick_go(window, cx);
        }
        self.quick_wait = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if shell.quick_wait {
                    shell.quick_go(window, cx);
                }
            });
        })
        .detach();
    }

    fn quick_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_wait = false;
        let mut seen = None;
        self.panel.update(cx, |p, cx| p.update(cx, |app| seen = app.browsers.take_seen()));
        let s = self.panel.read(cx).state();
        if let Some(o) = s.open() {
            let front = seen.and_then(|seen| s.browsers.front(seen, &o.vault));
            self.open_quick(front, window, cx);
        } else {
            self.quick_seen = seen;
            self.quick_next = Some(self.hidden);
            self.ask_to_unlock(window, cx);
        }
    }

    fn browser_event(&mut self, e: BrowserEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut acts = Vec::new();
        self.panel.update(cx, |p, cx| {
            p.update(cx, |app| match e {
                BrowserEvent::Joined(l) => app.browsers.joined(l.id, l.browser, l.pid, Box::new(l.clone())),
                BrowserEvent::Left(id) => app.browsers.left(id),
                BrowserEvent::Said(id, said) => {
                    let vault = match &app.phase {
                        state::Phase::Open(o) => Some(&o.vault),
                        _ => None,
                    };
                    acts = app.browsers.said(id, said, vault);
                }
            })
        });
        self.browser_acts(acts, window, cx);
        if self.quick_wait && self.panel.read(cx).state().browsers.front_ready() {
            self.quick_go(window, cx);
        }
    }

    fn browser_acts(&mut self, acts: Vec<Act>, window: &mut Window, cx: &mut Context<Self>) {
        for a in acts {
            match a {
                Act::Allow { link, browser } => {
                    let up = self.approve.as_ref().and_then(|(_, v, _)| v.read(cx).state().prompt.browser);
                    if up != Some(link) && self.asks.iter().all(|p| p.browser != Some(link)) {
                        self.asks.push_back(agent::Prompt::for_browser(link, browser.name()));
                        self.next_ask(cx);
                    }
                }
                Act::Unlock { who, pid } => {
                    self.back_to = Some((pid, self.hidden));
                    self.panel.update(cx, |p, cx| p.update(cx, |app| app.unlock_for = Some(who)));
                    self.ask_to_unlock(window, cx);
                }
                Act::Choose(front) => {
                    self.close_quick(cx);
                    self.open_quick(Some(front), window, cx);
                }
                // The person is at the computer, if not in our window.
                Act::Filled => self.activity.set(Instant::now()),
                Act::CopyInstead(id) => self.panel.update(cx, |p, cx| {
                    p.update(cx, |app| {
                        ui::palette::copy(app, ui::palette::Item::Entry(id), ui::palette::Choice::CopyPassword);
                    })
                }),
            }
        }
    }

    /// The lock screen, in front, with a fresh fingerprint prompt.
    fn ask_to_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_back(window, cx);
        self.panel.update(cx, |p, cx| {
            p.update(cx, |app| {
                if let state::Phase::Locked(f) = &mut app.phase {
                    f.bio_asked = false;
                }
            })
        });
    }

    fn agent_event(&mut self, e: Event, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            Event::Unlock { app: who } => {
                // It may have been unlocked, or given up, in the meantime.
                let s = self.panel.read(cx).state();
                if s.is_open() || !s.agent.as_ref().is_some_and(Agent::is_waiting) {
                    return;
                }
                self.panel.update(cx, |p, cx| p.update(cx, |app| app.unlock_for = Some(format!("{who} is waiting for an SSH key"))));
                self.ask_to_unlock(window, cx);
            }
            Event::Approve(p) => {
                self.asks.push_back(p);
                self.next_ask(cx);
            }
        }
    }

    fn dress(&self, cx: &Context<Self>) -> (ui::quick::Dress, Option<Mode>) {
        let s = &self.panel.read(cx).state().settings;
        let mode = match s.theme {
            ThemePref::System => None,
            ThemePref::Light => Some(Mode::Light),
            ThemePref::Dark => Some(Mode::Dark),
        };
        (ui::quick::Dress { look: s.look, accent: s.accent }, mode)
    }

    /// Shows the next approval, unless one is up or it was answered by an
    /// earlier one (git opens several connections at once).
    fn next_ask(&mut self, cx: &mut Context<Self>) {
        if self.approve.is_some() {
            return;
        }
        let Some(prompt) = self.asks.pop_front() else { return };
        let s = self.panel.read(cx).state();
        if s.agent.as_ref().is_some_and(|a| a.already_allowed(&prompt)) {
            prompt.answer(Answer::Once);
            return self.next_ask(cx);
        }
        let sensor = if s.settings.biometric { biometric::kind().map(|k| k.label()) } else { None };
        let (dress, mode) = self.dress(cx);
        let size = ui::approve::size(&prompt);
        let state = Approve { dress, remember: prompt.can_remember, prompt, sensor, wants_finger: false, checking: false, error: None, opened: None, answer: None };
        let Some((handle, view)) = small_window(state, ui::approve::view, size, 0.30, mode, cx) else { return };
        let watch = cx.observe(&view, |shell, view, cx| {
            let v = view.read(cx).state();
            if let Some(a) = v.answer {
                v.prompt.answer(a);
                let browser = v.prompt.browser;
                shell.close_approve(cx);
                if let Some(link) = browser {
                    shell.panel.update(cx, |p, cx| p.update(cx, |app| app.allow_browser(link, a != Answer::Deny)));
                }
            } else if v.wants_finger {
                shell.check_finger(&view, cx);
            }
        });
        self.approve = Some((handle, view, watch));
    }

    fn check_finger(&mut self, view: &Entity<LumenView<Approve>>, cx: &mut Context<Self>) {
        let mut reason = String::new();
        view.update(cx, |v, cx| {
            v.update(cx, |a| {
                a.wants_finger = false;
                a.checking = true;
                a.error = None;
                let what = a.prompt.title.trim_end_matches('?');
                // macOS: "Wardlight is trying to sign in to prod for Ghostty."
                reason = match a.prompt.browser {
                    Some(_) => format!("let {} fill your logins", a.prompt.app),
                    None => format!("{}{} for {}", what[..1].to_lowercase(), &what[1..], a.prompt.app),
                };
            })
        });
        let check = cx.background_executor().spawn(async move { biometric::verify(&reason) });
        let view = view.downgrade();
        cx.spawn(async move |_, cx| {
            let out = check.await;
            let _ = view.update(cx, |v, cx| {
                v.update(cx, |a| {
                    a.checking = false;
                    match out {
                        biometric::Outcome::Verified => a.answer = Some(a.yes()),
                        biometric::Outcome::Cancelled => {}
                        biometric::Outcome::Failed(e) => a.error = Some(e),
                    }
                })
            });
        })
        .detach();
    }

    fn close_approve(&mut self, cx: &mut Context<Self>) {
        let Some((handle, _, _)) = self.approve.take() else { return };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
        self.next_ask(cx);
    }

    fn open_quick(&mut self, front: Option<Front>, window: &mut Window, cx: &mut Context<Self>) {
        self.activity.set(Instant::now());
        let app = self.panel.read(cx).state();
        let terminal = app.settings.terminal.terminal().resolve().name();
        let rows = ui::palette::rows(app, "", true, front.as_ref());
        let nothing = front.as_ref().filter(|f| f.logins.is_empty()).map(|f| format!("No login for {} yet. Search for one", f.site()));
        self.front = front;
        let (dress, mode) = self.dress(cx);
        let size = (ui::quick::WIDTH, 58.0 + ui::quick::MAX_LIST + 44.0);
        let Some((handle, view)) = small_window(Quick::new(dress, terminal, rows, nothing), ui::quick::view, size, 0.24, mode, cx) else { return };
        let watch = cx.observe_in(&view, window, |shell, view, window, cx| {
            shell.activity.set(Instant::now());
            let q = view.read(cx).state();
            if let Some((item, choice)) = q.chosen {
                shell.close_quick(cx);
                shell.quick_choice(item, choice, window, cx);
            } else if q.dismissed {
                shell.close_quick(cx);
            } else if q.query != q.answered {
                let rows = ui::palette::rows(shell.panel.read(cx).state(), &q.query, true, shell.front.as_ref());
                view.update(cx, |v, cx| v.update(cx, |q| q.answer(rows)));
            }
        });
        // Clicking elsewhere puts it away.
        let inside = view.clone();
        let blur = handle
            .update(cx, |_, window, cx| {
                inside.update(cx, |_, cx| {
                    cx.observe_window_activation(window, |v: &mut LumenView<Quick>, window, cx| {
                        if !window.is_window_active() && !drive::quiet() {
                            v.update(cx, |q| q.dismissed = true);
                        }
                    })
                })
            })
            .ok();
        self.quick = Some((handle, view, std::iter::once(watch).chain(blur).collect()));
    }

    fn close_quick(&mut self, cx: &mut Context<Self>) {
        let Some((handle, _, _)) = self.quick.take() else { return };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
    }

    fn quick_choice(&mut self, item: ui::palette::Item, choice: ui::palette::Choice, window: &mut Window, cx: &mut Context<Self>) {
        use ui::palette::{Choice, Item, copy};
        if let (Item::Entry(id), Choice::Main, Some(f)) = (item, choice, self.front.take()) {
            let (mut acts, mut pid) = (Vec::new(), None);
            self.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    if let state::Phase::Open(o) = &app.phase
                        && o.vault.entry(id).is_some_and(|e| f.fills(e).is_some())
                    {
                        pid = app.browsers.pid(&f);
                        acts = app.browsers.fill_front(&f, id, &o.vault);
                    }
                })
            });
            if !acts.is_empty() {
                // Unlocking for this left us in front.
                if let Some(pid) = pid {
                    desktop::give_back(pid);
                }
                return self.browser_acts(acts, window, cx);
            }
        }
        let choice = match (item, choice) {
            (Item::Entry(_) | Item::Key(_), Choice::Main | Choice::Connect) => Choice::CopyPassword,
            (Item::Host(_), Choice::Main) => Choice::Connect,
            (_, c) => c,
        };
        let mut front = false;
        self.panel.update(cx, |p, cx| {
            p.update(cx, |app| {
                if let (Item::Host(id), Choice::Connect) = (item, choice) {
                    // Setting up the SSH config the first time needs the window.
                    front = !ui::connect(app, id);
                } else {
                    copy(app, item, choice);
                }
            })
        });
        if front {
            self.bring_back(window, cx);
        }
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
        let fills = {
            let b = &self.panel.read(cx).state().browsers;
            b.any_allowed() && desktop::default_browser().is_some_and(|id| b.can_open_in(&id))
        };
        if fills != self.panel.read(cx).state().opens_and_fills {
            self.panel.update(cx, |p, cx| p.update(cx, |app| app.opens_and_fills = fills));
        }
        let on_servers = !self.hidden && window.is_window_active() && self.panel.read(cx).state().open().is_some_and(|o| o.section == state::Section::SshHosts);
        let watching = on_servers || self.quick.is_some();
        let news = watching && self.panel.read(cx).state().open().is_some_and(|o| self.live.tick(&o.vault.ssh_hosts, on_servers));
        let ended = self.tunnels.ended();
        if !ended.is_empty() {
            self.panel.update(cx, |p, cx| {
                p.update(cx, |app| {
                    for (id, why) in ended {
                        let name = app.open().and_then(|o| o.vault.ssh_hosts.iter().flat_map(|h| &h.tunnels).find(|t| t.id == id)).map_or("A tunnel".into(), |t| t.name.clone());
                        app.notices.push((format!("{name} closed"), why));
                    }
                })
            });
        }
        if news && !self.hidden {
            self.panel.update(cx, |p, cx| p.refresh(cx));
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
        let mac = self.variant == Variant::Mac;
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
            .on_action(cx.listener(|shell, _: &CloseWindow, window, _| if desktop::STAYS { shell.put_away(window) } else { window.remove_window() }))
            // The strip along the top is the title bar (macOS drags it).
            .on_mouse_down(gpui::MouseButton::Left, move |e, window, _| {
                if mac && e.click_count == 2 && e.position.y < px(20.) {
                    window.titlebar_double_click();
                }
            })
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
                    p.update(cx, ui::trigger_new)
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
            .when(!mac, |d| d.child(bar))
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
    #[cfg(unix)]
    if setup::is_helper(&args[1..]) {
        let socket = setup::helper_socket(&args[1..]).unwrap_or_else(|| Paths::platform().browsers);
        std::process::exit(wardlight_browser::host::run(&socket));
    }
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

    let driven = demo && args.iter().any(|a| a == "--drive");
    let any_front = driven;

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
        let real = Paths::platform();
        Paths { vault: v, ssh: real.ssh, browsers: real.browsers, home: real.home, ..Paths::in_dir(&dir) }
    } else {
        Paths::platform()
    };

    // Wardlight moved or was updated: the browsers it's set up in follow.
    // A build run from the command line leaves them alone.
    if let (false, Ok(exe), Some(data)) = (demo, std::env::current_exe(), paths.browsers.parent())
        && exe.components().any(|c| c.as_os_str().to_string_lossy().ends_with(".app"))
    {
        for b in setup::Browser::ALL {
            let _ = b.refresh(&paths.home, data, &exe);
        }
    }

    biometric::probe();
    sleep::install();
    let variant = Variant::detect();
    let saved_geom = if demo || window_arg.is_some() { None } else { config::Settings::load(&paths.settings).window };
    // At login: locked, and without the window.
    let background = desktop::STAYS && args.iter().any(|a| a == "--background");
    let reopen: Rc<std::cell::RefCell<Option<gpui::WindowHandle<Shell>>>> = Rc::default();
    let app = lumen_gpui::application();
    // The Dock icon brings a hidden window back.
    let again = reopen.clone();
    app.on_reopen(move |cx| {
        if let Some(h) = *again.borrow() {
            let _ = h.update(cx, |shell, window, cx| shell.bring_back(window, cx));
        }
    });
    app.run(move |cx: &mut GpuiApp| {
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
                traffic_light_position: Some(point(px(20.), px(19.))),
            }),
            // Linux: ask the compositor to let us draw the decorations.
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(380.), px(520.))),
            app_id: Some("wardlight".into()),
            focus: !driven,
            ..Default::default()
        };
        let window = cx.open_window(options, |window, cx| {
            let mut app = App::new(paths.clone(), demo);
            app.mac_chrome = variant == Variant::Mac;
            if demo {
                app.live = demo::live();
            }
            let mut events = None;
            if app.settings.ssh_agent {
                match Agent::start(&paths.ssh) {
                    Ok((a, rx)) => {
                        app.agent = Some(a);
                        events = Some(rx);
                    }
                    Err(e) => app.agent_error = Some(e),
                }
            }
            #[allow(unused_mut)]
            let mut browsers = None;
            #[cfg(target_os = "macos")]
            {
                let (tx, rx) = futures::channel::mpsc::unbounded();
                match wardlight_browser::server::Server::start(&paths.browsers, move |e| drop(tx.unbounded_send(e))) {
                    Ok(s) => {
                        app.browsers.server = Some(s);
                        browsers = Some(rx);
                    }
                    Err(e) => app.browsers.error = Some(e),
                }
            }
            if let Some(o) = &open_at {
                let (section, extra) = o.split_once(':').unwrap_or((o.as_str(), ""));
                app.open_at = state::Section::ALL.into_iter().find(|s| s.slug().replace(' ', "-") == section || s.name().eq_ignore_ascii_case(section));
                app.auto_write = extra == "write";
                app.open_host = (!extra.is_empty()).then(|| extra.to_owned());
                if app.open_at == Some(state::Section::Settings) {
                    app.open_settings_tab = state::SettingsTab::from_slug(extra);
                }
                if let Some(q) = extra.strip_prefix("palette") {
                    app.palette = true;
                    app.palette_query = q.trim_start_matches('=').to_owned();
                }
                if extra == "generate" {
                    app.generator.show(false);
                }
                app.picked = import_arg.clone().map(|p| (state::PickFor::BackupImport, Some(p)));
                if section != "locked" {
                    app.auto_unlock(demo::PASSWORD);
                }
            }
            let quick = open_at.as_deref() == Some("quick");
            cx.new(|cx| {
                let mut shell = Shell::new(app, events, browsers, window, cx);
                if driven {
                    let mut lines = drive::start();
                    shell._events.push(cx.spawn_in(window, async move |this, cx| {
                        while let Some(l) = lines.next().await {
                            if this.update_in(cx, |shell, window, cx| shell.drive(&l, window, cx)).is_err() {
                                break;
                            }
                        }
                    }));
                }
                shell.any_front = any_front;
                shell.quick_next = quick.then_some(false);
                shell
            })
        });
        match window {
            Err(e) => {
                eprintln!("wardlight: couldn't open a window: {e}");
                cx.quit();
            }
            // macOS may snap a new window into a remembered tile; screenshot
            // mode sets its size again once that has happened.
            Ok(handle) => {
                if background {
                    let _ = handle.update(cx, |shell, window, _| shell.put_away(window));
                }
                *reopen.borrow_mut() = Some(handle);
                if let Some(sz) = window_arg {
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_millis(1200)).await;
                        let _ = handle.update(cx, |_, window, _| window.resize(sz));
                    })
                    .detach();
                }
            }
        }
        if !background && !driven {
            cx.activate(true);
        }
    });
}

/// A small window over other apps: quick access and approvals. It takes the
/// keyboard without bringing Wardlight's main window forward.
fn small_window<S: 'static>(
    state: S,
    draw: impl FnMut(&mut lumen_gpui::lumen_core::Ui, &mut S) + 'static,
    (w, h): (f32, f32),
    top: f32,
    mode: Option<Mode>,
    cx: &mut GpuiApp,
) -> Option<(AnyWindowHandle, Entity<LumenView<S>>)> {
    let display = cx.primary_display()?;
    let area = display.bounds();
    let at = point(area.origin.x + (area.size.width - px(w)) / 2.0, area.origin.y + area.size.height * top);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, size(px(w), px(h))))),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display.id()),
        focus: !drive::quiet(),
        window_background: gpui::WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let mut made = None;
    let handle = cx
        .open_window(options, |window, cx| {
            let view = cx.new(|cx| {
                let mut v = LumenView::new(state, draw, window, cx).transparent();
                ui::brands::load(v.ui());
                match mode {
                    Some(m) => v.mode(m),
                    None => v,
                }
            });
            view.read(cx).focus_handle().focus(window);
            made = Some(view.clone());
            view
        })
        .map_err(|e| eprintln!("wardlight: couldn't open a window: {e}"))
        .ok()?;
    Some((handle.into(), made?))
}
