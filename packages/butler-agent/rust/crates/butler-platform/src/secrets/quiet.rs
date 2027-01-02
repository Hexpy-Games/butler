use std::sync::{Mutex, PoisonError};

/// Runs `f` only when the system store can answer without asking the user; `None` otherwise.
///
/// The callback must not call `quietly` again.
pub fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> {
    static QUIET: Mutex<()> = Mutex::new(());
    let _guard = QUIET.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(all(feature = "test-support", not(target_os = "macos")))]
    if std::env::var_os("BUTLER_TEST_SECRET_STORE").is_some() {
        return Some(f());
    }
    super::sys::quietly(f)
}
