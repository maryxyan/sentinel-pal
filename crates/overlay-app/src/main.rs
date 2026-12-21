use arboard::Clipboard;
use eframe::egui;
use sentinel_core_types::{ActionKind, ActionPill, SpeechBubble};
use sentinel_llm_client::{chat, chat_with_model, list_models, ModelConfig, ModelRoute};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

mod settings;

use settings::{Language, Settings, Theme};

#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod windows_active;

#[cfg(not(windows))]
mod windows_active;

#[derive(Clone, Copy, PartialEq)]
enum CompanionState {
    Watching,
    Thinking,
    Speaking,
}

#[derive(Clone)]
struct ChatMessage {
    role: &'static str,
    text: String,
}

struct SentinelPalApp {
    bubble: Option<SpeechBubble>,
    bubble_open_at: Instant,
    bubble_hovered: bool,
    pinned: bool,
    state: CompanionState,
    watching_until: Option<Instant>,
    phase_until: Instant,
    bubble_closed_at: Option<Instant>,
    last_window_poll: Instant,
    last_active_window: Option<isize>,
    copied_action: Option<usize>,
    follow_up: String,
    mic_sender: Sender<String>,
    mic_receiver: Receiver<String>,
    mic_running: bool,
    tutorial_open: bool,
    tutorial_step: usize,
    watchlist: Vec<String>,
    sidecar_open: bool,
    fast_model: bool,
    chat_model: String,
    available_models: Vec<String>,
    model_status: String,
    model_sender: Sender<Result<Vec<String>, String>>,
    model_receiver: Receiver<Result<Vec<String>, String>>,
    digest_open: bool,
    chat_open: bool,
    chat_messages: Vec<ChatMessage>,
    context_pins: Vec<String>,
    attachments: Vec<String>,
    chat_sender: Sender<Result<String, String>>,
    chat_receiver: Receiver<Result<String, String>>,
    chat_pending: bool,
    mute_voice: bool,
    settings_open: bool,
    settings: Settings,
    settings_status: String,
    previous_target: Option<isize>,
}

impl SentinelPalApp {
    fn model_config_for(settings: &Settings) -> ModelConfig {
        let api_key = std::env::var("SENTINELPAL_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .or_else(|| {
                std::env::var("GEMINI_API_KEY")
                    .ok()
                    .filter(|key| !key.trim().is_empty())
            })
            .or_else(|| {
                std::env::var("GOOGLE_API_KEY")
                    .ok()
                    .filter(|key| !key.trim().is_empty())
            });
        let default = ModelConfig {
            base_url: std::env::var("SENTINELPAL_BASE_URL")
                .unwrap_or_else(|_| {
                    if api_key.is_some()
                        && (std::env::var("GEMINI_API_KEY").is_ok()
                            || std::env::var("GOOGLE_API_KEY").is_ok())
                    {
                        "https://generativelanguage.googleapis.com/v1beta/openai/".into()
                    } else {
                        "http://localhost:11434/v1".into()
                    }
                }),
            api_key: api_key.clone(),
            fast_model: std::env::var("SENTINELPAL_FAST_MODEL")
                .unwrap_or_else(|_| {
                    if api_key.is_some()
                        && (std::env::var("GEMINI_API_KEY").is_ok()
                            || std::env::var("GOOGLE_API_KEY").is_ok())
                    {
                        "gemini-2.5-flash".into()
                    } else {
                        "qwen2-vl:7b".into()
                    }
                }),
            deep_model: std::env::var("SENTINELPAL_DEEP_MODEL")
                .unwrap_or_else(|_| "llama3.3:70b".into()),
        };
        ModelConfig {
            base_url: if settings.api_base_url.trim().is_empty() {
                default.base_url
            } else {
                settings.api_base_url.clone()
            },
            api_key: default.api_key,
            fast_model: if settings.ai_model.trim().is_empty() {
                default.fast_model
            } else {
                settings.ai_model.clone()
            },
            deep_model: default.deep_model,
        }
    }

    fn refresh_models(&mut self) {
        self.model_status = "Loading models...".into();
        let sender = self.model_sender.clone();
        let config = Self::model_config_for(&self.settings);
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Runtime::new() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = sender.send(Err(error.to_string()));
                    return;
                }
            };
            let result = runtime.block_on(list_models(&config));
            let _ = sender.send(result.map_err(|error| error.to_string()));
        });
    }

    fn tutorial_complete_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("SentinelPal").join("tutorial.complete")
    }

    fn tutorial_has_completed() -> bool {
        Self::tutorial_complete_path().is_file()
    }

    fn complete_tutorial(&self) -> bool {
        let path = Self::tutorial_complete_path();
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        std::fs::write(path, "completed\n").is_ok()
    }

    fn demo_bubble() -> SpeechBubble {
        SpeechBubble {
            diagnosis: "The SSH session appears to be healthy; first verify DNS and the listening socket.".into(),
            confidence: 0.82,
            actions: vec![
                ActionPill {
                    label: "Copy Check Cmd".into(),
                    kind: ActionKind::CopyCommand,
                    payload: "ss -tulpn".into(),
                    is_mutating: false,
                },
                ActionPill {
                    label: "Draft Customer Reply".into(),
                    kind: ActionKind::CopyReply,
                    payload: "Thanks for reporting this. We are checking the connection and listening services now.".into(),
                    is_mutating: false,
                },
                ActionPill {
                    label: "Deep Analyze".into(),
                    kind: ActionKind::DeepFollowUp,
                    payload: "Analyze this SSH context in more detail.".into(),
                    is_mutating: false,
                },
            ],
        }
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        Self::apply_theme(&cc.egui_ctx, settings.theme);
        let (mic_sender, mic_receiver) = channel();
        let (chat_sender, chat_receiver) = channel();
        let (model_sender, model_receiver) = channel();
        let chat_model = std::env::var("SENTINELPAL_CHAT_MODEL")
            .ok()
            .filter(|model| !model.trim().is_empty())
            .unwrap_or_else(|| settings.ai_model.clone());
        Self {
            bubble: Some(Self::demo_bubble()),
            bubble_open_at: Instant::now(),
            bubble_hovered: false,
            pinned: false,
            state: CompanionState::Watching,
            watching_until: Some(Instant::now() + Duration::from_secs(1)),
            phase_until: Instant::now() + Duration::from_secs(1),
            bubble_closed_at: None,
            last_window_poll: Instant::now(),
            last_active_window: None,
            copied_action: None,
            follow_up: String::new(),
            mic_sender,
            mic_receiver,
            mic_running: false,
            tutorial_open: !Self::tutorial_has_completed(),
            tutorial_step: 0,
            watchlist: Vec::new(),
            sidecar_open: false,
            fast_model: true,
            chat_model,
            available_models: Vec::new(),
            model_status: "Models are loaded from the configured API.".into(),
            model_sender,
            model_receiver,
            digest_open: false,
            chat_open: false,
            chat_messages: vec![ChatMessage {
                role: "Assistant",
                text: "The SSH session appears to be healthy; first verify DNS and the listening socket.".into(),
            }],
            context_pins: vec![
                "Window: prod-mail-02".into(),
                "Selection: 42 lines".into(),
                "Screenshot".into(),
            ],
            attachments: Vec::new(),
            chat_sender,
            chat_receiver,
            chat_pending: false,
            mute_voice: settings.mute_voice,
            settings_open: false,
            settings_status: String::new(),
            settings,
            previous_target: None,
        }
    }

    fn apply_theme(ctx: &egui::Context, theme: Theme) {
        let mut visuals = match theme {
            Theme::Dark => egui::Visuals::dark(),
            Theme::Light | Theme::System => egui::Visuals::light(),
        };
        if theme != Theme::Dark {
            visuals.extreme_bg_color = egui::Color32::from_rgb(250, 252, 255);
            visuals.window_fill = egui::Color32::from_rgba_unmultiplied(250, 252, 255, 242);
            visuals.panel_fill = egui::Color32::from_rgba_unmultiplied(250, 252, 255, 242);
        }
        ctx.set_visuals(visuals);
    }

    #[cfg(windows)]
    fn speak(text: &str) {
        let safe = text.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Speech; $s=New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak('{}')",
            safe
        );
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .spawn();
    }

    #[cfg(not(windows))]
    fn speak(_text: &str) {}

    fn start_microphone(&mut self) {
        if self.mic_running {
            return;
        }
        self.mic_running = true;
        let sender = self.mic_sender.clone();
        std::thread::spawn(move || {
            #[cfg(windows)]
            {
                let script = concat!(
                    "Add-Type -AssemblyName System.Speech;",
                    "$r=New-Object System.Speech.Recognition.SpeechRecognitionEngine;",
                    "$r.SetInputToDefaultAudioDevice();",
                    "$g=$r.CreateDictationGrammar();",
                    "$r.LoadGrammar($g);",
                    "$x=$r.Recognize();",
                    "if($x){[Console]::Out.Write($x.Text)}"
                );
                let output = Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-STA",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        script,
                    ])
                    .output();
                if let Ok(output) = output {
                    if output.status.success() {
                        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                        let _ = sender.send(text);
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = sender.send(
                    "Microphone speech recognition is not available on this platform.".to_string(),
                );
            }
        });
    }

    fn execute_instruction(&mut self, ctx: &egui::Context, instruction: &str) -> String {
        let lower = instruction.to_ascii_lowercase();
        let response = if lower.contains("minimize") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            "Minimized.".to_string()
        } else if lower.contains("restore") || lower.contains("show") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            "Restored.".to_string()
        } else if lower.contains("move") && lower.contains("left") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(24.0, 24.0)));
            "Moved to the left.".to_string()
        } else if lower.contains("move") && lower.contains("right") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                1000.0, 24.0,
            )));
            "Moved to the right.".to_string()
        } else if lower.contains("top") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                400.0, 24.0,
            )));
            "Moved to the top.".to_string()
        } else if lower.contains("bottom") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                400.0, 700.0,
            )));
            "Moved to the bottom.".to_string()
        } else if lower.contains("center") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                500.0, 300.0,
            )));
            "Centered.".to_string()
        } else if lower.contains("pin") {
            self.pinned = true;
            "Pinned.".to_string()
        } else if lower.contains("unpin") {
            self.pinned = false;
            "Unpinned.".to_string()
        } else if lower.contains("help") {
            "Try: minimize, restore, move left/right/top/bottom/center, pin, or unpin.".to_string()
        } else {
            format!(
                "I heard: {}. Basic instructions are available; say help for examples.",
                instruction
            )
        };

        if let Some(bubble) = &mut self.bubble {
            bubble.diagnosis = response.clone();
        }
        self.state = CompanionState::Speaking;
        self.phase_until = Instant::now() + Duration::from_secs(4);
        if !self.mute_voice {
            Self::speak(&response);
        }
        response
    }

    fn paint_avatar(&self, ui: &mut egui::Ui) {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(150.0, 178.0), egui::Sense::hover());
        let painter = ui.painter();
        let center = rect.center() + egui::vec2(0.0, -12.0);

        painter.circle_filled(
            center + egui::vec2(0.0, 13.0),
            68.0,
            egui::Color32::from_rgba_unmultiplied(91, 111, 255, 22),
        );
        painter.circle_filled(center, 58.0, egui::Color32::from_rgb(224, 231, 246));
        painter.circle_stroke(
            center,
            58.0,
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(75, 91, 255)),
        );
        painter.circle_filled(
            center + egui::vec2(0.0, 2.0),
            49.0,
            egui::Color32::from_rgb(246, 249, 255),
        );
        painter.circle_filled(
            center + egui::vec2(0.0, 7.0),
            39.0,
            egui::Color32::from_rgb(24, 28, 46),
        );

        let pointer = response.hover_pos().unwrap_or(center);
        let raw_gaze = (pointer - center) / 18.0;
        let gaze = egui::vec2(raw_gaze.x.clamp(-3.0, 3.0), raw_gaze.y.clamp(-2.0, 2.0));
        for x in [-16.0, 16.0] {
            painter.circle_filled(
                center + egui::vec2(x, 1.0) + gaze,
                5.0,
                egui::Color32::from_rgb(105, 224, 255),
            );
            painter.circle_filled(
                center + egui::vec2(x, 1.0) + gaze,
                2.0,
                egui::Color32::from_rgb(245, 249, 255),
            );
        }

        painter.line_segment(
            [
                center + egui::vec2(-8.0, 24.0),
                center + egui::vec2(8.0, 24.0),
            ],
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(105, 224, 255)),
        );

        for x in [-51.0, 51.0] {
            painter.circle_filled(
                center + egui::vec2(x, -8.0),
                10.0,
                egui::Color32::from_rgb(230, 235, 246),
            );
            painter.circle_stroke(
                center + egui::vec2(x, -8.0),
                10.0,
                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(91, 111, 255)),
            );
        }

        let accent = match self.state {
            CompanionState::Watching => egui::Color32::from_rgb(57, 204, 142),
            CompanionState::Thinking => egui::Color32::from_rgb(255, 184, 77),
            CompanionState::Speaking => egui::Color32::from_rgb(75, 91, 255),
        };
        let status = match self.state {
            CompanionState::Watching => "WATCHING",
            CompanionState::Thinking => "THINKING",
            CompanionState::Speaking => "SPEAKING",
        };
        painter.circle_filled(
            egui::pos2(rect.center().x - 5.0, rect.bottom() - 8.0),
            4.0,
            accent,
        );
        painter.text(
            egui::pos2(rect.center().x + 3.0, rect.bottom() - 8.0),
            egui::Align2::LEFT_CENTER,
            status,
            egui::FontId::proportional(10.0),
            egui::Color32::from_rgb(52, 58, 78),
        );
    }

    fn copy_text(&mut self, text: &str) -> bool {
        if let Ok(mut clipboard) = Clipboard::new() {
            clipboard.set_text(text).is_ok()
        } else {
            false
        }
    }

    fn send_chat(&mut self, prompt: String) {
        if self.chat_pending {
            return;
        }
        self.chat_pending = true;
        let mut history: Vec<(String, String)> = self
            .chat_messages
            .iter()
            .filter(|message| message.role != "Assistant" || message.text != "Thinking...")
            .map(|message| (message.role.to_string(), message.text.clone()))
            .collect();
        if history
            .last()
            .map(|(role, content)| role != "You" || content != &prompt)
            .unwrap_or(true)
        {
            history.push(("You".to_string(), prompt));
        }
        self.chat_messages.push(ChatMessage {
            role: "Assistant",
            text: "Thinking...".into(),
        });
        let sender = self.chat_sender.clone();
        let fast = self.fast_model;
        let chat_model = self.chat_model.trim().to_string();
        let config = Self::model_config_for(&self.settings);
        let language = self.settings.language.prompt_name().to_string();
        let prompt_context = self.settings.prompt_context();
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Runtime::new() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = sender.send(Err(error.to_string()));
                    return;
                }
            };
            let mut system = format!(
                "You are SentinelPal, a concise sysadmin assistant. Respond in {language}. Keep spoken summaries to 1-2 sentences and put commands or drafts in the visual response."
            );
            if !prompt_context.trim().is_empty() {
                system.push_str("\n\nUse the following local configuration and knowledge as context:\n");
                system.push_str(&prompt_context);
            }
            let route = if fast {
                ModelRoute::Fast
            } else {
                ModelRoute::Deep
            };
            let history_refs: Vec<(&str, &str)> = history
                .iter()
                .map(|(role, content)| (role.as_str(), content.as_str()))
                .collect();
            let result = if chat_model.is_empty() {
                runtime.block_on(chat(&config, &system, &history_refs, route))
            } else {
                runtime.block_on(chat_with_model(
                    &config,
                    &system,
                    &history_refs,
                    &chat_model,
                ))
            };
            let _ = sender.send(result.map_err(|error| error.to_string()));
        });
    }

    fn paste_now(&mut self, payload: &str) -> bool {
        if !self.copy_text(payload) {
            return false;
        }
        #[cfg(windows)]
        {
            if let Some(target) = self.previous_target {
                let restore_script = format!(
                    "Add-Type @'\nusing System;\nusing System.Runtime.InteropServices;\npublic class SentinelFocus {{ [DllImport(\"user32.dll\")] public static extern bool SetForegroundWindow(IntPtr hWnd); }}\n'@; [SentinelFocus]::SetForegroundWindow([IntPtr]({target}))"
                );
                let _ = Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        &restore_script,
                    ])
                    .status();
            }
            let terminal = std::env::var("SENTINELPAL_TARGET_PROCESS")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let keys = if ["windowsterminal", "putty", "wezterm-gui"]
                .iter()
                .any(|name| terminal.contains(name))
            {
                "^+v"
            } else {
                "^v"
            };
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{}')",
                keys
            );
            Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &script,
                ])
                .status()
                .is_ok()
        }
        #[cfg(not(windows))]
        {
            let terminal = std::env::var("SENTINELPAL_TARGET_PROCESS")
                .unwrap_or_default()
                .to_ascii_lowercase();
            let is_terminal = [
                "terminal",
                "konsole",
                "gnome",
                "kitty",
                "wezterm",
                "alacritty",
            ]
            .iter()
            .any(|name| terminal.contains(name));
            let wtype_args = if is_terminal {
                vec![
                    "-M", "ctrl", "-M", "shift", "-P", "v", "-m", "shift", "-m", "ctrl",
                ]
            } else {
                vec!["-M", "ctrl", "-P", "v", "-m", "ctrl"]
            };
            let status = if Command::new("wtype").args(wtype_args).status().is_ok() {
                true
            } else if is_terminal {
                Command::new("ydotool")
                    .args(["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"])
                    .status()
                    .is_ok()
            } else {
                Command::new("ydotool")
                    .args(["key", "29:1", "47:1", "47:0", "29:0"])
                    .status()
                    .is_ok()
            };
            status
        }
    }
}

impl eframe::App for SentinelPalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        if let Some(result) = self.model_receiver.try_iter().last() {
            match result {
                Ok(models) => {
                    self.available_models = models;
                    self.model_status = format!(
                        "{} model{} available",
                        self.available_models.len(),
                        if self.available_models.len() == 1 { "" } else { "s" }
                    );
                }
                Err(error) => {
                    self.model_status = format!("Model discovery failed: {error}");
                }
            }
        }
        if let Some(result) = self.chat_receiver.try_iter().last() {
            self.chat_pending = false;
            self.chat_messages
                .retain(|message| message.role != "Assistant" || message.text != "Thinking...");
            match result {
                Ok(text) => {
                    self.chat_messages.push(ChatMessage {
                        role: "Assistant",
                        text,
                    });
                }
                Err(error) => {
                    self.chat_messages.push(ChatMessage {
                        role: "Assistant",
                        text: format!("Model request failed: {error}"),
                    });
                }
            }
        }
        if let Some(text) = self.mic_receiver.try_iter().last() {
            self.mic_running = false;
            if !text.is_empty() {
                self.follow_up = text.clone();
                self.execute_instruction(ctx, &text);
            }
        }
        let ctrl_v = ctx.input(|input| input.modifiers.ctrl && input.key_pressed(egui::Key::V));
        if ctrl_v {
            if let Ok(mut clipboard) = Clipboard::new() {
                if let Ok(image) = clipboard.get_image() {
                    self.attachments
                        .push(format!("Clipboard image {}×{}", image.width, image.height));
                } else if let Ok(text) = clipboard.get_text() {
                    if !text.trim().is_empty() {
                        self.attachments.push(format!("Clipboard text: {}", text));
                    }
                }
            }
        }
        let dropped_files: Vec<String> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.as_ref())
                .map(|path| path.display().to_string())
                .collect()
        });
        for path in dropped_files {
            self.attachments.push(format!("File: {path}"));
        }

        if now >= self.phase_until {
            self.state = match self.state {
                CompanionState::Watching => CompanionState::Speaking,
                CompanionState::Speaking => CompanionState::Watching,
                CompanionState::Thinking => CompanionState::Speaking,
            };
            self.phase_until = now
                + if self.state == CompanionState::Watching {
                    Duration::from_secs(1)
                } else {
                    Duration::from_secs(4)
                };
        }

        if self.state == CompanionState::Watching
            && self
                .watching_until
                .is_some_and(|until| Instant::now() >= until)
        {
            self.watching_until = None;
        }
        if let Some(_) = self.bubble.as_ref() {
            if !self.tutorial_open
                && !self.pinned
                && !self.chat_open
                && !self.bubble_hovered
                && self.bubble_open_at.elapsed() >= Duration::from_secs(12)
            {
                self.bubble = None;
                self.bubble_closed_at = Some(now);
                self.state = CompanionState::Watching;
                self.phase_until = now + Duration::from_secs(1);
            }
        }

        if !self.tutorial_open
            && self.bubble.is_none()
            && self
                .bubble_closed_at
                .is_some_and(|closed| now.duration_since(closed) >= Duration::from_secs(5))
        {
            self.bubble = Some(Self::demo_bubble());
            self.bubble_open_at = now;
            self.bubble_closed_at = None;
            self.state = CompanionState::Speaking;
            self.phase_until = now + Duration::from_secs(4);
        }

        #[cfg(windows)]
        if now.duration_since(self.last_window_poll) >= Duration::from_millis(250) {
            self.last_window_poll = now;
            if let Some((window, rect)) = windows_active::foreground_window_rect("SentinelPal") {
                self.previous_target = Some(window);
                if self.last_active_window != Some(window) {
                    self.last_active_window = Some(window);
                    let overlay_width = 960.0_f32;
                    let x = (rect.right as f32 - overlay_width - 24.0).max(rect.left as f32 + 24.0);
                    let y = (rect.top as f32 + 24.0).max(0.0);
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
                }
            }
        }

        let panel_frame = egui::Frame::none().fill(egui::Color32::TRANSPARENT);
        egui::CentralPanel::default().frame(panel_frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let drag_width = (ui.available_width() - 58.0).max(80.0);
                let (drag_rect, drag_response) =
                    ui.allocate_exact_size(egui::vec2(drag_width, 24.0), egui::Sense::drag());
                ui.painter().text(
                    drag_rect.left_top() + egui::vec2(8.0, 4.0),
                    egui::Align2::LEFT_TOP,
                    "SENTINELPAL",
                    egui::FontId::proportional(12.0),
                    egui::Color32::from_rgb(52, 58, 78),
                );
                if drag_response.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if ui.small_button("—").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                if ui.small_button("⚙").clicked() {
                    self.settings_open = !self.settings_open;
                }
                if ui.small_button("×").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::BOTTOM), |ui| {
                ui.add_enabled_ui(true, |ui| self.paint_avatar(ui));

                if let Some(bubble) = self.bubble.clone() {
                    let bubble_width = if self.chat_open { 700.0_f32 } else { 520.0_f32 };
                    egui::Frame::popup(ui.style())
                        .fill(egui::Color32::from_rgba_unmultiplied(250, 252, 255, 248))
                        .rounding(16.0)
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(164, 176, 231)))
                        .show(ui, |ui| {
                            ui.set_width(bubble_width);
                            self.bubble_hovered = ui.ui_contains_pointer();

                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("SSH TRIAGE").strong().small().color(egui::Color32::from_rgb(63, 78, 224)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("x").clicked() {
                                        self.bubble = None;
                                        self.bubble_closed_at = Some(now);
                                        self.state = CompanionState::Watching;
                                        self.phase_until = now + Duration::from_secs(1);
                                    }
                                    if ui.small_button(if self.pinned { "Unpin" } else { "Pin" }).clicked() {
                                        self.pinned = !self.pinned;
                                    }
                                    if ui.small_button(if self.chat_open { "Close Chat" } else { "Chat" }).clicked() {
                                        self.chat_open = !self.chat_open;
                                    }
                                });
                            });
                            if self.chat_open {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label("Chat model:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.chat_model)
                                            .hint_text("Blank: use Fast/Deep route")
                                            .desired_width(220.0),
                                    );
                                    egui::ComboBox::from_id_salt("available_chat_models")
                                        .selected_text("Choose discovered")
                                        .show_ui(ui, |ui| {
                                            let available_models = self.available_models.clone();
                                            for model in available_models {
                                                if ui.selectable_label(false, &model).clicked() {
                                                    self.chat_model = model;
                                                }
                                            }
                                        });
                                    if ui.button("Refresh").clicked() {
                                        self.refresh_models();
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(&self.model_status)
                                        .small()
                                        .color(egui::Color32::from_rgb(102, 108, 130)),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    let mut removed = None;
                                    for (index, pin) in self.context_pins.iter().enumerate() {
                                        egui::Frame::none()
                                            .fill(egui::Color32::from_rgb(232, 236, 255))
                                            .rounding(10.0)
                                            .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(egui::RichText::new(pin).small().color(egui::Color32::from_rgb(54, 65, 154)));
                                                    if ui.small_button("×").clicked() {
                                                        removed = Some(index);
                                                    }
                                                });
                                            });
                                    }
                                    if let Some(index) = removed {
                                        self.context_pins.remove(index);
                                    }
                                    if ui.button("+ Pin").clicked() {
                                        self.context_pins.push("Window: current context".into());
                                    }
                                    if ui.button("Refresh View").clicked() {
                                        self.context_pins.push("View refreshed".into());
                                    }
                                });
                                ui.separator();
                                let chat_messages = self.chat_messages.clone();
                                egui::ScrollArea::vertical()
                                    .id_salt("chat_thread")
                                    .max_height(210.0)
                                    .stick_to_bottom(true)
                                    .show(ui, |ui| {
                                        for message in &chat_messages {
                                            let is_assistant = message.role == "Assistant";
                                            egui::Frame::none()
                                                .fill(if is_assistant {
                                                    egui::Color32::from_rgb(243, 245, 252)
                                                } else {
                                                    egui::Color32::from_rgb(227, 233, 255)
                                                })
                                                .rounding(10.0)
                                                .inner_margin(10.0)
                                                .show(ui, |ui| {
                                                    ui.set_max_width(bubble_width - 56.0);
                                                    ui.label(egui::RichText::new(message.role).small().strong().color(egui::Color32::from_rgb(63, 78, 224)));
                                                    ui.label(&message.text);
                                                    if ui.small_button("Copy").clicked() {
                                                        self.copy_text(&message.text);
                                                    }
                                                });
                                            ui.add_space(6.0);
                                        }
                                    });
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(&bubble.diagnosis).color(egui::Color32::from_rgb(38, 43, 60)).size(15.0));
                            ui.label(egui::RichText::new(format!("Confidence {:.0}%", bubble.confidence * 100.0)).small().color(egui::Color32::from_rgb(102, 108, 130)));
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.fast_model, "Fast model");
                                if ui.checkbox(&mut self.mute_voice, "Mute voice").changed() {
                                    self.settings.mute_voice = self.mute_voice;
                                }
                                if ui.button(if self.sidecar_open { "Close sidecar" } else { "Watchlist sidecar" }).clicked() {
                                    self.sidecar_open = !self.sidecar_open;
                                }
                                if ui.button("Shift digest").clicked() {
                                    self.digest_open = !self.digest_open;
                                }
                            });
                            if self.fast_model {
                                ui.label(egui::RichText::new("Fast route: lower estimated cost/latency").small().color(egui::Color32::from_rgb(102, 108, 130)));
                            } else {
                                ui.label(egui::RichText::new("Deep route: explicit heavy-model analysis").small().color(egui::Color32::from_rgb(196, 125, 25)));
                            }
                            ui.separator();

                            ui.horizontal_wrapped(|ui| {
                                for (index, action) in bubble.actions.iter().enumerate() {
                                    let is_copied = self.copied_action == Some(index);
                                    let mut text = if is_copied { "Copied".into() } else { action.label.clone() };
                                    if action.is_mutating {
                                        text = format!("[CAUTION] {text}");
                                    }
                                    if ui.button(text).clicked() {
                                        if action.kind == ActionKind::DeepFollowUp {
                                            self.state = CompanionState::Thinking;
                                            self.phase_until = now + Duration::from_secs(3);
                                        } else if self.copy_text(&action.payload) {
                                            self.copied_action = Some(index);
                                        }
                                    }
                                    if ui.button("Paste Now").clicked() {
                                        let _ = self.paste_now(&action.payload);
                                    }
                                }
                            });

                            ui.separator();
                            if !self.attachments.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    let mut removed = None;
                                    for (index, attachment) in self.attachments.iter().enumerate() {
                                        if ui.small_button(format!("{attachment} ×")).clicked() {
                                            removed = Some(index);
                                        }
                                    }
                                    if let Some(index) = removed {
                                        self.attachments.remove(index);
                                    }
                                });
                                let attachment_note = if self.settings.share_attachments_with_ai {
                                    "Attachments are included in AI requests"
                                } else {
                                    "Attachments stay local (enable sharing in Settings)"
                                };
                                ui.label(egui::RichText::new(attachment_note).small());
                            }
                            ui.horizontal(|ui| {
                                let response = ui.add(
                                    egui::TextEdit::singleline(&mut self.follow_up)
                                        .hint_text("Ask follow-up...")
                                        .desired_width(310.0),
                                );
                                if ui
                                    .add_enabled(!self.chat_pending, egui::Button::new("Send"))
                                    .clicked()
                                    || (!self.chat_pending
                                        && response.lost_focus()
                                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                                {
                                    if !self.follow_up.trim().is_empty() {
                                        let instruction = self.follow_up.clone();
                                        self.chat_messages.push(ChatMessage {
                                            role: "You",
                                            text: instruction.clone(),
                                        });
                                        if self.chat_open {
                                            let mut prompt = instruction;
                                            if !self.context_pins.is_empty() {
                                                prompt.push_str("\n\nContext pins:\n");
                                                prompt.push_str(&self.context_pins.join("\n"));
                                            }
                                            if self.settings.share_attachments_with_ai && !self.attachments.is_empty() {
                                                prompt.push_str("\n\nAttachments:\n");
                                                prompt.push_str(&self.attachments.join("\n"));
                                            }
                                            self.send_chat(prompt);
                                        } else {
                                            self.execute_instruction(ctx, &instruction);
                                        }
                                        self.follow_up.clear();
                                    }
                                }
                                let mic_response = ui.button(if self.mic_running {
                                    "Listening..."
                                } else {
                                    "Hold Mic (PTT)"
                                });
                                if mic_response.hovered()
                                    && ctx.input(|input| input.pointer.primary_down())
                                {
                                    self.start_microphone();
                                }
                            });
                        });
                }

                if self.sidecar_open {
                    egui::Window::new("Watchlist Sidecar")
                        .collapsible(false)
                        .default_pos([820.0, 80.0])
                        .show(ctx, |ui| {
                            ui.label("Pinned contexts to compare on re-watch:");
                            for window in &self.watchlist {
                                ui.label(window);
                            }
                            if ui.button("Pin current context").clicked() {
                                self.watchlist.push("Current active window".to_string());
                            }
                            if ui.button("Clear").clicked() {
                                self.watchlist.clear();
                            }
                        });
                }
                if self.digest_open {
                    egui::Window::new("Shift Digest")
                        .collapsible(false)
                        .default_pos([820.0, 300.0])
                        .show(ctx, |ui| {
                            ui.label("Generate with: sentinelctl digest");
                            ui.label("The SQLite incident bundle export is Markdown-compatible.");
                        });
                }
            });
        });

        if self.settings_open {
            let mut close = false;
            let mut save = false;
            let mut reset = false;
            egui::Window::new("Settings")
                .collapsible(false)
                .resizable(false)
                .default_width(430.0)
                .default_pos([180.0, 70.0])
                .show(ctx, |ui| {
                    ui.heading("Appearance");
                    ui.horizontal(|ui| {
                        ui.label("Theme:");
                        ui.radio_value(&mut self.settings.theme, Theme::Light, "Light");
                        ui.radio_value(&mut self.settings.theme, Theme::Dark, "Dark");
                        ui.radio_value(&mut self.settings.theme, Theme::System, "System");
                    });

                    ui.add_space(8.0);
                    ui.heading("AI");
                    ui.label("API base URL");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.api_base_url)
                            .desired_width(390.0),
                    );
                    ui.label("Chat model");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.ai_model)
                            .desired_width(390.0),
                    );
                    ui.label("Knowledge base folder (Markdown/text)");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.knowledge_base_folder)
                            .desired_width(390.0),
                    );
                    ui.label("soul.md path");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.soul_md_path)
                            .desired_width(390.0),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Language:");
                        egui::ComboBox::from_id_salt("settings_language")
                            .selected_text(self.settings.language.label())
                            .show_ui(ui, |ui| {
                                for language in [
                                    Language::English,
                                    Language::Spanish,
                                    Language::French,
                                    Language::German,
                                    Language::Japanese,
                                ] {
                                    ui.selectable_value(
                                        &mut self.settings.language,
                                        language,
                                        language.label(),
                                    );
                                }
                            });
                    });

                    ui.add_space(8.0);
                    ui.heading("Privacy");
                    ui.checkbox(
                        &mut self.settings.share_attachments_with_ai,
                        "Share attachments with AI requests",
                    );
                    ui.checkbox(
                        &mut self.settings.persist_screenshots,
                        "Persist screenshots (not recommended)",
                    );
                    ui.checkbox(&mut self.settings.mute_voice, "Mute voice output");

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            save = true;
                        }
                        if ui.button("Reset").clicked() {
                            reset = true;
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                    if !self.settings_status.is_empty() {
                        ui.label(&self.settings_status);
                    }
                });
            if save {
                Self::apply_theme(ctx, self.settings.theme);
                self.chat_model = self.settings.ai_model.clone();
                self.mute_voice = self.settings.mute_voice;
                self.settings_status = match self.settings.save() {
                    Ok(()) => "Settings saved.".into(),
                    Err(error) => format!("Could not save settings: {error}"),
                };
            }
            if reset {
                self.settings = Settings::default();
                self.settings_status = "Defaults restored; choose Save to persist.".into();
                Self::apply_theme(ctx, self.settings.theme);
            }
            if close {
                self.settings_open = false;
            }
        }

        if self.tutorial_open {
            let steps = [
                (
                    "Welcome to SentinelPal",
                    "SentinelPal is a desktop companion for sysadmin and technical-support work.",
                    "It watches only when you ask it to and stays near the active window.",
                ),
                (
                    "Move and control it",
                    "Drag the SentinelPal title bar to move the companion.",
                    "Use _ to minimize and × to close. The tray and restore controls remain available.",
                ),
                (
                    "Talk or type",
                    "Use the follow-up field to give basic instructions.",
                    "Try help, restore, move left, pin, or unpin. On Windows, Mic uses local speech recognition.",
                ),
                (
                    "Use triage actions",
                    "The speech bubble provides a diagnosis and one-click actions.",
                    "Copy commands are copied instead of executed. Mutating commands are marked with caution.",
                ),
                (
                    "Ready?",
                    "You can finish the walkthrough now or skip it.",
                    "SentinelPal respects its sensitive-window and RAM-only capture privacy defaults.",
                ),
            ];
            let (title, intro, detail) = steps[self.tutorial_step];
            let is_last = self.tutorial_step + 1 == steps.len();

            egui::Window::new(title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(390.0);
                    ui.label(egui::RichText::new(intro).strong());
                    ui.add_space(8.0);
                    ui.label(detail);
                    ui.add_space(12.0);
                    ui.label(format!(
                        "Step {} of {}",
                        self.tutorial_step + 1,
                        steps.len()
                    ));

                    ui.horizontal(|ui| {
                        if ui.button("Skip").clicked() {
                            let _ = self.complete_tutorial();
                            self.tutorial_open = false;
                        }
                        if self.tutorial_step > 0 && ui.button("Back").clicked() {
                            self.tutorial_step -= 1;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if is_last {
                                if ui.button("Finish").clicked() {
                                    let _ = self.complete_tutorial();
                                    self.tutorial_open = false;
                                }
                            } else if ui.button("Next").clicked() {
                                self.tutorial_step += 1;
                            }
                        });
                    });
                });
        }

        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    let _tray = tray::start().expect("failed to create SentinelPal system tray");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SentinelPal",
        options,
        Box::new(|cc| Ok(Box::new(SentinelPalApp::new(cc)))),
    )
}
