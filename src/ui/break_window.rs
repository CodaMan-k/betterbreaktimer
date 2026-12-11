use crate::scheduler::format_time_since_last_break;
use crate::settings::{parse_hex_color, Settings};
use crate::ui::{
    attach_control_action, darker_ns_color_from_hex, ns_color_from_hex, ActionHandler,
};
use chrono::{DateTime, Local};
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSColor, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSPanel, NSScreen,
    NSScreenSaverWindowLevel, NSTextAlignment, NSTextField, NSView, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::rc::Rc;

const GRACE_PERIOD_MS: i64 = 60_000;
const TOTAL_COUNTDOWN_MS: i64 = 120_000;
const FADE_IN_MS: f64 = 250.0;
const FADE_OUT_MS: f64 = 350.0;

#[derive(Clone, Copy, Debug)]
enum BreakUiAction {
    StartBreakNow,
    PostponeBreak,
    SkipBreak,
    EndBreak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakUiOutcome {
    Postponed { skipped: bool },
    Ended { duration_ms: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakUiEvent {
    BreakStarted,
    PlayEndSound,
    Finished(BreakUiOutcome),
}

enum BreakWindowPhase {
    Closed,
    Notification {
        started_at: DateTime<Local>,
        settings: Settings,
        allow_postpone: bool,
        time_since_last_break_secs: i64,
    },
    Progress {
        started_at: DateTime<Local>,
        settings: Settings,
    },
    Closing {
        started_at: DateTime<Local>,
        outcome: BreakUiOutcome,
    },
}

struct PanelEntry {
    panel: Retained<NSPanel>,
    screen_frame: NSRect,
    visible_frame: NSRect,
    notif_title: Option<Retained<NSTextField>>,
    notif_fill: Option<Retained<NSView>>,
    notif_card_width: f64,
    notif_card_height: f64,
    progress_timer_label: Option<Retained<NSTextField>>,
    progress_bar_fill: Option<Retained<NSView>>,
    progress_bar_width: f64,
    progress_end_button: Option<Retained<NSButton>>,
    progress_text_hex: String,
    last_end_label_is_cancel: Option<bool>,
}

pub struct BreakWindowManager {
    mtm: MainThreadMarker,
    phase: BreakWindowPhase,
    entries: Vec<PanelEntry>,
    handlers: Vec<Retained<ActionHandler>>,
    pending_action: Rc<RefCell<Option<BreakUiAction>>>,
}

impl BreakWindowManager {
    pub fn new(mtm: MainThreadMarker) -> Self {
        Self {
            mtm,
            phase: BreakWindowPhase::Closed,
            entries: Vec::new(),
            handlers: Vec::new(),
            pending_action: Rc::new(RefCell::new(None)),
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.phase, BreakWindowPhase::Closed)
    }

    pub fn open(
        &mut self,
        now: DateTime<Local>,
        settings: Settings,
        immediately_start: bool,
        allow_postpone: bool,
        time_since_last_break_secs: i64,
    ) -> Vec<BreakUiEvent> {
        self.close_immediately();
        *self.pending_action.borrow_mut() = None;

        let screens = NSScreen::screens(self.mtm);
        let count = screens.count();
        if count == 0 {
            if let Some(main_screen) = NSScreen::mainScreen(self.mtm) {
                self.entries.push(self.create_panel_for_screen(&main_screen));
            }
        } else {
            for i in 0..count {
                let screen = screens.objectAtIndex(i);
                self.entries.push(self.create_panel_for_screen(&screen));
            }
        }

        if immediately_start {
            self.phase = BreakWindowPhase::Progress {
                started_at: now,
                settings,
            };
            self.setup_progress_views();
            self.show_all_panels();
            vec![BreakUiEvent::BreakStarted]
        } else {
            self.phase = BreakWindowPhase::Notification {
                started_at: now,
                settings,
                allow_postpone,
                time_since_last_break_secs,
            };
            self.setup_notification_views();
            self.show_all_panels();
            Vec::new()
        }
    }

    pub fn close_immediately(&mut self) {
        for entry in self.entries.drain(..) {
            entry.panel.orderOut(None);
            entry.panel.close();
        }
        self.handlers.clear();
        *self.pending_action.borrow_mut() = None;
        self.phase = BreakWindowPhase::Closed;
    }

    pub fn tick(&mut self, now: DateTime<Local>) -> Vec<BreakUiEvent> {
        let mut events = Vec::new();

        let pending = self.pending_action.borrow_mut().take();
        if let Some(action) = pending {
            match action {
                BreakUiAction::StartBreakNow => {
                    if let BreakWindowPhase::Notification { settings, .. } = &self.phase {
                        let settings = settings.clone();
                        self.phase = BreakWindowPhase::Progress {
                            started_at: now,
                            settings,
                        };
                        self.setup_progress_views();
                        self.show_all_panels();
                        events.push(BreakUiEvent::BreakStarted);
                        return events;
                    }
                }
                BreakUiAction::PostponeBreak => {
                    self.phase = BreakWindowPhase::Closing {
                        started_at: now,
                        outcome: BreakUiOutcome::Postponed { skipped: false },
                    };
                }
                BreakUiAction::SkipBreak => {
                    self.phase = BreakWindowPhase::Closing {
                        started_at: now,
                        outcome: BreakUiOutcome::Postponed { skipped: true },
                    };
                }
                BreakUiAction::EndBreak => {
                    if let BreakWindowPhase::Progress { started_at, .. } = &self.phase {
                        let duration_ms = (now - *started_at).num_milliseconds().max(0);
                        events.push(BreakUiEvent::PlayEndSound);
                        self.phase = BreakWindowPhase::Closing {
                            started_at: now,
                            outcome: BreakUiOutcome::Ended { duration_ms },
                        };
                    }
                }
            }
        }

        enum Transition {
            None,
            ToProgress { settings: Settings },
            ToClosing { outcome: BreakUiOutcome, play_end: bool },
            FinishClose(BreakUiOutcome),
        }

        let mut transition = Transition::None;

        match &self.phase {
            BreakWindowPhase::Closed => return events,
            BreakWindowPhase::Notification {
                started_at,
                settings,
                ..
            } => {
                let elapsed_ms = (now - *started_at).num_milliseconds().max(0);
                let fade = ((elapsed_ms as f64) / FADE_IN_MS).clamp(0.0, 1.0);
                for entry in &self.entries {
                    entry.panel.setAlphaValue(fade);
                }

                if elapsed_ms < GRACE_PERIOD_MS {
                    for entry in &self.entries {
                        if let Some(title) = &entry.notif_title {
                            title.setStringValue(&NSString::from_str(
                                "Start your break when ready...",
                            ));
                        }
                        if let Some(fill) = &entry.notif_fill {
                            fill.setFrame(NSRect::new(
                                NSPoint::new(0.0, 0.0),
                                NSSize::new(0.0, entry.notif_card_height),
                            ));
                        }
                    }
                } else if elapsed_ms < TOTAL_COUNTDOWN_MS {
                    let ms_remaining = TOTAL_COUNTDOWN_MS - elapsed_ms;
                    let secs_remaining = (ms_remaining + 999) / 1000;
                    let countdown_ms = (TOTAL_COUNTDOWN_MS - GRACE_PERIOD_MS) as f64;
                    let pct = ((countdown_ms - ms_remaining as f64) / countdown_ms).clamp(0.0, 1.0);
                    let title_text = format!("Break starting in {}s...", secs_remaining);
                    for entry in &self.entries {
                        if let Some(title) = &entry.notif_title {
                            title.setStringValue(&NSString::from_str(&title_text));
                        }
                        if let Some(fill) = &entry.notif_fill {
                            fill.setFrame(NSRect::new(
                                NSPoint::new(0.0, 0.0),
                                NSSize::new(entry.notif_card_width * pct, entry.notif_card_height),
                            ));
                        }
                    }
                } else {
                    transition = Transition::ToProgress {
                        settings: settings.clone(),
                    };
                }
            }
            BreakWindowPhase::Progress {
                started_at,
                settings,
            } => {
                let elapsed_ms = (now - *started_at).num_milliseconds().max(0);
                let fade = ((elapsed_ms as f64) / FADE_IN_MS).clamp(0.0, 1.0);
                for entry in &self.entries {
                    entry.panel.setAlphaValue(fade);
                }

                let total_ms = (settings.break_length_seconds.max(1) as i64) * 1000;
                if elapsed_ms >= total_ms {
                    transition = Transition::ToClosing {
                        outcome: BreakUiOutcome::Ended {
                            duration_ms: elapsed_ms,
                        },
                        play_end: true,
                    };
                } else {
                    let ms_remaining = (total_ms - elapsed_ms).max(0);
                    let total_secs_rem = ms_remaining / 1000;
                    let mins = total_secs_rem / 60;
                    let secs = total_secs_rem % 60;
                    let timer_str = format!("{:02} : {:02}", mins, secs);
                    let progress = (elapsed_ms as f64 / total_ms as f64).clamp(0.0, 1.0);
                    let is_cancel = progress < 0.5;

                    for entry in &mut self.entries {
                        if let Some(lbl) = &entry.progress_timer_label {
                            lbl.setStringValue(&NSString::from_str(&timer_str));
                        }
                        if let Some(fill) = &entry.progress_bar_fill {
                            fill.setFrame(NSRect::new(
                                NSPoint::new(0.0, 0.0),
                                NSSize::new(entry.progress_bar_width * progress, 8.0),
                            ));
                        }
                        if entry.last_end_label_is_cancel != Some(is_cancel) {
                            entry.last_end_label_is_cancel = Some(is_cancel);
                            if let Some(btn) = &entry.progress_end_button {
                                let label = if is_cancel {
                                    "Cancel Break"
                                } else {
                                    "End Break"
                                };
                                set_styled_button_title(
                                    btn,
                                    label,
                                    &entry.progress_text_hex,
                                    13.0,
                                );
                            }
                        }
                    }
                }
            }
            BreakWindowPhase::Closing {
                started_at,
                outcome,
            } => {
                let elapsed_ms = (now - *started_at).num_milliseconds().max(0) as f64;
                if elapsed_ms >= FADE_OUT_MS {
                    transition = Transition::FinishClose(*outcome);
                } else {
                    let alpha = (1.0 - elapsed_ms / FADE_OUT_MS).clamp(0.0, 1.0);
                    for entry in &self.entries {
                        entry.panel.setAlphaValue(alpha);
                    }
                }
            }
        }

        match transition {
            Transition::None => {}
            Transition::ToProgress { settings } => {
                self.phase = BreakWindowPhase::Progress {
                    started_at: now,
                    settings,
                };
                self.setup_progress_views();
                self.show_all_panels();
                events.push(BreakUiEvent::BreakStarted);
            }
            Transition::ToClosing { outcome, play_end } => {
                if play_end {
                    events.push(BreakUiEvent::PlayEndSound);
                }
                self.phase = BreakWindowPhase::Closing {
                    started_at: now,
                    outcome,
                };
            }
            Transition::FinishClose(outcome) => {
                self.close_immediately();
                events.push(BreakUiEvent::Finished(outcome));
            }
        }

        events
    }

    fn create_panel_for_screen(&self, screen: &NSScreen) -> PanelEntry {
        let screen_frame = screen.frame();
        let visible_frame = screen.visibleFrame();
        let initial_rect = NSRect::new(
            NSPoint::new(visible_frame.origin.x, visible_frame.origin.y),
            NSSize::new(450.0, 84.0),
        );

        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(self.mtm),
            initial_rect,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );

        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setLevel(NSScreenSaverWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setHasShadow(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        unsafe {
            panel.setReleasedWhenClosed(false);
        }
        panel.setAlphaValue(0.0);

        PanelEntry {
            panel,
            screen_frame,
            visible_frame,
            notif_title: None,
            notif_fill: None,
            notif_card_width: 450.0,
            notif_card_height: 84.0,
            progress_timer_label: None,
            progress_bar_fill: None,
            progress_bar_width: 460.0,
            progress_end_button: None,
            progress_text_hex: "#ffffff".to_string(),
            last_end_label_is_cancel: None,
        }
    }

    fn show_all_panels(&self) {
        for entry in &self.entries {
            entry.panel.orderFrontRegardless();
        }
    }

    fn setup_notification_views(&mut self) {
        let BreakWindowPhase::Notification {
            settings,
            allow_postpone,
            time_since_last_break_secs,
            ..
        } = &self.phase
        else {
            return;
        };

        let settings = settings.clone();
        let allow_postpone = *allow_postpone;
        let time_since = *time_since_last_break_secs;

        self.handlers.clear();

        let show_snooze =
            settings.postpone_break_enabled && allow_postpone && !settings.immediately_start_breaks;
        let show_skip = settings.skip_break_enabled && !settings.immediately_start_breaks;

        let mut btn_count = 1;
        if show_snooze {
            btn_count += 1;
        }
        if show_skip {
            btn_count += 1;
        }

        let card_width = 450.0 + (btn_count as f64 - 1.0) * 65.0;
        let card_height = 84.0;
        let bg_color = ns_color_from_hex(&settings.background_color, 1.0);
        let text_color = ns_color_from_hex(&settings.text_color, 1.0);
        let sub_text_color = ns_color_from_hex(&settings.text_color, 0.8);
        let fill_color = ns_color_from_hex(&settings.text_color, 0.16);
        let subtitle_str = format_time_since_last_break(time_since);

        for entry in &mut self.entries {
            let x = entry.visible_frame.origin.x
                + (entry.visible_frame.size.width - card_width) / 2.0;
            let y = entry.visible_frame.origin.y + entry.visible_frame.size.height
                - card_height
                - 24.0;
            let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(card_width, card_height));
            entry.panel.setFrame_display(frame, true);
            entry.panel.setHasShadow(true);

            let card = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_width, card_height)),
            );
            card.setWantsLayer(true);
            if let Some(layer) = card.layer() {
                layer.setCornerRadius(14.0);
                layer.setMasksToBounds(true);
                layer.setBackgroundColor(Some(&bg_color.CGColor()));
            }

            let fill_view = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, card_height)),
            );
            fill_view.setWantsLayer(true);
            if let Some(layer) = fill_view.layer() {
                layer.setBackgroundColor(Some(&fill_color.CGColor()));
            }
            card.addSubview(&fill_view);

            let title_label = NSTextField::labelWithString(
                &NSString::from_str("Start your break when ready..."),
                self.mtm,
            );
            title_label.setFrame(NSRect::new(
                NSPoint::new(20.0, 40.0),
                NSSize::new(270.0, 26.0),
            ));
            let title_font =
                unsafe { NSFont::systemFontOfSize_weight(16.0, NSFontWeightSemibold) };
            title_label.setFont(Some(&title_font));
            title_label.setTextColor(Some(&text_color));
            card.addSubview(&title_label);

            let sub_label =
                NSTextField::labelWithString(&NSString::from_str(&subtitle_str), self.mtm);
            sub_label.setFrame(NSRect::new(
                NSPoint::new(20.0, 18.0),
                NSSize::new(270.0, 20.0),
            ));
            let sub_font = unsafe { NSFont::systemFontOfSize_weight(12.5, NSFontWeightMedium) };
            sub_label.setFont(Some(&sub_font));
            sub_label.setTextColor(Some(&sub_text_color));
            card.addSubview(&sub_label);

            let mut right_x = card_width - 18.0;
            if show_skip {
                right_x -= 64.0;
                let btn = make_card_button(
                    self.mtm,
                    NSRect::new(NSPoint::new(right_x, 26.0), NSSize::new(64.0, 32.0)),
                    "Skip",
                    &settings.text_color,
                    &mut self.handlers,
                    {
                        let pending = Rc::clone(&self.pending_action);
                        move || *pending.borrow_mut() = Some(BreakUiAction::SkipBreak)
                    },
                );
                card.addSubview(&btn);
                right_x -= 8.0;
            }
            if show_snooze {
                right_x -= 76.0;
                let btn = make_card_button(
                    self.mtm,
                    NSRect::new(NSPoint::new(right_x, 26.0), NSSize::new(76.0, 32.0)),
                    "Snooze",
                    &settings.text_color,
                    &mut self.handlers,
                    {
                        let pending = Rc::clone(&self.pending_action);
                        move || *pending.borrow_mut() = Some(BreakUiAction::PostponeBreak)
                    },
                );
                card.addSubview(&btn);
                right_x -= 8.0;
            }

            right_x -= 68.0;
            let start_btn = make_card_button(
                self.mtm,
                NSRect::new(NSPoint::new(right_x, 26.0), NSSize::new(68.0, 32.0)),
                "Start",
                &settings.text_color,
                &mut self.handlers,
                {
                    let pending = Rc::clone(&self.pending_action);
                    move || *pending.borrow_mut() = Some(BreakUiAction::StartBreakNow)
                },
            );
            card.addSubview(&start_btn);

            entry.panel.setContentView(Some(&card));
            entry.notif_title = Some(title_label);
            entry.notif_fill = Some(fill_view);
            entry.notif_card_width = card_width;
            entry.notif_card_height = card_height;
            entry.progress_timer_label = None;
            entry.progress_bar_fill = None;
            entry.progress_end_button = None;
            entry.last_end_label_is_cancel = None;
        }
    }

    fn setup_progress_views(&mut self) {
        let BreakWindowPhase::Progress { settings, .. } = &self.phase else {
            return;
        };
        let settings = settings.clone();
        self.handlers.clear();

        let card_width = 520.0;
        let card_height = 290.0;
        let inner_pad = 28.0;
        let bar_width = card_width - inner_pad * 2.0;

        let bg_color = ns_color_from_hex(&settings.background_color, 1.0);
        let text_color = ns_color_from_hex(&settings.text_color, 1.0);
        let msg_color = ns_color_from_hex(&settings.text_color, 0.85);
        let timer_color = ns_color_from_hex(&settings.text_color, 0.7);
        let bar_track_color = ns_color_from_hex(&settings.text_color, 0.22);
        let backdrop_color =
            darker_ns_color_from_hex(&settings.background_color, settings.backdrop_opacity);

        let total_secs = settings.break_length_seconds.max(1);
        let initial_timer = format!("{:02} : {:02}", total_secs / 60, total_secs % 60);

        for entry in &mut self.entries {
            let panel_frame = if settings.show_backdrop {
                entry.screen_frame
            } else {
                let x = entry.visible_frame.origin.x
                    + (entry.visible_frame.size.width - card_width) / 2.0;
                let y = entry.visible_frame.origin.y
                    + (entry.visible_frame.size.height - card_height) / 2.0;
                NSRect::new(NSPoint::new(x, y), NSSize::new(card_width, card_height))
            };
            entry.panel.setFrame_display(panel_frame, true);
            entry.panel.setHasShadow(!settings.show_backdrop);

            let root = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(panel_frame.size.width, panel_frame.size.height),
                ),
            );
            if settings.show_backdrop {
                root.setWantsLayer(true);
                if let Some(layer) = root.layer() {
                    layer.setBackgroundColor(Some(&backdrop_color.CGColor()));
                }
            }

            let card_x = (panel_frame.size.width - card_width) / 2.0;
            let card_y = (panel_frame.size.height - card_height) / 2.0;
            let card = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(
                    NSPoint::new(card_x, card_y),
                    NSSize::new(card_width, card_height),
                ),
            );
            card.setWantsLayer(true);
            if let Some(layer) = card.layer() {
                layer.setCornerRadius(14.0);
                layer.setMasksToBounds(true);
                layer.setBackgroundColor(Some(&bg_color.CGColor()));
            }

            // Cocoa y=0 is at bottom of card!
            // Title + End button row near top (y = card_height - 64 = 226)
            let title_width = if settings.end_break_enabled {
                card_width - inner_pad * 2.0 - 125.0
            } else {
                card_width - inner_pad * 2.0
            };
            let title_label =
                NSTextField::labelWithString(&NSString::from_str(&settings.break_title), self.mtm);
            title_label.setFrame(NSRect::new(
                NSPoint::new(inner_pad, card_height - 64.0),
                NSSize::new(title_width, 36.0),
            ));
            let title_font =
                unsafe { NSFont::systemFontOfSize_weight(25.0, NSFontWeightSemibold) };
            title_label.setFont(Some(&title_font));
            title_label.setTextColor(Some(&text_color));
            card.addSubview(&title_label);

            let mut end_btn_opt = None;
            if settings.end_break_enabled {
                let btn = make_card_button(
                    self.mtm,
                    NSRect::new(
                        NSPoint::new(card_width - inner_pad - 116.0, card_height - 62.0),
                        NSSize::new(116.0, 32.0),
                    ),
                    "Cancel Break",
                    &settings.text_color,
                    &mut self.handlers,
                    {
                        let pending = Rc::clone(&self.pending_action);
                        move || *pending.borrow_mut() = Some(BreakUiAction::EndBreak)
                    },
                );
                card.addSubview(&btn);
                end_btn_opt = Some(btn);
            }

            // Multiline break message in the middle
            let msg_label = NSTextField::wrappingLabelWithString(
                &NSString::from_str(&settings.break_message),
                self.mtm,
            );
            msg_label.setFrame(NSRect::new(
                NSPoint::new(inner_pad, 82.0),
                NSSize::new(card_width - inner_pad * 2.0, 122.0),
            ));
            let msg_font = unsafe { NSFont::systemFontOfSize_weight(17.0, NSFontWeightMedium) };
            msg_label.setFont(Some(&msg_font));
            msg_label.setTextColor(Some(&msg_color));
            card.addSubview(&msg_label);

            // Countdown timer label above progress bar
            let timer_label =
                NSTextField::labelWithString(&NSString::from_str(&initial_timer), self.mtm);
            timer_label.setFrame(NSRect::new(
                NSPoint::new(card_width - inner_pad - 100.0, 44.0),
                NSSize::new(100.0, 22.0),
            ));
            timer_label.setAlignment(NSTextAlignment::Right);
            let timer_font = unsafe {
                NSFont::monospacedDigitSystemFontOfSize_weight(14.0, NSFontWeightMedium)
            };
            timer_label.setFont(Some(&timer_font));
            timer_label.setTextColor(Some(&timer_color));
            card.addSubview(&timer_label);

            // Progress bar track
            let bar_track = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(NSPoint::new(inner_pad, 28.0), NSSize::new(bar_width, 8.0)),
            );
            bar_track.setWantsLayer(true);
            if let Some(layer) = bar_track.layer() {
                layer.setCornerRadius(4.0);
                layer.setMasksToBounds(true);
                layer.setBackgroundColor(Some(&bar_track_color.CGColor()));
            }

            let bar_fill = NSView::initWithFrame(
                NSView::alloc(self.mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 8.0)),
            );
            bar_fill.setWantsLayer(true);
            if let Some(layer) = bar_fill.layer() {
                layer.setCornerRadius(4.0);
                layer.setBackgroundColor(Some(&text_color.CGColor()));
            }
            bar_track.addSubview(&bar_fill);
            card.addSubview(&bar_track);

            root.addSubview(&card);
            entry.panel.setContentView(Some(&root));

            entry.notif_title = None;
            entry.notif_fill = None;
            entry.progress_timer_label = Some(timer_label);
            entry.progress_bar_fill = Some(bar_fill);
            entry.progress_bar_width = bar_width;
            entry.progress_end_button = end_btn_opt;
            entry.progress_text_hex = settings.text_color.clone();
            entry.last_end_label_is_cancel = Some(true);
        }
    }
}

fn make_card_button<F: Fn() + 'static>(
    mtm: MainThreadMarker,
    frame: NSRect,
    title: &str,
    text_hex: &str,
    handlers: &mut Vec<Retained<ActionHandler>>,
    callback: F,
) -> Retained<NSButton> {
    let btn = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    btn.setBordered(false);
    btn.setWantsLayer(true);
    if let Some(layer) = btn.layer() {
        layer.setCornerRadius(6.0);
        layer.setBorderWidth(1.0);
        let (r, g, b) = parse_hex_color(text_hex).unwrap_or((1.0, 1.0, 1.0));
        let border_color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 0.28);
        let bg_color = NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.14);
        layer.setBorderColor(Some(&border_color.CGColor()));
        layer.setBackgroundColor(Some(&bg_color.CGColor()));
    }
    set_styled_button_title(&btn, title, text_hex, 13.0);
    attach_control_action(mtm, &btn, handlers, callback);
    btn
}

fn set_styled_button_title(btn: &NSButton, title: &str, text_hex: &str, font_size: f64) {
    let color = ns_color_from_hex(text_hex, 1.0);
    let font = unsafe { NSFont::systemFontOfSize_weight(font_size, NSFontWeightMedium) };
    let ns_title = NSString::from_str(title);
    unsafe {
        let keys = [NSForegroundColorAttributeName, NSFontAttributeName];
        let attrs = NSDictionary::from_slices(
            &keys,
            &[
                (&*color as &objc2::runtime::AnyObject),
                (&*font as &objc2::runtime::AnyObject),
            ],
        );
        let attr_str = NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &ns_title,
            Some(&attrs),
        );
        btn.setAttributedTitle(&attr_str);
    }
}
