use std::fs;
use std::path::PathBuf;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

pub struct SlotGuard {
    pub index: usize,
    path: Option<PathBuf>,
}

impl SlotGuard {
    pub fn acquire() -> Self {
        let dir = std::env::temp_dir().join("agy-toast-slots");
        let _ = fs::create_dir_all(&dir);
        let my_pid = std::process::id();

        for i in 0..5 {
            let path = dir.join(format!("slot-{i}.pid"));
            let occupied = fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .map(is_pid_alive)
                .unwrap_or(false);

            if !occupied {
                let _ = fs::write(&path, my_pid.to_string());
                return Self {
                    index: i,
                    path: Some(path),
                };
            }
        }

        Self {
            index: 0,
            path: None,
        }
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}
