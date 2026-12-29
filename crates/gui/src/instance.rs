//! One window at a time: a second start asks the first to show itself, then exits.

#[cfg(not(windows))]
pub struct Instance;

#[cfg(not(windows))]
impl Instance {
    /// shortcut: no check outside Windows yet, add one with the first Linux or macOS version.
    pub fn claim(_name: &str) -> Option<Self> {
        Some(Self)
    }

    pub fn on_show(self, _show: impl FnMut() + Send + 'static) {}
}

#[cfg(windows)]
pub use win::Instance;

#[cfg(windows)]
mod win {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::HSTRING;

    /// A named event both copies can open. None if Windows refused it: then every start gets a window.
    pub struct Instance(Option<OwnedHandle>);

    impl Instance {
        /// None if another copy is running. That copy has then been asked to show its window.
        pub fn claim(name: &str) -> Option<Self> {
            let name = HSTRING::from(format!("Local\\{name}"));
            // SAFETY: the name outlives the call, and a returned handle is ours alone to close.
            unsafe {
                let Ok(event) = CreateEventW(None, false, false, &name) else { return Some(Self(None)) };
                let taken = GetLastError() == ERROR_ALREADY_EXISTS;
                let owned = OwnedHandle::from_raw_handle(event.0);
                if !taken {
                    return Some(Self(Some(owned)));
                }
                // Only the program the user just started may bring a window to the front, so pass that on.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(event);
            }
            None
        }

        /// Calls `show` on a thread of its own each time another copy is started.
        pub fn on_show(self, mut show: impl FnMut() + Send + 'static) {
            let Some(event) = self.0 else { return };
            std::thread::spawn(move || {
                // SAFETY: this thread owns the handle, so it stays open while waiting.
                while unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), INFINITE) } == WAIT_OBJECT_0
                {
                    show();
                }
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        use super::Instance;

        #[test]
        fn second_copy_wakes_the_first() {
            let name = format!("dns-derby-test-{}", std::process::id());
            let first = Instance::claim(&name).expect("nobody else has this name");
            // Started before the first one listens, which must not get lost.
            assert!(Instance::claim(&name).is_none());
            let (tx, rx) = channel();
            first.on_show(move || tx.send(()).unwrap());
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(Instance::claim(&name).is_none());
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }
}
