use crate::scheduler::BreakEngine;
use crate::system::MacSystemMonitor;
use crate::ui::ActionHandler;
use chrono::Local;
use objc2::rc::Retained;
use objc2::{sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSFont, NSFontWeightRegular, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSSize, NSString};
use std::rc::Rc;

static TRAY_ICON_2X: &[u8] = include_bytes!("../../assets/tray/tray-iconTemplate@2x.png");

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    EnableBreaks,
    DisableIndefinitely,
    DisableForMinutes(i64),
    DisableRestOfDay,
    StartBreakNow,
    OpenSettings,
    Quit,
}

pub struct TrayController {
    mtm: MainThreadMarker,
    status_item: Retained<NSStatusItem>,
    handlers: Vec<Retained<ActionHandler>>,
    last_title: Option<String>,
}

impl TrayController {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);

        if let Some(button) = status_item.button(mtm) {
            let data = NSData::with_bytes(TRAY_ICON_2X);
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
                image.setSize(NSSize::new(16.0, 16.0));
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            let font = unsafe {
                NSFont::monospacedDigitSystemFontOfSize_weight(13.0, NSFontWeightRegular)
            };
            button.setFont(Some(&font));
        }

        Self {
            mtm,
            status_item,
            handlers: Vec::new(),
            last_title: None,
        }
    }

    pub fn update<F>(&mut self, engine: &BreakEngine, on_action: F)
    where
        F: Fn(TrayAction) + 'static,
    {
        let now = Local::now();
        let monitor = MacSystemMonitor;

        let new_title = engine.tray_title(now);
        if new_title != self.last_title {
            if let Some(button) = self.status_item.button(self.mtm) {
                let text = new_title.as_deref().unwrap_or("");
                button.setTitle(&NSString::from_str(text));
            }
            self.last_title = new_title;
        }

        let callback = Rc::new(on_action);
        self.handlers.clear();

        let menu = NSMenu::new(self.mtm);
        menu.setAutoenablesItems(false);

        let breaks_enabled = engine.settings.breaks_enabled;
        let in_working_hours = engine.check_in_working_hours(now);
        let idle = engine.is_idle_now(now, &monitor);
        let having_break = engine.is_having_break();

        let mut has_status_item = false;

        if let Some(next_label) = engine.next_break_menu_label(now) {
            self.add_info_item(&menu, &next_label);
            has_status_item = true;
        }

        if let Some(disabled_label) = engine.disable_remaining_label(now) {
            self.add_info_item(&menu, &disabled_label);
            has_status_item = true;
        }

        if !in_working_hours {
            self.add_info_item(&menu, "Outside of working hours");
            has_status_item = true;
        }

        if idle {
            self.add_info_item(&menu, "Idle");
            has_status_item = true;
        }

        if has_status_item {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        }

        if !breaks_enabled {
            self.add_action_item(&menu, "Enable", {
                let cb = Rc::clone(&callback);
                move || cb(TrayAction::EnableBreaks)
            });
        } else {
            let disable_parent = NSMenuItem::new(self.mtm);
            disable_parent.setTitle(&NSString::from_str("Disable..."));
            let submenu = NSMenu::new(self.mtm);
            submenu.setAutoenablesItems(false);

            self.add_action_item(&submenu, "Indefinitely", {
                let cb = Rc::clone(&callback);
                move || cb(TrayAction::DisableIndefinitely)
            });
            for (label, mins) in [
                ("30 minutes", 30),
                ("1 hour", 60),
                ("2 hours", 120),
                ("4 hours", 240),
            ] {
                self.add_action_item(&submenu, label, {
                    let cb = Rc::clone(&callback);
                    move || cb(TrayAction::DisableForMinutes(mins))
                });
            }
            self.add_action_item(&submenu, "Rest of day", {
                let cb = Rc::clone(&callback);
                move || cb(TrayAction::DisableRestOfDay)
            });

            disable_parent.setSubmenu(Some(&submenu));
            menu.addItem(&disable_parent);
        }

        if !having_break {
            self.add_action_item(&menu, "Start break now", {
                let cb = Rc::clone(&callback);
                move || cb(TrayAction::StartBreakNow)
            });
        }

        menu.addItem(&NSMenuItem::separatorItem(self.mtm));

        self.add_action_item(&menu, "Settings...", {
            let cb = Rc::clone(&callback);
            move || cb(TrayAction::OpenSettings)
        });

        let mtm = self.mtm;
        self.add_action_item(&menu, "About...", move || {
            show_about_dialog(mtm);
        });

        self.add_action_item(&menu, "Quit", {
            let cb = Rc::clone(&callback);
            move || cb(TrayAction::Quit)
        });

        self.status_item.setMenu(Some(&menu));
    }

    fn add_info_item(&self, menu: &NSMenu, title: &str) {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &NSString::from_str(title),
                None,
                &NSString::from_str(""),
            )
        };
        item.setEnabled(false);
        menu.addItem(&item);
    }

    fn add_action_item<F: Fn() + 'static>(&mut self, menu: &NSMenu, title: &str, f: F) {
        let handler = ActionHandler::new(self.mtm, f);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &NSString::from_str(title),
                Some(sel!(invoke:)),
                &NSString::from_str(""),
            )
        };
        unsafe {
            item.setTarget(Some(&handler));
        }
        item.setEnabled(true);
        menu.addItem(&item);
        self.handlers.push(handler);
    }
}

pub fn show_about_dialog(mtm: MainThreadMarker) {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str("BreakTimer"));
    let detail = format!(
        "Version: {} (Rust / native macOS)\n\nBased on BreakTimer:\nhttps://breaktimer.app\nhttps://github.com/tom-james-watson/breaktimer-app\n\nDistributed under GPL-3.0-or-later license.",
        env!("CARGO_PKG_VERSION")
    );
    alert.setInformativeText(&NSString::from_str(&detail));
    alert.runModal();
}
