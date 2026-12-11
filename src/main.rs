mod app_state;
mod scheduler;
mod settings;
mod sound;
mod system;
mod ui;

use crate::app_state::AppController;
use crate::settings::AppStore;
use crate::system::{start_ipc_server, try_send_command};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEventModifierFlags, NSMenu, NSMenuItem,
};
use objc2_foundation::{NSString, NSTimer};
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

struct MainLoopState {
    controller: Rc<RefCell<AppController>>,
    timer: Option<Retained<NSTimer>>,
    current_interval: f64,
}

thread_local! {
    static MAIN_STATE: RefCell<Option<MainLoopState>> = const { RefCell::new(None) };
}

extern "C" fn wake_main_trampoline(_ctx: *mut c_void) {
    let controller = MAIN_STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|st| Rc::clone(&st.controller))
    });
    if let Some(ctrl) = controller {
        if let Ok(mut guard) = ctrl.try_borrow_mut() {
            guard.on_timer_tick();
        }
    }
    sync_timer_interval();
}

fn sync_timer_interval() {
    let desired = MAIN_STATE.with(|cell| {
        let borrow = cell.borrow();
        let st = borrow.as_ref()?;
        let ctrl = st.controller.try_borrow().ok()?;
        let (interval, tolerance) = ctrl.desired_timer_interval();
        if (st.current_interval - interval).abs() > f64::EPSILON {
            Some((Rc::clone(&st.controller), interval, tolerance))
        } else {
            None
        }
    });

    if let Some((controller, interval, tolerance)) = desired {
        let timer_block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Ok(mut guard) = controller.try_borrow_mut() {
                guard.on_timer_tick();
            }
            sync_timer_interval();
        });

        let new_timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(interval, true, &timer_block)
        };
        if tolerance > 0.0 {
            new_timer.setTolerance(tolerance);
        }

        MAIN_STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                if let Some(old) = st.timer.take() {
                    old.invalidate();
                }
                st.timer = Some(new_timer);
                st.current_interval = interval;
            }
        });
    }
}

fn setup_main_menu(mtm: MainThreadMarker, app: &NSApplication) {
    let main_menu = NSMenu::new(mtm);

    let edit_menu_item = NSMenuItem::new(mtm);
    let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Edit"));

    let items = [
        ("Undo", Some(sel!(undo:)), "z", false),
        ("Redo", Some(sel!(redo:)), "z", true),
        ("Cut", Some(sel!(cut:)), "x", false),
        ("Copy", Some(sel!(copy:)), "c", false),
        ("Paste", Some(sel!(paste:)), "v", false),
        ("Select All", Some(sel!(selectAll:)), "a", false),
        ("Close Window", Some(sel!(performClose:)), "w", false),
    ];

    for (title, action, key, with_shift) in items {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                action,
                &NSString::from_str(key),
            )
        };
        if with_shift {
            item.setKeyEquivalentModifierMask(
                NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            );
        }
        edit_menu.addItem(&item);
    }

    edit_menu_item.setSubmenu(Some(&edit_menu));
    main_menu.addItem(&edit_menu_item);
    app.setMainMenu(Some(&main_menu));
}

fn print_help() {
    println!(
        "BreakTimer (Rust / native macOS)\n\
         Usage:\n\
         \tbreaktimer               Start BreakTimer or open Settings if already running\n\
         \tbreaktimer settings      Open Settings window\n\
         \tbreaktimer enable        Enable breaks\n\
         \tbreaktimer disable       Disable breaks\n\
         \tbreaktimer start-break   Start a break immediately\n\
         \tbreaktimer status        Print current break scheduler status\n\
         \tbreaktimer quit          Quit running BreakTimer instance"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(arg) = args.first() {
        match arg.as_str() {
            "-h" | "--help" | "help" => {
                print_help();
                return;
            }
            "enable" | "disable" | "start-break" | "start_break" | "settings" | "status"
            | "quit" => {
                if let Some(reply) = try_send_command(arg) {
                    if !reply.is_empty() {
                        println!("{}", reply);
                    }
                    return;
                }
                if arg == "status" || arg == "quit" {
                    eprintln!("BreakTimer is not running.");
                    std::process::exit(1);
                }
            }
            other => {
                eprintln!("Unknown command: {}", other);
                print_help();
                std::process::exit(1);
            }
        }
    } else if try_send_command("open_settings").is_some() {
        return;
    }

    let mtm = MainThreadMarker::new().expect("BreakTimer must launch on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    setup_main_menu(mtm, &app);

    let store = AppStore::load_default();
    let ipc_rx = match start_ipc_server(wake_main_trampoline) {
        Ok(rx) => Some(rx),
        Err(err) => {
            eprintln!("Warning: could not bind IPC socket: {}", err);
            None
        }
    };

    let controller = Rc::new(RefCell::new(AppController::new(
        mtm,
        store,
        ipc_rx,
        wake_main_trampoline,
    )));

    if let Some(arg) = args.first() {
        controller.borrow_mut().run_startup_command(arg);
    }

    MAIN_STATE.with(|cell| {
        *cell.borrow_mut() = Some(MainLoopState {
            controller,
            timer: None,
            current_interval: -1.0,
        });
    });
    sync_timer_interval();

    app.run();
}
