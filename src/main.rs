#![windows_subsystem = "windows"]

mod hook;
mod slots;
mod sound;
mod ui;

use hook::{build_toast_from_stdin, ToastPayload, ToastStatus};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    CreateProcessW, CREATE_NO_WINDOW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
};

fn main() {
    let args: Vec<String> = env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("hook");

    match mode {
        "show" => {
            if let Some(path) = args.get(2) {
                if let Ok(raw) = fs::read_to_string(path) {
                    let _ = fs::remove_file(path);
                    if let Ok(payload) = serde_json::from_str::<ToastPayload>(&raw) {
                        ui::show_toast(payload);
                    }
                }
            }
        }
        "test" => {
            let kind = args.get(2).map(String::as_str).unwrap_or("done");
            let payload = match kind.to_lowercase().as_str() {
                "question" => ToastPayload {
                    status: ToastStatus::Question,
                    project: "my-project".to_string(),
                    title: "Needs your input".to_string(),
                    body: "Which approach should I take for the next step?".to_string(),
                    conversation_id: String::new(),
                    search_query: String::new(),
                },
                "paused" => ToastPayload {
                    status: ToastStatus::Paused,
                    project: "my-project".to_string(),
                    title: "Paused (Max steps reached)".to_string(),
                    body: "Hit the invocation limit — ready for you to continue.".to_string(),
                    conversation_id: String::new(),
                    search_query: String::new(),
                },
                "blocked" => ToastPayload {
                    status: ToastStatus::Blocked,
                    project: "my-project".to_string(),
                    title: "Agent is blocked".to_string(),
                    body: "Action required before continuing the workflow.".to_string(),
                    conversation_id: String::new(),
                    search_query: String::new(),
                },
                _ => ToastPayload {
                    status: ToastStatus::Finished,
                    project: "my-project".to_string(),
                    title: "Task finished".to_string(),
                    body: "Native Rust + Direct2D overlay notification is live!".to_string(),
                    conversation_id: String::new(),
                    search_query: String::new(),
                },
            };
            ui::show_toast(payload);
        }
        _ => {
            // Default: hook mode (`hook --event Stop|PreToolUse`)
            let mut event = String::new();
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--event" || args[i] == "-e" {
                    if let Some(val) = args.get(i + 1) {
                        event = val.clone();
                        i += 2;
                        continue;
                    }
                }
                i += 1;
            }

            let mut raw_stdin = String::new();
            let _ = io::stdin().read_to_string(&mut raw_stdin);

            let (decision_json, maybe_toast) = build_toast_from_stdin(&event, &raw_stdin);

            if let Some(toast) = maybe_toast {
                spawn_detached_toast(&toast);
            }

            let mut stdout = io::stdout();
            let _ = writeln!(stdout, "{decision_json}");
            let _ = stdout.flush();
        }
    }
}

fn spawn_detached_toast(toast: &ToastPayload) {
    let Ok(exe) = env::current_exe() else {
        return;
    };
    let Ok(serialized) = serde_json::to_string(toast) else {
        return;
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = env::temp_dir().join(format!(
        "agy-toast-{}-{}.json",
        std::process::id(),
        nanos
    ));

    if fs::write(&tmp_path, serialized).is_ok() {
        let exe_wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        let cmdline = format!("\"{}\" show \"{}\"", exe.display(), tmp_path.display());
        let mut wide: Vec<u16> = OsStr::new(&cmdline).encode_wide().chain(Some(0)).collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            if CreateProcessW(
                PCWSTR(exe_wide.as_ptr()),
                PWSTR(wide.as_mut_ptr()),
                None,
                None,
                false, // bInheritHandles = FALSE so hook stdout pipe closes immediately
                CREATE_NO_WINDOW | DETACHED_PROCESS,
                None,
                None,
                &si,
                &mut pi,
            )
            .is_ok()
            {
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
        }
    }
}
