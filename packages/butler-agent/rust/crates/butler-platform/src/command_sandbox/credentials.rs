//! Sandbox credential policy is owned by the secure filesystem facade.
#[cfg(target_os = "linux")]
pub(super) use crate::secure_fs::credential_roots as roots;
pub(super) use crate::secure_fs::data_read_policy;
pub use crate::secure_fs::secret_name;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) use crate::secure_fs::secret_roots;
#[cfg(target_os = "macos")]
pub(super) use crate::secure_fs::{secret_pattern, ssh_agent_readable, startup_roots};

/// The App's Electron profile folders, from this process's environment.
/// Like Butler's data folder, they are never a folder grant.
pub fn app_profiles() -> Vec<std::path::PathBuf> {
    let environment: std::collections::HashMap<_, _> = std::env::vars().collect();
    data_read_policy(&environment).app_profiles
}
