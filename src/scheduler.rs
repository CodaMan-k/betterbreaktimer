use crate::settings::{DayOfWeek, NotificationType, Settings, SoundType, TrayTextMode};
use chrono::{DateTime, Datelike, Duration, Local, Timelike};

pub trait SystemMonitor {
    fn idle_seconds(&self) -> f64;
    fn is_screen_locked(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchedulerEvent {
    OpenBreakWindows {
        immediately_start: bool,
        allow_postpone: bool,
        time_since_last_break_secs: i64,
    },
    CloseBreakWindows,
    ShowNotification {
        title: String,
        body: String,
    },
    PlayStartSound {
        sound: SoundType,
        volume: f32,
    },
    TrayNeedsUpdate,
    SettingsAutoReenabled,
}

pub struct BreakEngine {
    pub settings: Settings,
    pub disable_end_time: Option<i64>,
    break_time: Option<DateTime<Local>>,
    having_break: bool,
    postponed_count: u32,
    idle_start: Option<DateTime<Local>>,
    lock_start: Option<DateTime<Local>>,
    last_tick: Option<DateTime<Local>>,
    started_from_tray: bool,
    last_completed_break_time: DateTime<Local>,
    current_break_start_time: Option<DateTime<Local>>,
}

impl BreakEngine {
    pub fn new(settings: Settings, disable_end_time: Option<i64>, now: DateTime<Local>) -> Self {
        let mut engine = Self {
            settings,
            disable_end_time,
            break_time: None,
            having_break: false,
            postponed_count: 0,
            idle_start: None,
            lock_start: None,
            last_tick: None,
            started_from_tray: false,
            last_completed_break_time: now,
            current_break_start_time: None,
        };
        if engine.settings.breaks_enabled {
            engine.schedule_next_break(now, false);
        }
        engine
    }

    pub fn is_having_break(&self) -> bool {
        self.having_break
    }

    #[cfg(test)]
    pub fn break_time(&self) -> Option<DateTime<Local>> {
        self.break_time
    }

    pub fn get_allow_postpone(&self) -> bool {
        self.settings.postpone_limit == 0 || self.postponed_count < self.settings.postpone_limit
    }

    pub fn time_since_last_break_secs(&self, now: DateTime<Local>) -> i64 {
        (now - self.last_completed_break_time).num_seconds().max(0)
    }

    pub fn start_break_tracking(&mut self, now: DateTime<Local>) {
        self.current_break_start_time = Some(now);
    }

    fn reset_time_since_last_break(&mut self, now: DateTime<Local>) {
        self.last_completed_break_time = now;
    }

    fn mark_break_completed(&mut self, now: DateTime<Local>) {
        self.reset_time_since_last_break(now);
        self.current_break_start_time = None;
    }

    pub fn complete_break_tracking(&mut self, now: DateTime<Local>, break_duration_ms: i64) -> bool {
        if self.current_break_start_time.is_none() {
            return false;
        }
        let required_ms = self.settings.break_length_seconds as i64 * 1000;
        let half_required = required_ms / 2;
        let completed = break_duration_ms >= half_required;
        if completed {
            self.mark_break_completed(now);
        } else {
            self.current_break_start_time = None;
        }
        completed
    }

    fn get_idle_reset_seconds(&self) -> u32 {
        self.settings.idle_reset_length_seconds.max(1)
    }

    fn get_break_seconds(&self) -> u32 {
        self.settings.break_frequency_seconds.max(1)
    }

    pub fn check_in_working_hours(&self, now: DateTime<Local>) -> bool {
        check_in_working_hours_at(now, &self.settings)
    }

    pub fn check_idle(&mut self, now: DateTime<Local>, monitor: &dyn SystemMonitor) -> bool {
        if monitor.is_screen_locked() {
            match self.lock_start {
                None => {
                    self.lock_start = Some(now);
                    return false;
                }
                Some(start) => {
                    let lock_secs = (now - start).num_seconds();
                    return lock_secs > self.get_idle_reset_seconds() as i64;
                }
            }
        }

        self.lock_start = None;

        if !self.settings.idle_reset_enabled {
            return false;
        }

        monitor.idle_seconds() >= self.get_idle_reset_seconds() as f64
    }

    pub fn is_idle_now(&self, now: DateTime<Local>, monitor: &dyn SystemMonitor) -> bool {
        if monitor.is_screen_locked() {
            if let Some(start) = self.lock_start {
                return (now - start).num_seconds() > self.get_idle_reset_seconds() as i64;
            }
            return false;
        }
        self.settings.idle_reset_enabled
            && monitor.idle_seconds() >= self.get_idle_reset_seconds() as f64
    }

    fn create_idle_notification(&self, now: DateTime<Local>) -> Option<SchedulerEvent> {
        if !self.settings.idle_reset_enabled {
            return None;
        }
        let idle_start = self.idle_start?;
        if !self.settings.idle_reset_notification {
            return None;
        }

        let total_secs = (now - idle_start).num_seconds().max(0);
        let hours = total_secs / 3600;
        let minutes = (total_secs % 3600) / 60;
        let seconds = total_secs % 60;

        Some(SchedulerEvent::ShowNotification {
            title: "Break automatically detected".to_string(),
            body: format!("Away for {:02}:{:02}:{:02}", hours, minutes, seconds),
        })
    }

    pub fn schedule_next_break(
        &mut self,
        now: DateTime<Local>,
        is_postpone: bool,
    ) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();

        if self.idle_start.is_some() {
            if let Some(notif) = self.create_idle_notification(now) {
                events.push(notif);
            }
            self.idle_start = None;
            self.postponed_count = 0;
            self.reset_time_since_last_break(now);
        }

        let seconds = if is_postpone {
            self.settings.postpone_length_seconds.max(1)
        } else {
            self.settings.break_frequency_seconds.max(1)
        };

        self.break_time = Some(now + Duration::seconds(seconds as i64));
        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    fn do_break(&mut self, now: DateTime<Local>) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();
        self.having_break = true;

        if self.settings.notification_type == NotificationType::Notification
            || self.settings.immediately_start_breaks
            || self.started_from_tray
        {
            self.start_break_tracking(now);
        }

        match self.settings.notification_type {
            NotificationType::Notification => {
                events.push(SchedulerEvent::ShowNotification {
                    title: "Time for a break!".to_string(),
                    body: strip_html(&self.settings.break_message),
                });
                if self.settings.sound_type != SoundType::None {
                    events.push(SchedulerEvent::PlayStartSound {
                        sound: self.settings.sound_type,
                        volume: self.settings.break_sound_volume as f32,
                    });
                }
                self.mark_break_completed(now);
                self.having_break = false;
                events.extend(self.schedule_next_break(now, false));
            }
            NotificationType::Popup => {
                events.push(SchedulerEvent::OpenBreakWindows {
                    immediately_start: self.settings.immediately_start_breaks
                        || self.started_from_tray,
                    allow_postpone: self.get_allow_postpone(),
                    time_since_last_break_secs: self.time_since_last_break_secs(now),
                });
            }
        }

        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn start_break_now(&mut self, now: DateTime<Local>) -> Vec<SchedulerEvent> {
        self.started_from_tray = true;
        self.break_time = Some(now);
        self.do_break(now)
    }

    pub fn postpone_break(&mut self, now: DateTime<Local>, skipped: bool) -> Vec<SchedulerEvent> {
        self.postponed_count += 1;
        self.having_break = false;
        self.started_from_tray = false;
        self.current_break_start_time = None;
        let mut events = self.schedule_next_break(now, !skipped);
        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn end_popup_break(&mut self, now: DateTime<Local>) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();
        if let Some(start) = self.current_break_start_time {
            let duration_ms = (now - start).num_milliseconds().max(0);
            self.complete_break_tracking(now, duration_ms);
        }

        let existing_break_time = self.break_time;
        self.having_break = false;
        self.started_from_tray = false;

        if existing_break_time.map(|bt| bt <= now).unwrap_or(true) {
            self.postponed_count = 0;
            self.break_time = None;
            events.extend(self.schedule_next_break(now, false));
        }

        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn set_breaks_enabled(
        &mut self,
        now: DateTime<Local>,
        enabled: bool,
    ) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();
        let was_enabled = self.settings.breaks_enabled;
        self.settings.breaks_enabled = enabled;

        if enabled {
            self.disable_end_time = None;
            if !was_enabled {
                self.reset_time_since_last_break(now);
            }
            events.extend(self.schedule_next_break(now, false));
        } else {
            if self.having_break {
                self.having_break = false;
                self.started_from_tray = false;
                self.current_break_start_time = None;
                events.push(SchedulerEvent::CloseBreakWindows);
            }
            self.break_time = None;
        }
        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn disable_for(&mut self, now: DateTime<Local>, duration_secs: i64) -> Vec<SchedulerEvent> {
        let mut events = self.set_breaks_enabled(now, false);
        self.disable_end_time = Some(now.timestamp_millis() + duration_secs * 1000);
        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn apply_settings(
        &mut self,
        now: DateTime<Local>,
        new_settings: Settings,
    ) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();
        let was_enabled = self.settings.breaks_enabled;
        self.settings = new_settings;

        if !was_enabled && self.settings.breaks_enabled {
            self.disable_end_time = None;
            self.reset_time_since_last_break(now);
        }

        if self.settings.breaks_enabled {
            if !self.having_break {
                events.extend(self.schedule_next_break(now, false));
            }
        } else {
            if self.having_break {
                self.having_break = false;
                self.started_from_tray = false;
                self.current_break_start_time = None;
                events.push(SchedulerEvent::CloseBreakWindows);
            }
            self.break_time = None;
        }
        events.push(SchedulerEvent::TrayNeedsUpdate);
        events
    }

    pub fn tick(&mut self, now: DateTime<Local>, monitor: &dyn SystemMonitor) -> Vec<SchedulerEvent> {
        let mut events = Vec::new();

        if let Some(end_ms) = self.disable_end_time {
            if now.timestamp_millis() >= end_ms {
                self.disable_end_time = None;
                events.extend(self.set_breaks_enabled(now, true));
                events.push(SchedulerEvent::SettingsAutoReenabled);
            }
        }

        let in_working_hours = self.check_in_working_hours(now);
        let was_in_working_hours = self
            .last_tick
            .map(|lt| check_in_working_hours_at(lt, &self.settings))
            .unwrap_or(in_working_hours);

        if !was_in_working_hours && in_working_hours {
            self.reset_time_since_last_break(now);
            events.push(SchedulerEvent::TrayNeedsUpdate);
        }

        let idle = self.check_idle(now, monitor);
        let should_have_break =
            !self.having_break && self.settings.breaks_enabled && in_working_hours && !idle;

        let seconds_since_last_tick = self
            .last_tick
            .map(|lt| (now - lt).num_milliseconds().abs() as f64 / 1000.0)
            .unwrap_or(0.0);
        let break_seconds = self.get_break_seconds() as f64;
        let lock_seconds = self
            .lock_start
            .map(|ls| (now - ls).num_milliseconds().abs() as f64 / 1000.0);

        if seconds_since_last_tick > break_seconds {
            self.lock_start = None;
            self.break_time = None;
            self.reset_time_since_last_break(now);
            events.push(SchedulerEvent::TrayNeedsUpdate);
        } else if lock_seconds.map(|ls| ls > break_seconds).unwrap_or(false) {
            self.idle_start = None;
            self.lock_start = None;
        } else if seconds_since_last_tick > self.get_idle_reset_seconds() as f64 {
            if self.idle_start.is_none() {
                self.lock_start = None;
                self.idle_start = self.last_tick;
            }
            events.extend(self.schedule_next_break(now, false));
        }

        if !should_have_break && !self.having_break && self.break_time.is_some() {
            if idle {
                let idle_secs = self.get_idle_reset_seconds() as i64;
                self.idle_start = Some(now - Duration::seconds(idle_secs));
            }
            self.break_time = None;
            events.push(SchedulerEvent::TrayNeedsUpdate);
            self.last_tick = Some(now);
            return events;
        }

        if should_have_break && self.break_time.is_none() {
            events.extend(self.schedule_next_break(now, false));
            self.last_tick = Some(now);
            return events;
        }

        if should_have_break {
            if let Some(bt) = self.break_time {
                if now > bt {
                    events.extend(self.do_break(now));
                }
            }
        }

        self.last_tick = Some(now);
        events
    }

    pub fn tray_title(&self, now: DateTime<Local>) -> Option<String> {
        if !self.settings.tray_text_enabled
            || !self.settings.breaks_enabled
            || !self.check_in_working_hours(now)
            || self.having_break
        {
            return None;
        }

        match self.settings.tray_text_mode {
            TrayTextMode::TimeToNextBreak => {
                let bt = self.break_time?;
                let secs = (bt - now).num_seconds().max(0);
                Some(format!(" {}", format_compact_duration(secs)))
            }
            TrayTextMode::TimeSinceLastBreak => {
                let secs = self.time_since_last_break_secs(now);
                Some(format!(" {}", format_compact_duration(secs)))
            }
        }
    }

    pub fn next_break_menu_label(&self, now: DateTime<Local>) -> Option<String> {
        if !self.settings.breaks_enabled || !self.check_in_working_hours(now) || self.having_break {
            return None;
        }
        let bt = self.break_time?;
        let mins = (bt - now).num_minutes();
        if mins > 1 {
            Some(format!("Next break in {} minutes", mins))
        } else if mins == 1 {
            Some("Next break in 1 minute".to_string())
        } else {
            Some("Next break in less than a minute".to_string())
        }
    }

    pub fn disable_remaining_label(&self, now: DateTime<Local>) -> Option<String> {
        if self.settings.breaks_enabled {
            return None;
        }
        let end_ms = self.disable_end_time?;
        let remaining_ms = (end_ms - now.timestamp_millis()).max(0);
        let remaining_mins = remaining_ms / 60_000;
        let hours = remaining_mins / 60;
        let mins = remaining_mins % 60;
        let formatted = if remaining_mins < 1 {
            "<1m".to_string()
        } else if hours > 0 {
            format!("{}h {}m", hours, mins)
        } else {
            format!("{}m", remaining_mins)
        };
        Some(format!("Disabled for {}", formatted))
    }

    pub fn status_summary(&self, now: DateTime<Local>, monitor: &dyn SystemMonitor) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "breaks_enabled={}",
            self.settings.breaks_enabled
        ));
        lines.push(format!("having_break={}", self.having_break));
        lines.push(format!(
            "in_working_hours={}",
            self.check_in_working_hours(now)
        ));
        lines.push(format!("idle={}", self.is_idle_now(now, monitor)));
        if let Some(label) = self.next_break_menu_label(now) {
            lines.push(format!("next_break={}", label));
        }
        if let Some(disabled) = self.disable_remaining_label(now) {
            lines.push(format!("disable_remaining={}", disabled));
        }
        lines.join("\n")
    }
}

pub fn check_in_working_hours_at(now: DateTime<Local>, settings: &Settings) -> bool {
    if !settings.working_hours_enabled {
        return true;
    }
    let current_minutes = (now.hour() * 60 + now.minute()) as u16;
    let day = DayOfWeek::from_chrono(now.weekday());
    let today = settings.working_hours(day);
    if !today.enabled {
        return false;
    }
    today
        .ranges
        .iter()
        .any(|r| current_minutes >= r.from_minutes && current_minutes <= r.to_minutes)
}

pub fn format_compact_duration(seconds: i64) -> String {
    if seconds < 60 {
        return "<1m".to_string();
    }
    let total_minutes = seconds / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if hours > 0 {
        if minutes > 0 {
            format!("{}h{}m", hours, minutes)
        } else {
            format!("{}h", hours)
        }
    } else {
        format!("{}m", total_minutes)
    }
}

pub fn format_time_since_last_break(seconds: i64) -> String {
    let secs = seconds.max(0);
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    if hours > 0 {
        if minutes > 0 {
            format!("{}h {}m since last break", hours, minutes)
        } else {
            format!("{}h since last break", hours)
        }
    } else if minutes > 0 {
        format!("{}m since last break", minutes)
    } else {
        "Less than 1m since last break".to_string()
    }
}

pub fn strip_html(input: &str) -> String {
    let with_spaces = input
        .replace("<br>", " ")
        .replace("<br/>", " ")
        .replace("<br />", " ")
        .replace("<BR>", " ");
    let mut out = String::with_capacity(with_spaces.len());
    let mut in_tag = false;
    for ch in with_spaces.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    struct MockMonitor {
        idle: f64,
        locked: bool,
    }

    impl SystemMonitor for MockMonitor {
        fn idle_seconds(&self) -> f64 {
            self.idle
        }
        fn is_screen_locked(&self) -> bool {
            self.locked
        }
    }

    fn monday_morning() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 7, 10, 0, 0).unwrap()
    }

    fn saturday_morning() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap()
    }

    #[test]
    fn working_hours_respects_day_and_range() {
        let mut settings = Settings::default();
        assert!(check_in_working_hours_at(monday_morning(), &settings));
        assert!(!check_in_working_hours_at(saturday_morning(), &settings));
        settings.working_hours_enabled = false;
        assert!(check_in_working_hours_at(saturday_morning(), &settings));
    }

    #[test]
    fn break_fires_after_frequency_elapsed() {
        let mut settings = Settings::default();
        settings.break_frequency_seconds = 60;
        settings.working_hours_enabled = false;

        let t0 = monday_morning();
        let monitor = MockMonitor {
            idle: 0.0,
            locked: false,
        };
        let mut engine = BreakEngine::new(settings, None, t0);
        assert!(engine.break_time().is_some());

        let events_before = engine.tick(t0 + Duration::seconds(30), &monitor);
        assert!(!events_before
            .iter()
            .any(|e| matches!(e, SchedulerEvent::OpenBreakWindows { .. })));

        let events_after = engine.tick(t0 + Duration::seconds(61), &monitor);
        assert!(events_after
            .iter()
            .any(|e| matches!(e, SchedulerEvent::OpenBreakWindows { .. })));
        assert!(engine.is_having_break());
    }

    #[test]
    fn idle_resets_break_and_reschedules_when_active() {
        let mut settings = Settings::default();
        settings.working_hours_enabled = false;
        settings.idle_reset_enabled = true;
        settings.idle_reset_length_seconds = 300;
        settings.idle_reset_notification = true;
        settings.break_frequency_seconds = 1680;

        let t0 = monday_morning();
        let active = MockMonitor {
            idle: 0.0,
            locked: false,
        };
        let idle = MockMonitor {
            idle: 310.0,
            locked: false,
        };

        let mut engine = BreakEngine::new(settings, None, t0);
        assert!(engine.break_time().is_some());

        engine.tick(t0 + Duration::seconds(1), &idle);
        assert!(engine.break_time().is_none());

        let events = engine.tick(t0 + Duration::seconds(20), &active);
        assert!(engine.break_time().is_some());
        assert!(events
            .iter()
            .any(|e| matches!(e, SchedulerEvent::ShowNotification { title, .. } if title == "Break automatically detected")));
    }

    #[test]
    fn postpone_limit_and_completion_threshold() {
        let mut settings = Settings::default();
        settings.working_hours_enabled = false;
        settings.postpone_limit = 2;
        settings.break_length_seconds = 100;

        let t0 = monday_morning();
        let mut engine = BreakEngine::new(settings, None, t0);
        assert!(engine.get_allow_postpone());
        engine.postpone_break(t0, false);
        assert!(engine.get_allow_postpone());
        engine.postpone_break(t0, false);
        assert!(!engine.get_allow_postpone());

        engine.start_break_tracking(t0);
        assert!(!engine.complete_break_tracking(t0 + Duration::seconds(40), 40_000));
        engine.start_break_tracking(t0);
        assert!(engine.complete_break_tracking(t0 + Duration::seconds(60), 60_000));
    }

    #[test]
    fn disable_for_auto_reenables() {
        let mut settings = Settings::default();
        settings.working_hours_enabled = false;
        let t0 = monday_morning();
        let monitor = MockMonitor {
            idle: 0.0,
            locked: false,
        };
        let mut engine = BreakEngine::new(settings, None, t0);
        engine.disable_for(t0, 1800);
        assert!(!engine.settings.breaks_enabled);
        assert_eq!(
            engine.disable_remaining_label(t0 + Duration::seconds(60)),
            Some("Disabled for 29m".to_string())
        );

        let events = engine.tick(t0 + Duration::seconds(1801), &monitor);
        assert!(engine.settings.breaks_enabled);
        assert!(events
            .iter()
            .any(|e| matches!(e, SchedulerEvent::SettingsAutoReenabled)));
    }

    #[test]
    fn tray_formatting_matches_upstream() {
        assert_eq!(format_compact_duration(45), "<1m");
        assert_eq!(format_compact_duration(60), "1m");
        assert_eq!(format_compact_duration(3600), "1h");
        assert_eq!(format_compact_duration(3900), "1h5m");
        assert_eq!(format_time_since_last_break(30), "Less than 1m since last break");
        assert_eq!(format_time_since_last_break(900), "15m since last break");
        assert_eq!(format_time_since_last_break(4500), "1h 15m since last break");
        assert_eq!(strip_html("Hello<br/>World<b>!</b>"), "Hello World!");
    }

    #[test]
    fn apply_settings_updates_frequency_and_tray_label() {
        let t0 = monday_morning();
        let mut settings = Settings::default();
        settings.working_hours_enabled = false;
        let mut engine = BreakEngine::new(settings.clone(), None, t0);

        assert_eq!(
            engine.next_break_menu_label(t0),
            Some("Next break in 28 minutes".to_string())
        );

        let mut updated = settings;
        updated.break_frequency_seconds = 10 * 60;
        updated.break_length_seconds = 45;
        let events = engine.apply_settings(t0, updated);

        assert!(events.contains(&SchedulerEvent::TrayNeedsUpdate));
        assert_eq!(engine.settings.break_frequency_seconds, 600);
        assert_eq!(engine.settings.break_length_seconds, 45);
        assert_eq!(engine.break_time(), Some(t0 + Duration::seconds(600)));
        assert_eq!(
            engine.next_break_menu_label(t0),
            Some("Next break in 10 minutes".to_string())
        );
        assert_eq!(engine.tray_title(t0), Some(" 10m".to_string()));
    }
}
