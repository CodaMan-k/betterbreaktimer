use crate::scheduler::SystemMonitor;
use crate::settings::AppStore;
use std::ffi::{c_void, CString};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: u32 = 1;
const K_CG_ANY_INPUT_EVENT_TYPE: u32 = u32::MAX;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state_id: u32, event_type: u32) -> f64;
    fn CGSessionCopyCurrentDictionary() -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const i8,
        encoding: u32,
    ) -> *const c_void;
    fn CFBooleanGetValue(boolean: *const c_void) -> bool;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFRelease(cf: *const c_void);
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

pub fn dispatch_to_main(work: extern "C" fn(*mut c_void)) {
    unsafe {
        dispatch_async_f(&_dispatch_main_q, std::ptr::null_mut(), work);
    }
}

pub struct MacSystemMonitor;

impl SystemMonitor for MacSystemMonitor {
    fn idle_seconds(&self) -> f64 {
        let secs = unsafe {
            CGEventSourceSecondsSinceLastEventType(
                K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE,
                K_CG_ANY_INPUT_EVENT_TYPE,
            )
        };
        if secs.is_finite() && secs >= 0.0 {
            secs
        } else {
            0.0
        }
    }

    fn is_screen_locked(&self) -> bool {
        unsafe {
            let dict = CGSessionCopyCurrentDictionary();
            if dict.is_null() {
                return false;
            }
            let key_cstr = CString::new("CGSSessionScreenIsLocked").unwrap();
            let key = CFStringCreateWithCString(
                std::ptr::null(),
                key_cstr.as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );
            let mut locked = false;
            if !key.is_null() {
                let val = CFDictionaryGetValue(dict, key);
                if !val.is_null() && CFGetTypeID(val) == CFBooleanGetTypeID() {
                    locked = CFBooleanGetValue(val);
                }
                CFRelease(key);
            }
            CFRelease(dict);
            locked
        }
    }
}

fn escape_applescript_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', "")
}

pub fn show_macos_notification(title: &str, body: &str) {
    let escaped_title = escape_applescript_string(title);
    let escaped_body = escape_applescript_string(body);
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        escaped_body, escaped_title
    );
    let _ = Command::new("osascript").arg("-e").arg(script).spawn();
}

pub fn launch_agent_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library")
        .join("LaunchAgents")
        .join("com.breaktimer.rust.plist")
}

pub fn set_auto_launch(enabled: bool) {
    let path = launch_agent_path();
    if !enabled {
        let _ = fs::remove_file(path);
        return;
    }

    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let exe_str = exe_path.to_string_lossy();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.breaktimer.rust</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
        xml_escape(&exe_str)
    );
    let _ = fs::write(path, plist);
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn ipc_socket_path() -> PathBuf {
    let dir_str = AppStore::app_support_dir().to_string_lossy().into_owned();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in dir_str.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    PathBuf::from(format!("/tmp/bt-{:016x}.sock", hash))
}

pub struct IpcRequest {
    pub command: String,
    pub reply_tx: mpsc::Sender<String>,
}

pub fn try_send_command(command: &str) -> Option<String> {
    let sock_path = ipc_socket_path();
    if !sock_path.exists() {
        return None;
    }

    match UnixStream::connect(&sock_path) {
        Ok(mut stream) => {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            if writeln!(stream, "{}", command).is_err() {
                return None;
            }
            let _ = stream.flush();
            let mut reader = BufReader::new(stream);
            let mut response = String::new();
            let mut line = String::new();
            while let Ok(n) = reader.read_line(&mut line) {
                if n == 0 {
                    break;
                }
                response.push_str(&line);
                line.clear();
            }
            Some(response.trim_end().to_string())
        }
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::ConnectionRefused | ErrorKind::NotFound
            ) =>
        {
            let _ = fs::remove_file(&sock_path);
            None
        }
        Err(_) => None,
    }
}

pub fn start_ipc_server(
    wake_fn: extern "C" fn(*mut c_void),
) -> std::io::Result<mpsc::Receiver<IpcRequest>> {
    let sock_path = ipc_socket_path();
    if let Some(parent) = sock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }

    let listener = UnixListener::bind(&sock_path)?;
    let (tx, rx) = mpsc::channel::<IpcRequest>();

    thread::spawn(move || {
        for stream_res in listener.incoming() {
            let Ok(mut stream) = stream_res else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut reader = BufReader::new(stream.try_clone().unwrap_or_else(|_| panic!()));
            let mut cmd = String::new();
            if reader.read_line(&mut cmd).is_err() {
                continue;
            }
            let command = cmd.trim().to_string();
            if command.is_empty() {
                continue;
            }

            let (reply_tx, reply_rx) = mpsc::channel::<String>();
            if tx
                .send(IpcRequest {
                    command: command.clone(),
                    reply_tx,
                })
                .is_err()
            {
                break;
            }
            dispatch_to_main(wake_fn);

            if let Ok(reply) = reply_rx.recv_timeout(Duration::from_secs(2)) {
                let _ = writeln!(stream, "{}", reply);
                let _ = stream.flush();
            }
            if command == "quit" {
                break;
            }
        }
    });

    Ok(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_monitor_reads_valid_values() {
        let monitor = MacSystemMonitor;
        let idle = monitor.idle_seconds();
        assert!(idle.is_finite() && idle >= 0.0);
        let _locked = monitor.is_screen_locked();
    }

    #[test]
    fn applescript_escaping_handles_quotes_and_newlines() {
        assert_eq!(
            escape_applescript_string("Line 1\n\"Quote\" \\ slash"),
            "Line 1 \\\"Quote\\\" \\\\ slash"
        );
    }

    #[test]
    fn ipc_socket_path_fits_within_sun_len() {
        let p = ipc_socket_path();
        assert!(p.to_string_lossy().len() < 100);
    }
}
