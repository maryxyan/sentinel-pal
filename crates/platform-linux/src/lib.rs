//! Ubuntu Wayland implementation (Portals/PipeWire/wl-clipboard) is added incrementally.

use arboard::Clipboard;
use sentinel_core_types::{ContextKind, FocusContext};
use sentinel_platform_api::{PlatformError, SelectionReader, WindowTracker};
use std::process::Command;

pub struct LinuxPlatform;

impl WindowTracker for LinuxPlatform {
    fn focus_context(&mut self) -> Result<FocusContext, PlatformError> {
        if std::env::var("WAYLAND_DISPLAY").is_ok() {
            return Err(PlatformError::NotImplemented(
                "Wayland active-window integration requires a desktop portal; X11 tools are unavailable on Wayland",
            ));
        }
        let id = Command::new("xdotool").arg("getactivewindow").output()
            .map_err(|error| PlatformError::Other(format!("xdotool unavailable: {error}")))?;
        if !id.status.success() {
            return Err(PlatformError::Other("xdotool could not identify active window".into()));
        }
        let id = String::from_utf8_lossy(&id.stdout).trim().to_string();
        let title = Command::new("xdotool").args(["getwindowname", &id]).output()
            .map_err(|error| PlatformError::Other(error.to_string()))?;
        let window_title = String::from_utf8_lossy(&title.stdout).trim().to_string();
        Ok(FocusContext {
            app_name: "x11-window".into(),
            window_title: window_title.clone(),
            window_rect: None,
            selection_rect: None,
            selected_text: None,
            kind: if window_title.to_ascii_lowercase().contains("ssh") {
                ContextKind::TerminalSsh
            } else {
                ContextKind::GeneralDesktop
            },
        })
    }
}

impl SelectionReader for LinuxPlatform {
    fn selected_text(&mut self) -> Result<Option<String>, PlatformError> {
        if let Ok(mut clipboard) = Clipboard::new() {
            if let Ok(text) = clipboard.get_text() {
                return Ok(Some(text));
            }
        }
        Ok(None)
    }
}
