//! The app draws its own title bar. Windows still draws the border, corners and shadow, in our colours.

use slint::{Color, Window};

#[cfg(not(windows))]
pub fn blend(_window: &Window, _bg: Color, _ink: Color) -> bool {
    true
}

/// Returns false if the native window doesn't exist yet.
#[cfg(windows)]
pub fn blend(window: &Window, bg: Color, ink: Color) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };

    let handle = window.window_handle();
    let Ok(handle) = handle.window_handle() else { return false };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else { return true };
    let hwnd = HWND(win32.hwnd.get() as *mut _);

    let line = ink.mix(&bg, 0.12);
    // Windows wants 0x00BBGGRR.
    let border = u32::from(line.red()) | u32::from(line.green()) << 8 | u32::from(line.blue()) << 16;
    let dark = u32::from(bg.red() < 128);
    let round = DWMWCP_ROUND.0 as u32;
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
        (DWMWA_WINDOW_CORNER_PREFERENCE, round),
        (DWMWA_BORDER_COLOR, border),
    ] {
        // Only cosmetic: Windows 10 rejects some of these and keeps its defaults.
        // SAFETY: the value is a u32 that outlives the call, and its size is given.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) };
    }
    true
}
