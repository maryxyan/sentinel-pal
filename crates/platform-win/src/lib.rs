//! Windows 11 implementation (Win32/UIA/DXGI) is added incrementally.

use sentinel_core_types::FocusContext;
use sentinel_platform_api::{PlatformError, WindowTracker};

pub struct WindowsPlatform;

impl WindowTracker for WindowsPlatform {
    fn focus_context(&mut self) -> Result<FocusContext, PlatformError> {
        Err(PlatformError::NotImplemented(
            "Win32 foreground window integration",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_kind_is_available() {
        let _ = ContextKind::GeneralDesktop;
    }
}
