//! The Windows release shape of the install fixtures, and hostile zips.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, ZipWriter};
use butler_platform::launcher::{AGENT_BINARY, STANDALONE_LAUNCHER};
use tar::EntryType;

use super::RawEntry;
use crate::e2e::HarnessError;

/// The launcher `scripts/package-windows-agent.py` writes.
const LAUNCHER: &[u8] = b"@echo off\r\nREM butler-native-launcher v1\r\n\"%~dp0butler-agent.exe\" --installation-root \"%~dp0.\" --resource-root \"%~dp0resources\" %*\r\n";

/// Writes the release zip of `binary`, the sandbox `helper` when there is
/// one, the launcher, a copy of `resources` and `manifest`.
pub(super) fn write_release(
    path: &Path,
    binary: &Path,
    helper: Option<(&str, &Path)>,
    resources: &Path,
    manifest: &[u8],
) -> Result<(), HarnessError> {
    let mut zip = ZipWriter::new(File::create(path)?);
    add_file(&mut zip, AGENT_BINARY, binary)?;
    if let Some((name, helper)) = helper {
        add_file(&mut zip, name, helper)?;
    }
    add_bytes(&mut zip, STANDALONE_LAUNCHER, LAUNCHER)?;
    add_tree(&mut zip, resources, "resources")?;
    add_bytes(&mut zip, "native-agent-manifest.json", manifest)?;
    zip.finish().map_err(io::Error::from)?.flush()?;
    Ok(())
}

/// Writes a zip of `entries`, their names kept exactly as given.
pub fn hostile_zip(path: &Path, entries: &[RawEntry<'_>]) -> Result<(), HarnessError> {
    let mut zip = ZipWriter::new(File::create(path)?);
    for entry in entries {
        if entry.kind == EntryType::Symlink {
            zip.add_symlink(entry.name, entry.link.unwrap_or_default(), options())
                .map_err(io::Error::from)?;
        } else {
            add_bytes(&mut zip, entry.name, entry.data)?;
        }
    }
    zip.finish().map_err(io::Error::from)?.flush()?;
    Ok(())
}

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1))
}

fn add_bytes(zip: &mut ZipWriter<File>, name: &str, data: &[u8]) -> Result<(), HarnessError> {
    zip.start_file(name, options()).map_err(io::Error::from)?;
    zip.write_all(data)?;
    Ok(())
}

fn add_file(zip: &mut ZipWriter<File>, name: &str, source: &Path) -> Result<(), HarnessError> {
    zip.start_file(name, options()).map_err(io::Error::from)?;
    io::copy(&mut File::open(source)?, zip)?;
    Ok(())
}

/// Adds `directory` as `name`, every directory included: the resource digest
/// counts empty ones too.
fn add_tree(zip: &mut ZipWriter<File>, directory: &Path, name: &str) -> Result<(), HarnessError> {
    zip.add_directory(name, options())
        .map_err(io::Error::from)?;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let child = format!("{name}/{}", entry.file_name().to_string_lossy());
        if fs::metadata(entry.path())?.is_dir() {
            add_tree(zip, &entry.path(), &child)?;
        } else {
            add_file(zip, &child, &entry.path())?;
        }
    }
    Ok(())
}
