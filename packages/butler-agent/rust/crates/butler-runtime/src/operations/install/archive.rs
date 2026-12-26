//! Safe extraction of an Agent `.tar.gz` or `.zip` into a fresh directory.
//!
//! An entry is written only when it is a regular file, a directory or (tar
//! only) a relative symbolic link, and only inside the destination: no
//! absolute or `..` path, no name some host cannot keep as written, no
//! repeated path, no write through a symbolic link, no link that can lead out
//! of the tree, and no hard link, device or other special file. Files are
//! created exclusively, so nothing that is already there is overwritten or
//! followed. A repeated name is refused in a tar; the zip reader keeps only
//! the last entry of an identical name, so one file is written once. Links are
//! created after every file is written, and an entry below an accepted link is
//! refused by its path, whether or not the host can create links.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use butler_platform::{install_link, launcher, secure_fs};
use flate2::read::GzDecoder;
use indexmap::IndexMap;
use tar::{Archive, Entry, EntryType};
use zip::ZipArchive;

use crate::operations::update::{UpdateCode, UpdateError};

const MAX_ENTRIES: usize = 50_000;
const MAX_TOTAL_BYTES: u64 = 4 << 30;
const GZIP_MAGIC: &[u8] = &[0x1f, 0x8b];
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

/// Extracts the gzip-compressed tar or zip archive at `archive`, told apart by
/// content, into `destination`, an existing empty directory.
///
/// # Errors
///
/// `install_archive_format_unsupported` when the file is neither,
/// `install_archive_unsafe` for an entry that breaks the rules above,
/// `install_archive_too_large`, or `install_write_failed`.
pub(super) fn extract(archive: &Path, destination: &Path) -> Result<(), UpdateError> {
    let open = || File::open(archive).map_err(write_failed);
    let unsupported = || UpdateError::from(UpdateCode::InstallArchiveFormatUnsupported);
    let mut magic = Vec::with_capacity(ZIP_MAGIC.len());
    open()?
        .take(ZIP_MAGIC.len() as u64)
        .read_to_end(&mut magic)
        .map_err(|_| unsupported())?;
    let extraction = Extraction {
        destination,
        seen: HashSet::new(),
        links: IndexMap::new(),
        written: 0,
    };
    if magic.starts_with(GZIP_MAGIC) {
        extract_tar(open()?, extraction)
    } else if magic == ZIP_MAGIC {
        extract_zip(open()?, extraction)
    } else {
        Err(unsupported())
    }
}

fn extract_tar(file: File, mut extraction: Extraction<'_>) -> Result<(), UpdateError> {
    let mut tar = Archive::new(GzDecoder::new(file));
    let entries = tar.entries().map_err(unsafe_entry)?;
    for (index, entry) in entries.enumerate() {
        if index >= MAX_ENTRIES {
            return Err(UpdateCode::InstallArchiveTooLarge.into());
        }
        let mut entry = entry.map_err(unsafe_entry)?;
        let Some(relative) = extraction.admit(&entry.path().map_err(unsafe_entry)?)? else {
            continue;
        };
        match entry.header().entry_type() {
            EntryType::Directory => make_directory(extraction.destination, &relative)?,
            EntryType::Regular | EntryType::Continuous => {
                let mode = entry.header().mode().unwrap_or(0);
                extraction.write_file(&relative, &mut entry, mode)?;
            }
            EntryType::Symlink => extraction.accept_link(relative, &entry)?,
            _ => return Err(UpdateCode::InstallArchiveUnsafe.into()),
        }
    }
    for (relative, target) in &extraction.links {
        write_link(extraction.destination, relative, target)?;
    }
    Ok(())
}

fn extract_zip(file: File, mut extraction: Extraction<'_>) -> Result<(), UpdateError> {
    let unsafe_zip = |error: zip::result::ZipError| unsafe_entry(error.into());
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(unsafe_zip)?;
    if zip.len() > MAX_ENTRIES {
        return Err(UpdateCode::InstallArchiveTooLarge.into());
    }
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(unsafe_zip)?;
        let Some(relative) = extraction.admit(Path::new(entry.name()))? else {
            continue;
        };
        let mode = entry.unix_mode().unwrap_or(0);
        if !secure_fs::FileMode::from_bits(mode).is_plain_type(entry.is_dir()) {
            return Err(UpdateCode::InstallArchiveUnsafe.into());
        }
        if entry.is_dir() {
            make_directory(extraction.destination, &relative)?;
        } else {
            extraction.write_file(&relative, &mut entry, mode)?;
        }
    }
    Ok(())
}

/// What the rules shared by both formats have seen of one archive.
struct Extraction<'a> {
    destination: &'a Path,
    seen: HashSet<PathBuf>,
    /// Accepted links and their targets, in archive order.
    links: IndexMap<PathBuf, PathBuf>,
    written: u64,
}

impl Extraction<'_> {
    /// The entry's path below the destination; `None` for the archive root
    /// (`./`). Only portable plain components are allowed, each path once,
    /// none below an accepted link.
    fn admit(&mut self, path: &Path) -> Result<Option<PathBuf>, UpdateError> {
        // Before splitting: Windows would split at `\`.
        if path.to_str().is_none_or(|path| path.contains('\\')) {
            return Err(UpdateCode::InstallArchiveUnsafe.into());
        }
        let mut relative = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) if is_portable(part) => relative.push(part),
                _ => return Err(UpdateCode::InstallArchiveUnsafe.into()),
            }
        }
        if relative.as_os_str().is_empty() {
            return Ok(None);
        }
        let below_link = relative
            .ancestors()
            .skip(1)
            .any(|above| self.links.contains_key(above));
        if below_link || !self.seen.insert(relative.clone()) {
            return Err(UpdateCode::InstallArchiveUnsafe.into());
        }
        Ok(Some(relative))
    }

    /// Records a link to create once every file is written.
    fn accept_link<R: Read>(
        &mut self,
        relative: PathBuf,
        entry: &Entry<'_, R>,
    ) -> Result<(), UpdateError> {
        let target = entry
            .link_name()
            .map_err(unsafe_entry)?
            .ok_or(UpdateCode::InstallArchiveUnsafe)?;
        let depth = relative.components().count().saturating_sub(1);
        if !link_stays_inside(&target, depth) {
            return Err(UpdateCode::InstallArchiveUnsafe.into());
        }
        self.links.insert(relative, target.into_owned());
        Ok(())
    }

    /// Writes one regular file, counting the bytes actually written: a size
    /// an archive header declares does not bind what its stream holds.
    fn write_file(
        &mut self,
        relative: &Path,
        reader: &mut impl Read,
        mode: u32,
    ) -> Result<(), UpdateError> {
        let parent = ensure_parents(self.destination, relative)?;
        let path = parent.join(file_name(relative)?);
        let executable = secure_fs::FileMode::from_bits(mode).is_executable();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(write_failed)?;
        let allowance = MAX_TOTAL_BYTES - self.written;
        self.written +=
            io::copy(&mut reader.take(allowance + 1), &mut file).map_err(write_failed)?;
        drop(file);
        if self.written > MAX_TOTAL_BYTES {
            return Err(UpdateCode::InstallArchiveTooLarge.into());
        }
        if executable {
            launcher::mark_executable(&path)
                .transpose()
                .map_err(write_failed)?;
        }
        Ok(())
    }
}

/// A name every host keeps as written: UTF-8, one plain component, not a
/// Windows device name, and no trailing `.` or space, which Windows drops.
fn is_portable(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        install_link::is_plain_name(name)
            && !install_link::is_device_name(name)
            && !name.ends_with(['.', ' '])
    })
}

fn make_directory(destination: &Path, relative: &Path) -> Result<(), UpdateError> {
    let parent = ensure_parents(destination, relative)?;
    let path = parent.join(file_name(relative)?);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(UpdateCode::InstallArchiveUnsafe.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&path).map_err(write_failed)
        }
        Err(error) => Err(write_failed(error)),
    }
}

fn write_link(destination: &Path, relative: &Path, target: &Path) -> Result<(), UpdateError> {
    let parent = ensure_parents(destination, relative)?;
    secure_fs::symlink(target, &parent.join(file_name(relative)?)).map_err(write_failed)
}

/// A link target that cannot lead out of the tree: relative, with `..` only
/// as a leading run. The link's own parents are real directories (see
/// [`ensure_parents`]), so the leading run may climb as high as the link is
/// deep (`depth` parent directories), and the remaining names only descend.
fn link_stays_inside(target: &Path, depth: usize) -> bool {
    let mut descending = false;
    let mut climb = 0_usize;
    let mut names = 0_usize;
    for component in target.components() {
        match component {
            Component::ParentDir if !descending => climb += 1,
            Component::Normal(_) => {
                descending = true;
                names += 1;
            }
            _ => return false,
        }
    }
    climb <= depth && (names > 0 || climb > 0)
}

/// Creates the missing directories above `relative` and returns the
/// destination path of its parent. A parent that exists as a symbolic link
/// or a file is refused: nothing is ever written through a link.
fn ensure_parents(destination: &Path, relative: &Path) -> Result<PathBuf, UpdateError> {
    let mut at = destination.to_path_buf();
    for component in relative.parent().into_iter().flat_map(Path::components) {
        at.push(component);
        match fs::symlink_metadata(&at) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(UpdateCode::InstallArchiveUnsafe.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&at).map_err(write_failed)?;
            }
            Err(error) => return Err(write_failed(error)),
        }
    }
    Ok(at)
}

fn file_name(relative: &Path) -> Result<&std::ffi::OsStr, UpdateError> {
    relative
        .file_name()
        .ok_or_else(|| UpdateCode::InstallArchiveUnsafe.into())
}

fn write_failed(error: io::Error) -> UpdateError {
    UpdateError::caused(UpdateCode::InstallWriteFailed, error)
}

/// A malformed archive entry (or a corrupt stream) is refused as unsafe.
fn unsafe_entry(error: io::Error) -> UpdateError {
    UpdateError::caused(UpdateCode::InstallArchiveUnsafe, error)
}
