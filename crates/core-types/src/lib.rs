use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextKind {
    TerminalSsh,
    TicketOrChat,
    ConfigOrCode,
    GeneralDesktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusContext {
    pub app_name: String,
    pub window_title: String,
    pub window_rect: Option<Rect>,
    pub selection_rect: Option<Rect>,
    pub selected_text: Option<String>,
    pub kind: ContextKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechBubble {
    pub diagnosis: String,
    pub confidence: f32,
    pub actions: Vec<ActionPill>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionKind {
    CopyCommand,
    CopyReply,
    DeepFollowUp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionPill {
    pub label: String,
    pub kind: ActionKind,
    pub payload: String,
    pub is_mutating: bool,
}
