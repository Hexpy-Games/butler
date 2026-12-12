//! A directory reached from an admitted root without following any link, held
//! while one file is committed in it. Every step names entries relative to it,
//! so a parent swapped for a link or junction after a check cannot carry the
//! write elsewhere.
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::FileMode;

/// What [`AnchoredDir::open`] does with a missing directory below the root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// Fail if a directory is missing.
    Refuse,
    /// Create missing directories below the root.
    Create,
}

/// The commit directory. Dropping it releases every handle.
pub struct AnchoredDir {
    path: PathBuf,
    #[cfg(unix)]
    fd: std::os::fd::OwnedFd,
    /// The root's ancestors, the root, and each directory below it, held
    /// without delete sharing so none can be renamed, removed or replaced.
    #[cfg(windows)]
    held: Vec<File>,
    /// Index of the root's handle in `held`. It and every later handle must
    /// stay non-redirecting directories.
    #[cfg(windows)]
    root_index: usize,
}

fn unsafe_path() -> io::Error {
    io::Error::other("unsafe_output_path")
}

/// `name` as exactly one normal path component.
fn single(name: &OsStr) -> io::Result<&OsStr> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(part)), None) if part == name => Ok(name),
        _ => Err(unsafe_path()),
    }
}

fn names(relative: &Path) -> io::Result<Vec<&OsStr>> {
    relative
        .components()
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err(unsafe_path()),
        })
        .collect()
}

impl AnchoredDir {
    /// Opens `root` (already admitted), then each directory of `relative`
    /// below it without following a link. [`Missing::Create`] creates missing
    /// directories in place first.
    pub fn open(root: &Path, relative: &Path, missing: Missing) -> io::Result<Self> {
        Self::open_names(root, &names(relative)?, missing)
    }

    /// The directory's path as opened, for messages and diagnostics only.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
impl AnchoredDir {
    fn open_names(root: &Path, names: &[&OsStr], missing: Missing) -> io::Result<Self> {
        use rustix::fs::{Mode, OFlags, mkdirat, openat};
        let mut fd = std::os::fd::OwnedFd::from(super::open_directory_no_follow(root)?);
        let mut path = root.to_path_buf();
        for name in names {
            if missing == Missing::Create {
                match mkdirat(&fd, *name, Mode::from_raw_mode(0o777)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            // Same flags as the existing fd walk: O_PATH on Linux (no read
            // permission needed), O_RDONLY on macOS (contained.rs:18-27).
            let flags = super::contained::directory_flags()
                | OFlags::DIRECTORY
                | OFlags::NOFOLLOW
                | OFlags::CLOEXEC;
            fd = openat(&fd, *name, flags, Mode::empty())?;
            path.push(name);
        }
        Ok(Self { path, fd })
    }

    /// Creates `name` exclusively (never through a link) with `mode`, or 0o666 under the umask.
    pub fn create_new(&self, name: &OsStr, mode: Option<FileMode>) -> io::Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let raw = mode.map_or(0o666, |mode| mode.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::unnecessary_cast,
            reason = "permission bits fit both 16-bit and 32-bit mode_t"
        )]
        let mode = Mode::from_raw_mode(raw as rustix::fs::RawMode);
        Ok(File::from(openat(&self.fd, single(name)?, flags, mode)?))
    }

    /// Atomically replaces `to` with `from`, both in this directory.
    pub fn replace(
        &self,
        from: &OsStr,
        to: &OsStr,
        _before_retry: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        Ok(rustix::fs::renameat(
            &self.fd,
            single(from)?,
            &self.fd,
            single(to)?,
        )?)
    }

    /// Publishes `from` as a new name `to` without replacing a peer.
    pub fn hard_link(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        use rustix::fs::{AtFlags, linkat};
        Ok(linkat(
            &self.fd,
            single(from)?,
            &self.fd,
            single(to)?,
            AtFlags::empty(),
        )?)
    }

    /// Removes a file entry from the commit directory.
    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        use rustix::fs::{AtFlags, unlinkat};
        Ok(unlinkat(&self.fd, single(name)?, AtFlags::empty())?)
    }
}

/// FILE_SHARE_READ | FILE_SHARE_WRITE, never FILE_SHARE_DELETE.
#[cfg(windows)]
const HOLD_SHARE: u32 = 0x1 | 0x2;
/// FILE_FLAG_BACKUP_SEMANTICS (directories) | FILE_FLAG_OPEN_REPARSE_POINT.
#[cfg(windows)]
const HOLD_FLAGS: u32 = 0x0200_0000 | 0x0020_0000;

/// FILE_TRAVERSE (= FILE_EXECUTE) | FILE_READ_ATTRIBUTES | SYNCHRONIZE.
#[cfg(windows)]
const HOLD_ACCESS: u32 = 0x0010_00A0;

/// Traverse access makes the share mode bind (FILE_EXECUTE is in the share
/// check's read mask; a handle with no read or traverse access records no
/// sharing and would block nothing) while needing only the Traverse right, so
/// traverse-only ancestors (e.g. `\\server\users$`) still work.
/// FILE_READ_ATTRIBUTES serves `metadata()`.
#[cfg(windows)]
fn hold(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .access_mode(HOLD_ACCESS)
        .share_mode(HOLD_SHARE)
        .custom_flags(HOLD_FLAGS)
        .open(path)
}

/// A directory that does not redirect: refuses name-surrogate reparse points
/// (symlinks, junctions, mount points) and allows non-surrogate tags such as
/// cloud-file placeholders (OneDrive), dedup and WOF.
#[cfg(windows)]
fn plain_directory(file: &File) -> io::Result<()> {
    // std reads the reparse tag for a handle with FILE_ATTRIBUTE_REPARSE_POINT
    // (GetFileInformationByHandleEx(FileAttributeTagInfo)). `is_symlink()` is
    // "reparse point AND IsReparseTagNameSurrogate (tag & 0x2000_0000)", and
    // `is_dir()` is false for a surrogate. Same test as
    // command_sandbox/project_secrets/portable/windows.rs:8-10.
    let kind = file.metadata()?.file_type();
    if kind.is_symlink() || !kind.is_dir() {
        return Err(unsafe_path());
    }
    Ok(())
}

#[cfg(windows)]
impl AnchoredDir {
    fn open_names(root: &Path, names: &[&OsStr], missing: Missing) -> io::Result<Self> {
        let mut held = Vec::new();
        for ancestor in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
            held.push(hold(ancestor)?);
        }
        let root_index = held.len() - 1;
        let mut dir = Self {
            path: root.to_path_buf(),
            held,
            root_index,
        };
        dir.check_chain()?;
        for name in names {
            let path = dir.path.join(name);
            if missing == Missing::Create {
                match std::fs::create_dir(&path) {
                    Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                        return Err(error);
                    }
                    _ => {}
                }
                // The parent may have been made a junction in place while it was
                // still empty; a mkdir through it is then refused here.
                dir.check_chain()?;
            }
            dir.held.push(hold(&path)?);
            dir.path = path;
            dir.check_chain()?;
        }
        Ok(dir)
    }

    /// Every held directory from the root down is still a non-redirecting
    /// directory. An empty directory can be made a junction in place, so this
    /// runs after each step, and once more after the temporary file exists,
    /// when every directory in the chain is non-empty and can no longer be
    /// converted.
    fn check_chain(&self) -> io::Result<()> {
        self.held[self.root_index..]
            .iter()
            .try_for_each(plain_directory)
    }

    /// Creates `name` exclusively, then re-checks the whole chain before
    /// anything is published.
    pub fn create_new(&self, name: &OsStr, _mode: Option<FileMode>) -> io::Result<File> {
        let target = self.path.join(single(name)?);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        if let Err(error) = self.check_chain() {
            drop(file);
            let _ = std::fs::remove_file(&target);
            return Err(error);
        }
        Ok(file)
    }

    /// Atomically replaces `to` with `from`, both in this directory.
    pub fn replace(
        &self,
        from: &OsStr,
        to: &OsStr,
        before_retry: &mut dyn FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        super::sys::replace_file(
            &self.path.join(single(from)?),
            &self.path.join(single(to)?),
            before_retry,
        )
    }

    /// Publishes `from` as a new name `to` without replacing a peer.
    pub fn hard_link(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        std::fs::hard_link(self.path.join(single(from)?), self.path.join(single(to)?))
    }

    /// Removes a file entry from the commit directory.
    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        std::fs::remove_file(self.path.join(single(name)?))
    }
}
