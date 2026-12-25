//! Startup timing. With `SNAPVIEW_TRACE=<file>` set, the phases of a launch are written there
//! as milliseconds since the process was created.

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

static MARKS: Mutex<Vec<(&str, f64)>> = Mutex::new(Vec::new());

fn output() -> Option<&'static PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("SNAPVIEW_TRACE").map(PathBuf::from))
        .as_ref()
}

pub fn mark(phase: &'static str) {
    if output().is_some() {
        MARKS.lock().unwrap().push((phase, since_process_start()));
    }
}

pub fn write() {
    let Some(path) = output() else { return };
    let mut text = String::new();
    for (phase, ms) in MARKS.lock().unwrap().iter() {
        let _ = writeln!(text, "{ms:8.1}  {phase}");
    }
    let _ = std::fs::write(path, text);
}

fn since_process_start() -> f64 {
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user);
        (ticks(GetSystemTimePreciseAsFileTime()).saturating_sub(ticks(*created))) as f64 / 10_000.0
    }
}
