//! Ubuntu Wayland implementation (Portals/PipeWire/wl-clipboard) is added incrementally.

use sentinel_core_types::FocusContext;
use sentinel_platform_api::{PlatformError, WindowTracker};

pub struct LinuxPlatform;

impl WindowTracker for LinuxPlatform {
    fn focus_context(&mut self) -> Result<FocusContext, PlatformError> {
        Err(PlatformError::NotImplemented(
            "Wayland/portal active-window integration",
        ))
    }
}
