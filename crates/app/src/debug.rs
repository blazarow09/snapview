//! Overrides for looking at other themes and scales without changing system settings.
//! They exist in debug builds only.

#[cfg(test)]
thread_local! {
    /// The answer to the next Save dialog that is asked for on this thread.
    pub static SAVE_TO: std::cell::Cell<Option<std::path::PathBuf>> = const { std::cell::Cell::new(None) };
}

#[cfg(debug_assertions)]
fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(not(debug_assertions))]
fn variable(_: &str) -> Option<String> {
    None
}

/// `dark`, `light`, `contrast` or `contrast-light`.
pub fn theme() -> Option<String> {
    variable("SNAPVIEW_THEME")
}

pub fn dpi() -> Option<u32> {
    variable("SNAPVIEW_DPI")?.parse().ok()
}

/// Keeps hover states although the real mouse pointer is elsewhere.
pub fn ignore_mouse_leave() -> bool {
    variable("SNAPVIEW_KEEP_HOVER").is_some()
}

/// A key below HKEY_CURRENT_USER to register in, instead of the real place.
pub fn registry_key() -> Option<String> {
    variable("SNAPVIEW_REGISTRY")
}

/// The answer to every Save dialog, instead of showing it.
pub fn save_target() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Some(target) = SAVE_TO.take() {
        return Some(target);
    }
    variable("SNAPVIEW_SAVE_TO").map(Into::into)
}
