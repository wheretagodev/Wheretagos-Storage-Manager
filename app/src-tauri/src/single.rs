//! One copy of the app at a time: opening it again shows the one already there. A named event does
//! it and not a window message, because Windows drops messages from a normal program to one that
//! runs as administrator: the second copy then closed and nothing showed up.

use tauri::AppHandle;

/// Argument of the copy started as administrator: it waits for the old one to close.
pub const REPLACE: &str = "--replace";

/// The event, as long as this copy is the only one; None when another copy was there (and was told to show itself).
#[cfg(windows)]
pub fn claim(name: &str, args: &[String]) -> Option<isize> {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, LocalFree};
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    // Whoever is signed in may signal it, also when an administrator made it.
    let (name, rights) = (wide(name), wide("D:(A;;GA;;;AU)(A;;GA;;;BA)S:(ML;;NW;;;ME)"));
    let replace = args.iter().any(|a| a == REPLACE);
    for _ in 0..100 {
        // SAFETY: the strings are NUL-terminated and outlive the calls, and the descriptor is freed once, after its use.
        unsafe {
            let mut sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 0 };
            ConvertStringSecurityDescriptorToSecurityDescriptorW(rights.as_ptr(), SDDL_REVISION_1, &mut sa.lpSecurityDescriptor, std::ptr::null_mut());
            let event = CreateEventW(&sa, 0, 0, name.as_ptr());
            let there = GetLastError() == ERROR_ALREADY_EXISTS;
            LocalFree(sa.lpSecurityDescriptor);
            if event.is_null() || !there {
                // Without an event two copies may run, which is better than none.
                return Some(event as isize);
            }
            if !replace {
                // Started with Windows while already open: nothing to show.
                if !args.iter().any(|a| a == "--hidden") {
                    AllowSetForegroundWindow(ASFW_ANY);
                    SetEvent(event);
                }
                CloseHandle(event);
                return None;
            }
            CloseHandle(event);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Some(0)
}

/// Shows the window each time another copy is opened.
#[cfg(windows)]
pub fn listen(event: isize, app: &AppHandle) {
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let app = app.clone();
    std::thread::spawn(move || {
        // SAFETY: the event stays open until the process ends. 0: signalled.
        while event != 0 && unsafe { WaitForSingleObject(event as _, INFINITE) } == 0 {
            crate::watch::show(&app);
        }
    });
}

#[cfg(not(windows))]
pub fn claim(_: &str, _: &[String]) -> Option<isize> {
    Some(0)
}
#[cfg(not(windows))]
pub fn listen(_: isize, _: &AppHandle) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    #[test]
    fn a_second_copy_only_knocks() {
        let name = format!(r"Local\wsm-test-{}", std::process::id());
        let first = claim(&name, &[]).unwrap();
        // SAFETY: `first` is an open event. 0: signalled.
        let knocked = || unsafe { WaitForSingleObject(first as _, 0) == 0 };
        assert!(first != 0 && !knocked());
        assert!(claim(&name, &["--hidden".into()]).is_none() && !knocked());
        assert!(claim(&name, &[]).is_none() && knocked());
    }
}
