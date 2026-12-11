use crate::scheduler::{BreakEngine, SchedulerEvent};
use crate::settings::{AppStore, SoundType};
use crate::sound::SoundPlayer;
use crate::system::{
    dispatch_to_main, ipc_socket_path, set_auto_launch, show_macos_notification, IpcRequest,
    MacSystemMonitor,
};
use crate::ui::break_window::{BreakUiEvent, BreakUiOutcome, BreakWindowManager};
use crate::ui::settings_window::{SettingsUiEvent, SettingsWindowController};
use crate::ui::tray::{TrayAction, TrayController};
use chrono::{Local, Timelike};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use std::cell::RefCell;
use std::ffi::c_void;
use std::fs;
use std::rc::Rc;
use std::sync::mpsc;

pub struct AppController {
    mtm: MainThreadMarker,
    wake_fn: extern "C" fn(*mut c_void),
    store: AppStore,
    engine: BreakEngine,
    monitor: MacSystemMonitor,
    sound: SoundPlayer,
    tray: TrayController,
    break_windows: BreakWindowManager,
    settings_window: Option<SettingsWindowController>,
    ipc_rx: Option<mpsc::Receiver<IpcRequest>>,
    pending_tray_actions: Rc<RefCell<Vec<TrayAction>>>,
    last_tick_secs: i64,
    last_tray_refresh_secs: i64,
    pending_first_launch: bool,
}

impl AppController {
    pub fn new(
        mtm: MainThreadMarker,
        store: AppStore,
        ipc_rx: Option<mpsc::Receiver<IpcRequest>>,
        wake_fn: extern "C" fn(*mut c_void),
    ) -> Self {
        let now = Local::now();
        let initial_settings = store.data.settings.clone();
        let disable_end_time = store.data.disable_end_time;
        let pending_first_launch = !store.data.app_initialized;

        if pending_first_launch && initial_settings.auto_launch {
            set_auto_launch(true);
        }

        let engine = BreakEngine::new(initial_settings, disable_end_time, now);
        let tray = TrayController::new(mtm);
        let break_windows = BreakWindowManager::new(mtm);

        let mut controller = Self {
            mtm,
            wake_fn,
            store,
            engine,
            monitor: MacSystemMonitor,
            sound: SoundPlayer::new(),
            tray,
            break_windows,
            settings_window: None,
            ipc_rx,
            pending_tray_actions: Rc::new(RefCell::new(Vec::new())),
            last_tick_secs: now.timestamp(),
            last_tray_refresh_secs: now.timestamp(),
            pending_first_launch,
        };
        controller.refresh_tray();
        controller
    }

    pub fn desired_timer_interval(&self) -> (f64, f64) {
        if self.break_windows.is_open() {
            (0.05, 0.0)
        } else {
            (1.0, 0.25)
        }
    }

    fn ensure_settings_window(&mut self) -> &SettingsWindowController {
        let mtm = self.mtm;
        let wake_fn = self.wake_fn;
        let settings = &self.engine.settings;
        self.settings_window
            .get_or_insert_with(|| SettingsWindowController::new(mtm, settings.clone(), wake_fn))
    }

    fn open_settings(&mut self) {
        let current = self.engine.settings.clone();
        self.ensure_settings_window().show(&current);
    }

    fn sync_settings_window_if_open(&self) {
        if let Some(sw) = &self.settings_window {
            sw.sync_saved_settings(&self.engine.settings);
        }
    }

    pub fn run_startup_command(&mut self, cmd: &str) {
        let now = Local::now();
        match cmd {
            "settings" | "open_settings" => {
                self.pending_first_launch = false;
                self.open_settings();
            }
            "enable" => {
                let ev = self.engine.set_breaks_enabled(now, true);
                self.persist_store();
                self.sync_settings_window_if_open();
                self.handle_scheduler_events(ev);
                self.refresh_tray();
            }
            "disable" => {
                let ev = self.engine.set_breaks_enabled(now, false);
                self.persist_store();
                self.sync_settings_window_if_open();
                self.handle_scheduler_events(ev);
                self.refresh_tray();
            }
            "start-break" | "start_break" => {
                let ev = self.engine.start_break_now(now);
                self.handle_scheduler_events(ev);
                self.refresh_tray();
            }
            _ => {}
        }
    }

    pub fn on_timer_tick(&mut self) {
        let now = Local::now();

        if self.pending_first_launch {
            self.pending_first_launch = false;
            self.open_settings();
            if let Some(sw) = &self.settings_window {
                sw.show_welcome_dialog();
            }
        }

        self.process_tray_actions(now);
        self.process_settings_events(now);
        self.process_ipc_requests(now);

        if self.break_windows.is_open() {
            let ui_events = self.break_windows.tick(now);
            self.handle_break_ui_events(now, ui_events);
        }

        let now_secs = now.timestamp();
        if now_secs != self.last_tick_secs {
            self.last_tick_secs = now_secs;
            let sched_events = self.engine.tick(now, &self.monitor);
            let needs_tray = self.handle_scheduler_events(sched_events);
            if needs_tray || (now_secs - self.last_tray_refresh_secs >= 5) {
                self.last_tray_refresh_secs = now_secs;
                self.refresh_tray();
            }
        }
    }

    fn persist_store(&mut self) {
        self.store.data.settings = self.engine.settings.clone();
        self.store.data.disable_end_time = self.engine.disable_end_time;
        let _ = self.store.save();
    }

    fn refresh_tray(&mut self) {
        let queue = Rc::clone(&self.pending_tray_actions);
        let wake_fn = self.wake_fn;
        self.tray.update(&self.engine, move |action| {
            queue.borrow_mut().push(action);
            dispatch_to_main(wake_fn);
        });
    }

    fn process_tray_actions(&mut self, now: chrono::DateTime<Local>) {
        let actions: Vec<TrayAction> = self.pending_tray_actions.borrow_mut().drain(..).collect();
        for action in actions {
            match action {
                TrayAction::EnableBreaks => {
                    let ev = self.engine.set_breaks_enabled(now, true);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                }
                TrayAction::DisableIndefinitely => {
                    let ev = self.engine.set_breaks_enabled(now, false);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                }
                TrayAction::DisableForMinutes(mins) => {
                    let ev = self.engine.disable_for(now, mins * 60);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                }
                TrayAction::DisableRestOfDay => {
                    let secs_into_day =
                        (now.hour() * 3600 + now.minute() * 60 + now.second()) as i64;
                    let secs_left = (24 * 3600 - 1 - secs_into_day).max(60);
                    let ev = self.engine.disable_for(now, secs_left);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                }
                TrayAction::StartBreakNow => {
                    let ev = self.engine.start_break_now(now);
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                }
                TrayAction::OpenSettings => {
                    self.open_settings();
                }
                TrayAction::Quit => {
                    self.shutdown();
                }
            }
        }
    }

    fn process_settings_events(&mut self, now: chrono::DateTime<Local>) {
        let events = match &self.settings_window {
            Some(sw) => sw.take_events(),
            None => return,
        };
        for ev in events {
            match ev {
                SettingsUiEvent::SaveSettings(new_settings) => {
                    if self.engine.settings.auto_launch != new_settings.auto_launch {
                        set_auto_launch(new_settings.auto_launch);
                    }
                    let sched_ev = self.engine.apply_settings(now, new_settings);
                    self.persist_store();
                    self.handle_scheduler_events(sched_ev);
                    self.refresh_tray();
                }
                SettingsUiEvent::PreviewSound { sound, volume } => {
                    self.sound.play_start(sound, volume);
                }
                SettingsUiEvent::WelcomeDismissed => {
                    self.store.data.app_initialized = true;
                    let _ = self.store.save();
                }
            }
        }
    }

    fn process_ipc_requests(&mut self, now: chrono::DateTime<Local>) {
        let mut requests = Vec::new();
        if let Some(rx) = &self.ipc_rx {
            while let Ok(req) = rx.try_recv() {
                requests.push(req);
            }
        }

        for req in requests {
            match req.command.as_str() {
                "open_settings" | "settings" => {
                    self.open_settings();
                    let _ = req.reply_tx.send("ok".to_string());
                }
                "enable" => {
                    let ev = self.engine.set_breaks_enabled(now, true);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                    let _ = req.reply_tx.send("enabled".to_string());
                }
                "disable" => {
                    let ev = self.engine.set_breaks_enabled(now, false);
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    self.handle_scheduler_events(ev);
                    self.refresh_tray();
                    let _ = req.reply_tx.send("disabled".to_string());
                }
                "start_break" | "start-break" => {
                    if !self.engine.is_having_break() {
                        let ev = self.engine.start_break_now(now);
                        self.handle_scheduler_events(ev);
                        self.refresh_tray();
                    }
                    let _ = req.reply_tx.send("started".to_string());
                }
                "status" => {
                    let summary = self.engine.status_summary(now, &self.monitor);
                    let _ = req.reply_tx.send(summary);
                }
                "quit" => {
                    let _ = req.reply_tx.send("quitting".to_string());
                    self.shutdown();
                }
                other => {
                    let _ = req.reply_tx.send(format!("unknown command: {}", other));
                }
            }
        }
    }

    fn handle_scheduler_events(&mut self, events: Vec<SchedulerEvent>) -> bool {
        let mut tray_dirty = false;
        let now = Local::now();

        for event in events {
            match event {
                SchedulerEvent::OpenBreakWindows {
                    immediately_start,
                    allow_postpone,
                    time_since_last_break_secs,
                } => {
                    let ui_events = self.break_windows.open(
                        now,
                        self.engine.settings.clone(),
                        immediately_start,
                        allow_postpone,
                        time_since_last_break_secs,
                    );
                    self.handle_break_ui_events(now, ui_events);
                }
                SchedulerEvent::CloseBreakWindows => {
                    self.break_windows.close_immediately();
                }
                SchedulerEvent::ShowNotification { title, body } => {
                    show_macos_notification(&title, &body);
                }
                SchedulerEvent::PlayStartSound { sound, volume } => {
                    self.sound.play_start(sound, volume);
                }
                SchedulerEvent::TrayNeedsUpdate => {
                    tray_dirty = true;
                }
                SchedulerEvent::SettingsAutoReenabled => {
                    self.persist_store();
                    self.sync_settings_window_if_open();
                    tray_dirty = true;
                }
            }
        }

        tray_dirty
    }

    fn handle_break_ui_events(&mut self, now: chrono::DateTime<Local>, events: Vec<BreakUiEvent>) {
        for ev in events {
            match ev {
                BreakUiEvent::BreakStarted => {
                    self.engine.start_break_tracking(now);
                    if self.engine.settings.sound_type != SoundType::None {
                        self.sound.play_start(
                            self.engine.settings.sound_type,
                            self.engine.settings.break_sound_volume as f32,
                        );
                    }
                }
                BreakUiEvent::PlayEndSound => {
                    if self.engine.settings.sound_type != SoundType::None {
                        self.sound.play_end(
                            self.engine.settings.sound_type,
                            self.engine.settings.break_sound_volume as f32,
                        );
                    }
                }
                BreakUiEvent::Finished(BreakUiOutcome::Postponed { skipped }) => {
                    let sched_ev = self.engine.postpone_break(now, skipped);
                    self.handle_scheduler_events(sched_ev);
                    self.refresh_tray();
                }
                BreakUiEvent::Finished(BreakUiOutcome::Ended { .. }) => {
                    let sched_ev = self.engine.end_popup_break(now);
                    self.handle_scheduler_events(sched_ev);
                    self.refresh_tray();
                }
            }
        }
    }

    fn shutdown(&mut self) {
        self.break_windows.close_immediately();
        let _ = fs::remove_file(ipc_socket_path());
        let app = NSApplication::sharedApplication(self.mtm);
        app.terminate(None);
    }
}
