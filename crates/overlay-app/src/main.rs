use arboard::Clipboard;
use eframe::egui;
use sentinel_core_types::{ActionKind, ActionPill, SpeechBubble};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod tray;

#[derive(Clone, Copy, PartialEq)]
enum CompanionState {
    Idle,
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
    copied_action: Option<usize>,
    follow_up: String,
}

impl SentinelPalApp {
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
        Self {
            bubble: Some(Self::demo_bubble()),
            bubble_open_at: Instant::now(),
            bubble_hovered: false,
            pinned: false,
            state: CompanionState::Watching,
            watching_until: Some(Instant::now() + Duration::from_secs(1)),
            copied_action: None,
            follow_up: String::new(),
        }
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
            CompanionState::Idle => ("IDLE", egui::Color32::LIGHT_GRAY),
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
        if self.state == CompanionState::Watching
            && self.watching_until.is_some_and(|until| Instant::now() >= until)
        {
            self.state = CompanionState::Speaking;
            self.watching_until = None;
        }
        if let Some(_) = self.bubble.as_ref() {
            if !self.pinned
                && !self.bubble_hovered
                && self.bubble_open_at.elapsed() >= Duration::from_secs(12)
            {
                self.bubble = None;
                self.state = CompanionState::Idle;
            }
        }

        let panel_frame = egui::Frame::none().fill(egui::Color32::TRANSPARENT);
        egui::CentralPanel::default().frame(panel_frame).show(ctx, |ui| {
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
                                        self.state = CompanionState::Idle;
                                    }
                                    if ui.small_button(if self.pinned { "Unpin" } else { "Pin" }).clicked() {
                                        self.pinned = !self.pinned;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(&bubble.diagnosis);
                            ui.label(egui::RichText::new(format!("Confidence {:.0}%", bubble.confidence * 100.0)).small());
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
                                        self.state = CompanionState::Thinking;
                                        self.follow_up.clear();
                                    }
                                }
                            });
                        });
                }
            });
        });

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
