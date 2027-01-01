//! Fingerprint unlock: Touch ID on macOS, Windows Hello on Windows, fprintd
//! on Linux.
//!
//! On a Mac with Touch ID the vault key is sealed to the Secure Enclave
//! (enclave.rs), so the fingerprint is what opens it. Elsewhere this gates the
//! key that "Remember on this device" keeps in the OS keychain: the lock
//! screen reads it only after the system's check passes. That guards the lock
//! screen, not the keychain entry.

use std::sync::OnceLock;

/// Each platform constructs only its own variant.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    TouchId,
    WindowsHello,
    Fingerprint,
}

impl Kind {
    /// For buttons: "Touch ID", "Windows Hello", "Fingerprint".
    pub fn label(self) -> &'static str {
        match self {
            Kind::TouchId => "Touch ID",
            Kind::WindowsHello => "Windows Hello",
            Kind::Fingerprint => "Fingerprint",
        }
    }

    /// For sentences: "Unlock with Touch ID", "Unlock with your fingerprint".
    pub fn unlock_phrase(self) -> String {
        match self {
            Kind::Fingerprint => "Unlock with your fingerprint".into(),
            k => format!("Unlock with {}", k.label()),
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    Verified,
    /// The person dismissed the prompt: no error to show.
    Cancelled,
    Failed(String),
}

static KIND: OnceLock<Option<Kind>> = OnceLock::new();

/// Starts the availability check on a worker thread (it can take a moment:
/// a D-Bus round trip on Linux, a WinRT call on Windows).
pub fn probe() {
    std::thread::spawn(|| {
        let _ = KIND.set(platform::kind());
    });
}

/// What this device offers, once [`probe`] has finished; `None` before then
/// and on devices without a sensor or enrolled fingers.
pub fn kind() -> Option<Kind> {
    KIND.get().copied().flatten()
}

/// Shows the system prompt and blocks until it's answered. Run it off the
/// UI thread.
pub fn verify_unlock() -> Outcome {
    platform::verify(UNLOCK_REASON)
}

/// The same prompt for something else: macOS words it as "Wardlight is
/// trying to <reason>."
pub fn verify(reason: &str) -> Outcome {
    platform::verify(reason)
}

pub const UNLOCK_REASON: &str = if cfg!(target_os = "macos") { "unlock your vault" } else { "Unlock your Wardlight vault" };

/// Windows Hello's dialog is parented to our window so it opens in front.
pub fn set_parent(window: &gpui::Window) {
    #[cfg(target_os = "windows")]
    platform::set_parent(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

#[cfg(target_os = "macos")]
mod platform {
    use std::sync::mpsc;

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAError, LAPolicy};

    use super::{Kind, Outcome};

    const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthenticationWithBiometrics;

    pub fn kind() -> Option<Kind> {
        let ctx = unsafe { LAContext::new() };
        unsafe { ctx.canEvaluatePolicy_error(POLICY) }.ok().map(|()| Kind::TouchId)
    }

    pub fn verify(reason: &str) -> Outcome {
        let ctx = unsafe { LAContext::new() };
        // No "Use Password…" button: the master password field is right there.
        unsafe { ctx.setLocalizedFallbackTitle(Some(&NSString::from_str(""))) };
        let (tx, rx) = mpsc::channel();
        let reply = RcBlock::new(move |ok: Bool, err: *mut NSError| {
            let outcome = if ok.as_bool() {
                Outcome::Verified
            } else {
                match unsafe { err.as_ref() } {
                    None => Outcome::Failed("Touch ID didn't verify.".into()),
                    Some(e) => {
                        let code = e.code();
                        if [LAError::UserCancel.0, LAError::SystemCancel.0, LAError::AppCancel.0, LAError::UserFallback.0].contains(&code) {
                            Outcome::Cancelled
                        } else {
                            Outcome::Failed(e.localizedDescription().to_string())
                        }
                    }
                }
            };
            let _ = tx.send(outcome);
        });
        unsafe { ctx.evaluatePolicy_localizedReason_reply(POLICY, &NSString::from_str(reason), &reply) };
        rx.recv().unwrap_or(Outcome::Cancelled)
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::sync::atomic::{AtomicIsize, Ordering};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows::core::{HSTRING, factory};
    use windows_future::IAsyncOperation;

    use super::{Kind, Outcome};

    static PARENT: AtomicIsize = AtomicIsize::new(0);

    pub fn set_parent(window: &gpui::Window) {
        if let Ok(h) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(h) = h.as_raw()
        {
            PARENT.store(h.hwnd.get(), Ordering::Relaxed);
        }
    }

    /// WinRT on a worker thread: join the multithreaded apartment.
    fn com() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    pub fn kind() -> Option<Kind> {
        com();
        let available = UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()).ok()?;
        (available == UserConsentVerifierAvailability::Available).then_some(Kind::WindowsHello)
    }

    pub fn verify(reason: &str) -> Outcome {
        com();
        let run = || -> windows::core::Result<UserConsentVerificationResult> {
            let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
            let hwnd = HWND(PARENT.load(Ordering::Relaxed) as *mut core::ffi::c_void);
            let op: IAsyncOperation<UserConsentVerificationResult> = unsafe { interop.RequestVerificationForWindowAsync(hwnd, &HSTRING::from(reason))? };
            op.get()
        };
        match run() {
            Ok(UserConsentVerificationResult::Verified) => Outcome::Verified,
            Ok(UserConsentVerificationResult::Canceled) => Outcome::Cancelled,
            Ok(UserConsentVerificationResult::RetriesExhausted) => Outcome::Failed("Too many attempts. Use your master password.".into()),
            Ok(_) => Outcome::Failed("Windows Hello isn't available right now.".into()),
            Err(e) => Outcome::Failed(e.message().to_string()),
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedObjectPath;

    use super::{Kind, Outcome};

    const BUS: &str = "net.reactivated.Fprint";

    fn device(conn: &Connection) -> zbus::Result<Proxy<'static>> {
        let manager = Proxy::new(conn, BUS, "/net/reactivated/Fprint/Manager", "net.reactivated.Fprint.Manager")?;
        let path: OwnedObjectPath = manager.call("GetDefaultDevice", &())?;
        Proxy::new(conn, BUS, path, "net.reactivated.Fprint.Device")
    }

    /// A reader, and at least one finger enrolled for this user.
    pub fn kind() -> Option<Kind> {
        let conn = Connection::system().ok()?;
        let dev = device(&conn).ok()?;
        let fingers: Vec<String> = dev.call("ListEnrolledFingers", &("",)).ok()?;
        (!fingers.is_empty()).then_some(Kind::Fingerprint)
    }

    pub fn verify(_reason: &str) -> Outcome {
        match scan() {
            Ok(o) => o,
            Err(e) => Outcome::Failed(format!("The fingerprint reader isn't available ({e}).")),
        }
    }

    fn scan() -> zbus::Result<Outcome> {
        let conn = Connection::system()?;
        let dev = device(&conn)?;
        dev.call_method("Claim", &("",))?;
        let result = (|| {
            let signals = dev.receive_signal("VerifyStatus")?;
            dev.call_method("VerifyStart", &("any",))?;
            let mut outcome = Outcome::Cancelled;
            for msg in signals {
                let (status, done): (String, bool) = msg.body().deserialize()?;
                match status.as_str() {
                    "verify-match" => {
                        outcome = Outcome::Verified;
                        break;
                    }
                    "verify-no-match" => outcome = Outcome::Failed("That fingerprint didn't match.".into()),
                    "verify-disconnected" | "verify-unknown-error" => {
                        outcome = Outcome::Failed("The fingerprint reader stopped responding.".into());
                        break;
                    }
                    // Retry statuses (swipe too short, not centered, …): keep listening.
                    _ => {}
                }
                if done {
                    break;
                }
            }
            let _ = dev.call_method("VerifyStop", &());
            Ok(outcome)
        })();
        let _ = dev.call_method("Release", &());
        result
    }
}
