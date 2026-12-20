//! Windows 11 implementation (Win32/UIA/DXGI) is added incrementally.

use arboard::Clipboard;
use sentinel_core_types::{FocusContext, Rect};
use sentinel_platform_api::{PlatformError, SelectionReader, WindowTracker};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowTextW,
};

pub struct WindowsPlatform;

impl WindowTracker for WindowsPlatform {
    fn focus_context(&mut self) -> Result<FocusContext, PlatformError> {
        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd.0.is_null() {
                return Err(PlatformError::Other("no foreground window".into()));
            }
            let mut title = [0u16; 512];
            let length = GetWindowTextW(hwnd, &mut title);
            let window_title = String::from_utf16_lossy(&title[..length.max(0) as usize]);
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                let kind = sentinel_sysadmin_engine::classify("WindowsTerminal", &window_title);
                Ok(FocusContext {
                    app_name: "foreground-window".into(),
                    window_title,
                    window_rect: Some(Rect {
                        x: rect.left,
                        y: rect.top,
                        width: (rect.right - rect.left).max(0) as u32,
                        height: (rect.bottom - rect.top).max(0) as u32,
                    }),
                    selection_rect: None,
                    selected_text: None,
                    kind,
                })
            } else {
                Err(PlatformError::Other("failed to read foreground window rect".into()))
            }
        }
    }
}

impl SelectionReader for WindowsPlatform {
    fn selected_text(&mut self) -> Result<Option<String>, PlatformError> {
        Clipboard::new()
            .and_then(|mut clipboard| clipboard.get_text())
            .map(Some)
            .map_err(|error| PlatformError::Other(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use sentinel_core_types::ContextKind;

    #[test]
    fn placeholder_kind_is_available() {
        let _ = ContextKind::GeneralDesktop;
    }
}
