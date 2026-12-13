//! Sandbox credential policy is owned by the secure filesystem facade.
#[cfg(target_os = "linux")]
pub(super) use crate::secure_fs::credential_roots as roots;
pub(super) use crate::secure_fs::data_read_policy;
pub use crate::secure_fs::secret_name;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) use crate::secure_fs::secret_roots;
#[cfg(target_os = "macos")]
pub(super) use crate::secure_fs::{secret_pattern, ssh_agent_readable, startup_roots};
