//! A project-write run's hold on its project's generated folders.
use std::path::Path;

#[cfg(target_os = "linux")]
use super::linux;

/// Holds a project-write run's share of its project across the command lifetime.
pub struct ProjectWritePreparation {
    #[cfg(target_os = "linux")]
    pub(super) run: linux::RunShare,
}

impl ProjectWritePreparation {
    /// Consumes the preparation; the last run out removes the generated folders.
    pub fn release(self) {
        #[cfg(target_os = "linux")]
        if let Err(error) = self.run.finish() {
            eprintln!("Project write cleanup failed: {error}");
        }
    }
}

/// Prepares declared generated directories where the project root is withheld.
pub fn prepare_project_write(root: &Path, data: &Path) -> std::io::Result<ProjectWritePreparation> {
    #[cfg(target_os = "linux")]
    return linux::prepare_project_write(root, data);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, data);
        Ok(ProjectWritePreparation {})
    }
}
