//! On-screen instance number: each open main window claims the lowest free
//! number 1..=99 with a named mutex kept for the life of the process.

use std::sync::OnceLock;

/// The number claimed by this process (the badge in the top-right row).
pub fn number() -> Option<u32> {
    NUMBER.get().copied()
}

static NUMBER: OnceLock<u32> = OnceLock::new();
static HELD: OnceLock<Held> = OnceLock::new();

/// A mutex handle kept alive while its number is in use; dropped to release it.
pub struct Held {
    #[cfg(windows)]
    handle: usize,
}

impl Drop for Held {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.handle != 0 {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle as _) };
        }
    }
}

/// Claims the lowest free `Local\<prefix><n>` number for the real program and
/// stores it for `number()`.
pub fn claim() -> Option<u32> {
    claim_in("NinjaSightPro.Instance.").map(|(n, held)| {
        let _ = HELD.set(held);
        let _ = NUMBER.set(n);
        n
    })
}

/// Claim variant with an explicit mutex name prefix (tests use a unique one).
/// The returned handle must stay alive while the number is in use.
pub fn claim_in(prefix: &str) -> Option<(u32, Held)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        for n in 1..=99u32 {
            let name: Vec<u16> = format!("Local\\{prefix}{n}").encode_utf16().chain(std::iter::once(0)).collect();
            let h = unsafe {
                SetLastError(0);
                CreateMutexW(std::ptr::null(), 0, name.as_ptr())
            };
            if h.is_null() {
                continue;
            }
            let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            if existed {
                unsafe { CloseHandle(h) };
                continue;
            }
            return Some((n, Held { handle: h as usize }));
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = prefix;
        Some((1, Held {}))
    }
}
