//! Living on the desktop: the menu bar icon, the quick access shortcut,
//! opening at login, and hiding the window instead of closing it. macOS only
//! for now; elsewhere closing the window quits, as before.

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

use crate::config::QuickKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Quick,
    Show,
    Lock,
    Quit,
}

pub use imp::{Desktop, default_browser, front_app, give_back, hide, login_item, set_login_item, show};

/// Can the window hide and leave Wardlight running?
pub const STAYS: bool = cfg!(target_os = "macos");

pub fn start(key: QuickKey) -> (Desktop, UnboundedReceiver<Call>, Option<String>) {
    let (tx, rx) = unbounded();
    let (d, error) = Desktop::new(key, tx);
    (d, rx, error)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::PathBuf;

    use futures::channel::mpsc::UnboundedSender;
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use gpui::Window;
    use objc::runtime::Object;
    use objc::{msg_send, sel, sel_impl};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    use super::Call;
    use crate::config::QuickKey;

    pub struct Desktop {
        keys: Option<GlobalHotKeyManager>,
        current: Option<HotKey>,
        _tray: Option<TrayIcon>,
    }

    fn hotkey(k: QuickKey) -> Option<HotKey> {
        match k {
            QuickKey::ShiftCmdSpace => Some(HotKey::new(Some(Modifiers::SHIFT | Modifiers::SUPER), Code::Space)),
            QuickKey::OptSpace => Some(HotKey::new(Some(Modifiers::ALT), Code::Space)),
            QuickKey::Off => None,
        }
    }

    impl Desktop {
        pub fn new(key: QuickKey, tx: UnboundedSender<Call>) -> (Self, Option<String>) {
            let hot = tx.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state == HotKeyState::Pressed {
                    let _ = hot.unbounded_send(Call::Quick);
                }
            }));
            let menu = Menu::new();
            let items = [("Quick access", Call::Quick), ("Open Wardlight", Call::Show), ("Lock", Call::Lock), ("Quit Wardlight", Call::Quit)];
            let mut ids = Vec::new();
            for (i, (label, call)) in items.into_iter().enumerate() {
                if i == 2 || i == 3 {
                    let _ = menu.append(&PredefinedMenuItem::separator());
                }
                let item = MenuItem::new(label, true, None);
                ids.push((item.id().clone(), call));
                let _ = menu.append(&item);
            }
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                if let Some((_, call)) = ids.iter().find(|(id, _)| *id == e.id) {
                    let _ = tx.unbounded_send(*call);
                }
            }));
            let mask = include_bytes!("../../assets/icon/macos/menubar-36.a8");
            let rgba: Vec<u8> = mask.iter().flat_map(|a| [0, 0, 0, *a]).collect();
            let tray = Icon::from_rgba(rgba, 36, 36)
                .ok()
                .and_then(|i| TrayIconBuilder::new().with_icon(i).with_icon_as_template(true).with_tooltip("Wardlight").with_menu(Box::new(menu)).build().ok());
            let mut d = Self { keys: GlobalHotKeyManager::new().ok(), current: None, _tray: tray };
            let error = d.set_key(key).err();
            (d, error)
        }

        /// Changes the shortcut. Another app may hold it already.
        pub fn set_key(&mut self, key: QuickKey) -> Result<(), String> {
            let Some(m) = &self.keys else { return Err("macOS refused the shortcut.".into()) };
            if let Some(k) = self.current.take() {
                let _ = m.unregister(k);
            }
            if let Some(k) = hotkey(key) {
                m.register(k).map_err(|_| "Another app already uses this shortcut.".to_owned())?;
                self.current = Some(k);
            }
            Ok(())
        }
    }

    fn ns_window(window: &Window) -> Option<*mut Object> {
        let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
        let view = h.ns_view.as_ptr() as *mut Object;
        let w: *mut Object = unsafe { msg_send![view, window] };
        (!w.is_null()).then_some(w)
    }

    /// Takes the window off the screen and leaves the app running.
    pub fn hide(window: &Window) {
        if let Some(w) = ns_window(window) {
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = unsafe { msg_send![w, orderOut: nil] };
        }
    }

    pub fn show(window: &Window) {
        if let Some(w) = ns_window(window) {
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = unsafe { msg_send![w, makeKeyAndOrderFront: nil] };
        }
    }

    /// The process id of the app in front.
    pub fn front_app() -> Option<i32> {
        unsafe {
            let ws: *mut Object = msg_send![objc::class!(NSWorkspace), sharedWorkspace];
            let app: *mut Object = msg_send![ws, frontmostApplication];
            if app.is_null() {
                return None;
            }
            let pid: i32 = msg_send![app, processIdentifier];
            (pid > 0).then_some(pid)
        }
    }

    /// Brings the app we came from back in front, if we're there now.
    pub fn give_back(pid: i32) {
        if front_app() != Some(std::process::id() as i32) {
            return;
        }
        unsafe {
            let app: *mut Object = msg_send![objc::class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
            if !app.is_null() {
                let _: bool = msg_send![app, activateWithOptions: 0usize];
            }
        }
    }

    /// The bundle id of the app that opens web pages.
    pub fn default_browser() -> Option<String> {
        use objc2_foundation::NSString;
        unsafe {
            let text = NSString::from_str("https://example.com");
            let text: *const NSString = &*text;
            let url: *mut Object = msg_send![objc::class!(NSURL), URLWithString: text.cast::<Object>()];
            let ws: *mut Object = msg_send![objc::class!(NSWorkspace), sharedWorkspace];
            let app: *mut Object = msg_send![ws, URLForApplicationToOpenURL: url];
            if app.is_null() {
                return None;
            }
            let bundle: *mut Object = msg_send![objc::class!(NSBundle), bundleWithURL: app];
            if bundle.is_null() {
                return None;
            }
            let id: *mut Object = msg_send![bundle, bundleIdentifier];
            id.cast::<NSString>().as_ref().map(ToString::to_string)
        }
    }

    fn agent_file() -> Option<PathBuf> {
        Some(wardlight_ssh::config::home()?.join("Library/LaunchAgents/dev.wardlight.Wardlight.plist"))
    }

    pub fn login_item() -> bool {
        agent_file().is_some_and(|f| f.exists())
    }

    /// Opens Wardlight, locked and without its window, when you log in.
    pub fn set_login_item(on: bool) -> Result<(), String> {
        let file = agent_file().ok_or("no home folder")?;
        if !on {
            return match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
        let text = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.wardlight.Wardlight</string>
    <key>ProgramArguments</key><array><string>{exe}</string><string>--background</string></array>
    <key>RunAtLoad</key><true/>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
        );
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, text).map_err(|e| e.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use futures::channel::mpsc::UnboundedSender;
    use gpui::Window;

    use super::Call;
    use crate::config::QuickKey;

    /// Holds the sender, so the channel stays open.
    pub struct Desktop(#[allow(dead_code)] UnboundedSender<Call>);

    impl Desktop {
        pub fn new(_: QuickKey, tx: UnboundedSender<Call>) -> (Self, Option<String>) {
            (Self(tx), None)
        }
        pub fn set_key(&mut self, _: QuickKey) -> Result<(), String> {
            Ok(())
        }
    }

    pub fn hide(_: &Window) {}
    pub fn show(window: &Window) {
        window.activate_window();
    }
    pub fn front_app() -> Option<i32> {
        None
    }
    pub fn give_back(_: i32) {}
    pub fn default_browser() -> Option<String> {
        None
    }
    pub fn login_item() -> bool {
        false
    }
    pub fn set_login_item(_: bool) -> Result<(), String> {
        Err("not available here yet".into())
    }
}
