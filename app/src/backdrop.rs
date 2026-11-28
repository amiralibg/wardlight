//! The translucent window: the desktop shows through, blurred, wherever the
//! shell's see-through background isn't covered by an opaque panel.
//!
//! * macOS: GPUI renders with alpha and a native `NSVisualEffectView`
//!   (sidebar material, behind-window blending) sits under its view. GPUI's
//!   own `Blurred` mode strips layers out of the effect view, and on recent
//!   macOS that leaves no blur at all.
//! * Windows: GPUI's `Blurred` (acrylic).
//! * Linux: GPUI's `Blurred`: Wayland compositors with the KDE blur protocol
//!   blur, others (and X11 with a compositor) are see-through only.

use gpui::{Window, WindowBackgroundAppearance};

/// `dark`: the app's pinned mode, `None` when it follows the system.
pub fn apply(window: &mut Window, on: bool, dark: Option<bool>) {
    #[cfg(target_os = "macos")]
    {
        window.set_background_appearance(if on { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque });
        mac::effect_view(window, on, dark);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dark;
        window.set_background_appearance(if on { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque });
    }
}

/// How opaque the shell paints its background over the backdrop: enough to
/// keep text readable over a busy desktop, little enough to show the blur.
/// macOS's material already frosts, so it needs less.
pub fn alpha(dark: bool) -> u32 {
    match (cfg!(target_os = "macos"), dark) {
        (true, true) => 0x78,
        (true, false) => 0x9C,
        (false, true) => 0xB8,
        (false, false) => 0xA8,
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::CStr;

    use gpui::Window;
    use objc::runtime::{BOOL, NO, Object};
    use objc::{class, msg_send, sel, sel_impl};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    type Id = *mut Object;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    const IDENT: &CStr = c"wardlight.backdrop";
    const SIDEBAR_MATERIAL: isize = 7;
    const BEHIND_WINDOW: isize = 0;
    const FOLLOWS_WINDOW_ACTIVE: isize = 0;
    const WIDTH_HEIGHT_SIZABLE: usize = 2 | 16;
    const BELOW: isize = -1;

    /// Adds (or removes) the effect view under GPUI's content view, in the
    /// window's frame view, so it never draws over GPUI's layer.
    pub fn effect_view(window: &Window, on: bool, dark: Option<bool>) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::AppKit(h) = handle.as_raw() else { return };
        let content = h.ns_view.as_ptr() as Id;
        unsafe {
            let frame: Id = msg_send![content, superview];
            if frame.is_null() {
                return;
            }
            let ident: Id = msg_send![class!(NSString), stringWithUTF8String: IDENT.as_ptr()];
            let subviews: Id = msg_send![frame, subviews];
            let n: usize = msg_send![subviews, count];
            for i in 0..n {
                let v: Id = msg_send![subviews, objectAtIndex: i];
                let id: Id = msg_send![v, identifier];
                if !id.is_null() {
                    let same: BOOL = msg_send![id, isEqualToString: ident];
                    if same != NO {
                        if on {
                            set_appearance(v, dark);
                            return;
                        }
                        let _: () = msg_send![v, removeFromSuperview];
                    }
                }
            }
            if !on {
                return;
            }
            let bounds: NSRect = msg_send![frame, bounds];
            let effect: Id = msg_send![class!(NSVisualEffectView), alloc];
            let effect: Id = msg_send![effect, initWithFrame: bounds];
            let _: () = msg_send![effect, setAutoresizingMask: WIDTH_HEIGHT_SIZABLE];
            let _: () = msg_send![effect, setMaterial: SIDEBAR_MATERIAL];
            let _: () = msg_send![effect, setBlendingMode: BEHIND_WINDOW];
            let _: () = msg_send![effect, setState: FOLLOWS_WINDOW_ACTIVE];
            let _: () = msg_send![effect, setIdentifier: ident];
            set_appearance(effect, dark);
            let _: () = msg_send![frame, addSubview: effect positioned: BELOW relativeTo: content];
            let _: () = msg_send![effect, release];
        }
    }

    /// The material follows the app's light/dark choice, not the system's,
    /// when the theme is pinned.
    unsafe fn set_appearance(view: Id, dark: Option<bool>) {
        unsafe {
            let appearance: Id = match dark {
                None => std::ptr::null_mut(),
                Some(d) => {
                    let name: &CStr = if d { c"NSAppearanceNameDarkAqua" } else { c"NSAppearanceNameAqua" };
                    let name: Id = msg_send![class!(NSString), stringWithUTF8String: name.as_ptr()];
                    msg_send![class!(NSAppearance), appearanceNamed: name]
                }
            };
            let _: () = msg_send![view, setAppearance: appearance];
        }
    }
}
