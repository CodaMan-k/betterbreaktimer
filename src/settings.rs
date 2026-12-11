use chrono::Weekday;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NotificationType {
    Notification,
    Popup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SoundType {
    None,
    Gong,
    Blip,
    Bloop,
    Ping,
    Scifi,
}

impl SoundType {
    pub fn all() -> &'static [SoundType] {
        &[
            SoundType::None,
            SoundType::Gong,
            SoundType::Blip,
            SoundType::Bloop,
            SoundType::Ping,
            SoundType::Scifi,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            SoundType::None => "None",
            SoundType::Gong => "Gong",
            SoundType::Blip => "Blip",
            SoundType::Bloop => "Bloop",
            SoundType::Ping => "Ping",
            SoundType::Scifi => "Scifi",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrayTextMode {
    TimeToNextBreak,
    TimeSinceLastBreak,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingHoursRange {
    pub from_minutes: u16,
    pub to_minutes: u16,
}

impl Default for WorkingHoursRange {
    fn default() -> Self {
        Self {
            from_minutes: 9 * 60,
            to_minutes: 18 * 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingHours {
    pub enabled: bool,
    pub ranges: Vec<WorkingHoursRange>,
}

impl WorkingHours {
    pub fn default_enabled() -> Self {
        Self {
            enabled: true,
            ranges: vec![WorkingHoursRange::default()],
        }
    }

    pub fn default_disabled() -> Self {
        Self {
            enabled: false,
            ranges: vec![WorkingHoursRange::default()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub auto_launch: bool,
    pub breaks_enabled: bool,
    pub tray_text_enabled: bool,
    pub tray_text_mode: TrayTextMode,
    pub notification_type: NotificationType,
    pub break_frequency_seconds: u32,
    pub break_length_seconds: u32,
    pub postpone_length_seconds: u32,
    pub postpone_limit: u32,
    pub working_hours_enabled: bool,
    pub working_hours_monday: WorkingHours,
    pub working_hours_tuesday: WorkingHours,
    pub working_hours_wednesday: WorkingHours,
    pub working_hours_thursday: WorkingHours,
    pub working_hours_friday: WorkingHours,
    pub working_hours_saturday: WorkingHours,
    pub working_hours_sunday: WorkingHours,
    pub idle_reset_enabled: bool,
    pub idle_reset_length_seconds: u32,
    pub idle_reset_notification: bool,
    pub sound_type: SoundType,
    pub break_sound_volume: f64,
    pub break_title: String,
    pub break_message: String,
    pub background_color: String,
    pub text_color: String,
    pub show_backdrop: bool,
    pub backdrop_opacity: f64,
    pub end_break_enabled: bool,
    pub skip_break_enabled: bool,
    pub postpone_break_enabled: bool,
    pub immediately_start_breaks: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_launch: true,
            breaks_enabled: true,
            tray_text_enabled: true,
            tray_text_mode: TrayTextMode::TimeToNextBreak,
            notification_type: NotificationType::Popup,
            break_frequency_seconds: 28 * 60,
            break_length_seconds: 2 * 60,
            postpone_length_seconds: 3 * 60,
            postpone_limit: 0,
            working_hours_enabled: true,
            working_hours_monday: WorkingHours::default_enabled(),
            working_hours_tuesday: WorkingHours::default_enabled(),
            working_hours_wednesday: WorkingHours::default_enabled(),
            working_hours_thursday: WorkingHours::default_enabled(),
            working_hours_friday: WorkingHours::default_enabled(),
            working_hours_saturday: WorkingHours::default_disabled(),
            working_hours_sunday: WorkingHours::default_disabled(),
            idle_reset_enabled: true,
            idle_reset_length_seconds: 5 * 60,
            idle_reset_notification: false,
            sound_type: SoundType::Gong,
            break_sound_volume: 1.0,
            break_title: "Time for a break.".to_string(),
            break_message: "Rest your eyes.\nStretch your legs.\nBreathe. Relax.".to_string(),
            background_color: "#16a085".to_string(),
            text_color: "#ffffff".to_string(),
            show_backdrop: true,
            backdrop_opacity: 0.7,
            end_break_enabled: true,
            skip_break_enabled: false,
            postpone_break_enabled: true,
            immediately_start_breaks: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayOfWeek {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl DayOfWeek {
    pub fn all() -> &'static [DayOfWeek] {
        &[
            DayOfWeek::Monday,
            DayOfWeek::Tuesday,
            DayOfWeek::Wednesday,
            DayOfWeek::Thursday,
            DayOfWeek::Friday,
            DayOfWeek::Saturday,
            DayOfWeek::Sunday,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            DayOfWeek::Monday => "Monday",
            DayOfWeek::Tuesday => "Tuesday",
            DayOfWeek::Wednesday => "Wednesday",
            DayOfWeek::Thursday => "Thursday",
            DayOfWeek::Friday => "Friday",
            DayOfWeek::Saturday => "Saturday",
            DayOfWeek::Sunday => "Sunday",
        }
    }

    pub fn from_chrono(weekday: Weekday) -> Self {
        match weekday {
            Weekday::Mon => DayOfWeek::Monday,
            Weekday::Tue => DayOfWeek::Tuesday,
            Weekday::Wed => DayOfWeek::Wednesday,
            Weekday::Thu => DayOfWeek::Thursday,
            Weekday::Fri => DayOfWeek::Friday,
            Weekday::Sat => DayOfWeek::Saturday,
            Weekday::Sun => DayOfWeek::Sunday,
        }
    }
}

impl Settings {
    pub fn working_hours(&self, day: DayOfWeek) -> &WorkingHours {
        match day {
            DayOfWeek::Monday => &self.working_hours_monday,
            DayOfWeek::Tuesday => &self.working_hours_tuesday,
            DayOfWeek::Wednesday => &self.working_hours_wednesday,
            DayOfWeek::Thursday => &self.working_hours_thursday,
            DayOfWeek::Friday => &self.working_hours_friday,
            DayOfWeek::Saturday => &self.working_hours_saturday,
            DayOfWeek::Sunday => &self.working_hours_sunday,
        }
    }

    pub fn working_hours_mut(&mut self, day: DayOfWeek) -> &mut WorkingHours {
        match day {
            DayOfWeek::Monday => &mut self.working_hours_monday,
            DayOfWeek::Tuesday => &mut self.working_hours_tuesday,
            DayOfWeek::Wednesday => &mut self.working_hours_wednesday,
            DayOfWeek::Thursday => &mut self.working_hours_thursday,
            DayOfWeek::Friday => &mut self.working_hours_friday,
            DayOfWeek::Saturday => &mut self.working_hours_saturday,
            DayOfWeek::Sunday => &mut self.working_hours_sunday,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AppStoreData {
    pub settings: Settings,
    pub app_initialized: bool,
    pub disable_end_time: Option<i64>,
}

pub struct AppStore {
    path: PathBuf,
    pub data: AppStoreData,
}

impl AppStore {
    pub fn app_support_dir() -> PathBuf {
        let base = dirs::data_dir().unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Library")
                .join("Application Support")
        });
        base.join("BreakTimerRust")
    }

    pub fn default_config_path() -> PathBuf {
        Self::app_support_dir().join("config.json")
    }

    pub fn load_default() -> Self {
        Self::load_from(Self::default_config_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let data = match fs::read_to_string(&path) {
            Ok(contents) => serde_json::from_str::<AppStoreData>(&contents).unwrap_or_default(),
            Err(_) => AppStoreData::default(),
        };
        let store = Self { path, data };
        if !store.path.exists() {
            let _ = store.save();
        }
        store
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.data)?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, json)?;
        fs::rename(tmp_path, &self.path)?;
        Ok(())
    }
}

pub fn parse_hex_color(hex: &str) -> Option<(f64, f64, f64)> {
    let trimmed = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if trimmed.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&trimmed[0..2], 16).ok()? as f64 / 255.0;
    let g = u8::from_str_radix(&trimmed[2..4], 16).ok()? as f64 / 255.0;
    let b = u8::from_str_radix(&trimmed[4..6], 16).ok()? as f64 / 255.0;
    Some((r, g, b))
}

pub fn format_hms(total_seconds: u32) -> String {
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    format!("{:02}:{:02}:{:02}", hours, minutes, seconds)
}

pub fn parse_hms(input: &str) -> Option<u32> {
    let parts: Vec<&str> = input.trim().split(':').collect();
    match parts.as_slice() {
        [h, m, s] => {
            let hours: u32 = h.parse().ok()?;
            let minutes: u32 = m.parse().ok()?;
            let seconds: u32 = s.parse().ok()?;
            if minutes >= 60 || seconds >= 60 || hours > 23 {
                return None;
            }
            Some(hours * 3600 + minutes * 60 + seconds)
        }
        [m, s] => {
            let minutes: u32 = m.parse().ok()?;
            let seconds: u32 = s.parse().ok()?;
            if minutes >= 60 || seconds >= 60 {
                return None;
            }
            Some(minutes * 60 + seconds)
        }
        _ => None,
    }
}

pub fn format_hm(minutes_from_midnight: u16) -> String {
    let clamped = minutes_from_midnight.min(23 * 60 + 59);
    format!("{:02}:{:02}", clamped / 60, clamped % 60)
}

pub fn parse_hm(input: &str) -> Option<u16> {
    let parts: Vec<&str> = input.trim().split(':').collect();
    if parts.len() != 2 {
        return None;
    }
    let hours: u16 = parts[0].parse().ok()?;
    let minutes: u16 = parts[1].parse().ok()?;
    if hours > 23 || minutes >= 60 {
        return None;
    }
    Some(hours * 60 + minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_match_upstream() {
        let s = Settings::default();
        assert!(s.auto_launch);
        assert!(s.breaks_enabled);
        assert!(s.tray_text_enabled);
        assert_eq!(s.tray_text_mode, TrayTextMode::TimeToNextBreak);
        assert_eq!(s.notification_type, NotificationType::Popup);
        assert_eq!(s.break_frequency_seconds, 1680);
        assert_eq!(s.break_length_seconds, 120);
        assert_eq!(s.postpone_length_seconds, 180);
        assert_eq!(s.postpone_limit, 0);
        assert!(s.working_hours_enabled);
        assert!(s.working_hours_monday.enabled);
        assert!(!s.working_hours_saturday.enabled);
        assert!(!s.working_hours_sunday.enabled);
        assert_eq!(s.idle_reset_length_seconds, 300);
        assert_eq!(s.sound_type, SoundType::Gong);
        assert_eq!(s.background_color, "#16a085");
        assert_eq!(s.text_color, "#ffffff");
        assert!(s.show_backdrop);
        assert!((s.backdrop_opacity - 0.7).abs() < 1e-6);
    }

    #[test]
    fn hex_and_time_parsers_work() {
        assert_eq!(parse_hex_color("#ffffff"), Some((1.0, 1.0, 1.0)));
        assert_eq!(parse_hex_color("000000"), Some((0.0, 0.0, 0.0)));
        assert_eq!(parse_hex_color("#xyz"), None);

        assert_eq!(format_hms(1680), "00:28:00");
        assert_eq!(parse_hms("00:28:00"), Some(1680));
        assert_eq!(parse_hms("05:00"), Some(300));
        assert_eq!(parse_hms("00:65:00"), None);

        assert_eq!(format_hm(9 * 60), "09:00");
        assert_eq!(parse_hm("18:30"), Some(18 * 60 + 30));
        assert_eq!(parse_hm("9:05"), Some(9 * 60 + 5));
        assert_eq!(parse_hm("25:00"), None);
        assert_eq!(parse_hms("0:05:30"), Some(330));
        assert_eq!(parse_hms("00:00:00"), Some(0));
        assert_eq!(parse_hms("bad"), None);
    }

    #[test]
    fn store_round_trip() {
        let dir = std::env::temp_dir().join(format!("breaktimer_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg = dir.join("config.json");

        let mut store = AppStore::load_from(cfg.clone());
        assert!(!store.data.app_initialized);
        store.data.app_initialized = true;
        store.data.settings.break_title = "Stand up!".to_string();
        store.save().unwrap();

        let reloaded = AppStore::load_from(cfg);
        assert!(reloaded.data.app_initialized);
        assert_eq!(reloaded.data.settings.break_title, "Stand up!");
        let _ = fs::remove_dir_all(&dir);
    }
}
