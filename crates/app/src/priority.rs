//! Keeps other programs from holding up the launch.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Threading::{
    GetCurrentProcess, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
    SetPriorityClass,
};

static WAITS_FOR_IMAGE: AtomicBool = AtomicBool::new(false);

/// Until `restore`, all threads go before those of ordinary programs. On a fully loaded processor
/// each of them would otherwise wait its turn several times before the image is there.
pub fn raise() {
    set(HIGH_PRIORITY_CLASS);
}

/// Once the window is on screen. If it is still `loading` its image, that has a claim to hurry too.
pub fn restore(loading: bool) {
    if loading {
        WAITS_FOR_IMAGE.store(true, Ordering::Relaxed);
    } else {
        set(NORMAL_PRIORITY_CLASS);
    }
}

pub fn image_is_ready() {
    if WAITS_FOR_IMAGE.swap(false, Ordering::Relaxed) {
        set(NORMAL_PRIORITY_CLASS);
    }
}

fn set(class: PROCESS_CREATION_FLAGS) {
    // Refused only by restrictive job objects; the launch is then as fast as the load allows.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), class) };
}
