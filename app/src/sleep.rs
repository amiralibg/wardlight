//! System sleep notifications so Wardlight locks before the lid closes
//! rather than after wake.

use std::sync::atomic::{AtomicBool, Ordering};

static SLEPT: AtomicBool = AtomicBool::new(false);

/// Starts listening for OS sleep notifications (call once at startup).
pub fn install() {
    #[cfg(target_os = "macos")]
    mac::install();
}

/// Returns true once after the OS reported an impending sleep.
pub fn take() -> bool {
    SLEPT.swap(false, Ordering::AcqRel)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::Once;
    use std::sync::atomic::Ordering;

    use block2::RcBlock;
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    use objc2::runtime::AnyObject;

    use super::SLEPT;

    pub fn install() {
        static INIT: Once = Once::new();
        INIT.call_once(|| unsafe {
            let ws: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
            if ws.is_null() {
                return;
            }
            let nc: *mut Object = msg_send![ws, notificationCenter];
            if nc.is_null() {
                return;
            }
            let block = RcBlock::new(|_note: *mut AnyObject| {
                SLEPT.store(true, Ordering::Release);
            });
            for name in [c"NSWorkspaceWillSleepNotification", c"NSWorkspaceScreensDidSleepNotification"] {
                let ns_name: *mut Object = msg_send![class!(NSString), stringWithUTF8String: name.as_ptr()];
                let nil: *mut Object = std::ptr::null_mut();
                let block_ptr: *const _ = &*block;
                let _obs: *mut Object = msg_send![
                    nc,
                    addObserverForName: ns_name
                    object: nil
                    queue: nil
                    usingBlock: block_ptr
                ];
            }
            // Keep the block alive for the lifetime of the process.
            std::mem::forget(block);
        });
    }
}
