use arboard::Clipboard;
use eframe::egui;
use sentinel_core_types::{ActionKind, ActionPill, SpeechBubble};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use std::path::PathBuf;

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
    digest_open: bool,
}

impl SentinelPalApp {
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

    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let (mic_sender, mic_receiver) = channel();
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
            digest_open: false,
        }
    }

    #[cfg(windows)]
    fn speak(text: &str) {
        let safe = text.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Speech; $s=New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak('{}')",
            safe
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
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
                    .args(["-NoProfile", "-STA", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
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
                let _ = sender.send("Microphone speech recognition is not available on this platform.".to_string());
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
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(1000.0, 24.0)));
            "Moved to the right.".to_string()
        } else if lower.contains("top") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(400.0, 24.0)));
            "Moved to the top.".to_string()
        } else if lower.contains("bottom") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(400.0, 700.0)));
            "Moved to the bottom.".to_string()
        } else if lower.contains("center") {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(500.0, 300.0)));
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
            format!("I heard: {}. Basic instructions are available; say help for examples.", instruction)
        };

        if let Some(bubble) = &mut self.bubble {
            bubble.diagnosis = response.clone();
        }
        self.state = CompanionState::Speaking;
        self.phase_until = Instant::now() + Duration::from_secs(4);
        Self::speak(&response);
        response
    }

    fn paint_avatar(&self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(96.0, 112.0), egui::Sense::hover());
        let painter = ui.painter();
        let center = rect.center();
        let head = egui::Rect::from_center_size(center + egui::vec2(0.0, -14.0), egui::vec2(76.0, 76.0));
        painter.circle_filled(head.center(), 38.0, egui::Color32::from_rgb(90, 160, 220));
        painter.circle_filled(head.center() + egui::vec2(0.0, 4.0), 31.0, egui::Color32::from_rgb(235, 205, 170));

        let pointer = response.hover_pos().unwrap_or(head.center());
        let raw_gaze = (pointer - head.center()) / 8.0;
        let gaze = egui::vec2(
            raw_gaze.x.clamp(-3.0, 3.0),
            raw_gaze.y.clamp(-3.0, 3.0),
        );
        for x in [-16.0, 16.0] {
            painter.circle_filled(head.center() + egui::vec2(x, -8.0) + gaze, 5.0, egui::Color32::WHITE);
            painter.circle_filled(head.center() + egui::vec2(x, -8.0) + gaze, 2.0, egui::Color32::BLACK);
        }

        let status = match self.state {
            CompanionState::Watching => ("WATCH", egui::Color32::from_rgb(80, 220, 120)),
            CompanionState::Thinking => ("THINK", egui::Color32::from_rgb(240, 190, 70)),
            CompanionState::Speaking => ("SPEAK", egui::Color32::from_rgb(90, 160, 220)),
        };
        painter.text(
            egui::pos2(head.center().x, rect.bottom() - 3.0),
            egui::Align2::CENTER_BOTTOM,
            status.0,
            egui::FontId::proportional(10.0),
            status.1,
        );
    }

    fn copy_text(&mut self, text: &str) -> bool {
        if let Ok(mut clipboard) = Clipboard::new() {
            clipboard.set_text(text).is_ok()
        } else {
            false
        }
    }
}

impl eframe::App for SentinelPalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        if let Some(text) = self.mic_receiver.try_iter().last() {
            self.mic_running = false;
            if !text.is_empty() {
                self.follow_up = text.clone();
                self.execute_instruction(ctx, &text);
            }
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
            && self.watching_until.is_some_and(|until| Instant::now() >= until)
        {
            self.watching_until = None;
        }
        if let Some(_) = self.bubble.as_ref() {
            if !self.tutorial_open
                && !self.pinned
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
                if self.last_active_window != Some(window) {
                    self.last_active_window = Some(window);
                    let overlay_width = 560.0_f32;
                    let x = (rect.right as f32 - overlay_width - 24.0)
                        .max(rect.left as f32 + 24.0);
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
                    "SentinelPal",
                    egui::FontId::proportional(13.0),
                    egui::Color32::from_gray(220),
                );
                if drag_response.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if ui.small_button("_").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                if ui.small_button("x").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::BOTTOM), |ui| {
                ui.add_enabled_ui(true, |ui| self.paint_avatar(ui));

                if let Some(bubble) = self.bubble.clone() {
                    let bubble_width = 410.0_f32;
                    egui::Frame::popup(ui.style())
                        .fill(egui::Color32::from_rgba_unmultiplied(28, 32, 38, 238))
                        .rounding(12.0)
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_gray(95)))
                        .show(ui, |ui| {
                            ui.set_width(bubble_width);
                            self.bubble_hovered = ui.ui_contains_pointer();

                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("SSH TRIAGE").strong().small().color(egui::Color32::from_rgb(110, 190, 255)));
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
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(&bubble.diagnosis);
                            ui.label(egui::RichText::new(format!("Confidence {:.0}%", bubble.confidence * 100.0)).small());
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.fast_model, "Fast model");
                                if ui.button(if self.sidecar_open { "Close sidecar" } else { "Watchlist sidecar" }).clicked() {
                                    self.sidecar_open = !self.sidecar_open;
                                }
                                if ui.button("Shift digest").clicked() {
                                    self.digest_open = !self.digest_open;
                                }
                            });
                            if self.fast_model {
                                ui.label(egui::RichText::new("Fast route: lower estimated cost/latency").small());
                            } else {
                                ui.label(egui::RichText::new("Deep route: explicit heavy-model analysis").small().color(egui::Color32::from_rgb(240,190,70)));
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
                                }
                            });

                            ui.separator();
                            ui.horizontal(|ui| {
                                let response = ui.add(
                                    egui::TextEdit::singleline(&mut self.follow_up)
                                        .hint_text("Ask follow-up...")
                                        .desired_width(310.0),
                                );
                                if ui.button("Send").clicked()
                                    || (response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                                {
                                    if !self.follow_up.trim().is_empty() {
                                        let instruction = self.follow_up.clone();
                                        self.execute_instruction(ctx, &instruction);
                                        self.follow_up.clear();
                                    }
                                }
                                if ui
                                    .button(if self.mic_running { "Listening..." } else { "Mic" })
                                    .clicked()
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
            .with_inner_size([560.0, 300.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SentinelPal",
        options,
        Box::new(|cc| Ok(Box::new(SentinelPalApp::new(cc)))),
    )
}
