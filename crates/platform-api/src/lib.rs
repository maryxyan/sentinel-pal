use sentinel_core_types::FocusContext;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
    #[error("{0}")]
    Other(String),
}

pub trait WindowTracker {
    fn focus_context(&mut self) -> Result<FocusContext, PlatformError>;
}

pub trait SelectionReader {
    fn selected_text(&mut self) -> Result<Option<String>, PlatformError>;
}

pub trait ScreenCapturer {
    fn capture_active_window(&mut self) -> Result<Vec<u8>, PlatformError>;
}

pub trait ClipboardSink {
    fn copy(&mut self, text: &str) -> Result<(), PlatformError>;
}
