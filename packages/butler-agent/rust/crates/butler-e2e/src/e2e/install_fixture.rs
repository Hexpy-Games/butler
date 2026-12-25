//! Agent archives built on the spot for the install scenarios: a
//! `butler.native-agent-install.v1` archive around the binary under test,
//! the update manifest that offers it, and hostile archives.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use butler_platform::launcher::{self, AGENT_BINARY, STANDALONE_LAUNCHER};
use butler_platform::process_names::Role;
use butler_platform::secure_fs::{self, FileMode};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};

use super::executable;
use super::installation::snapshot;
use super::{HarnessError, harness_error};

mod zip;
pub use self::zip::hostile_zip;

/// A built archive and what its manifest says about it.
pub struct Archive {
    pub path: PathBuf,
    /// SHA-256 of the archive file.
    pub sha256: String,
    pub version: String,
    /// The version directory it installs into, `<version>-<sha8>`.
    pub dir: String,
}

/// Builds this host's release archive in `out_dir` (a zip on Windows, a
/// `.tar.gz` elsewhere): `binary` as the Agent executable (stripped except on
/// Windows, as releases ship it), the sandbox helper when one sits beside it,
/// the standalone launcher, a copy of `resources`, and the manifest with the
/// digests the installer verifies. Versions built from one binary differ by
/// version only, so their directories differ as well. Equal inputs are packed
/// once, into a cache shared across test processes, and copied from it.
pub fn build_archive(
    out_dir: &Path,
    version: &str,
    binary: &Path,
    resources: &Path,
) -> Result<Archive, HarnessError> {
    let source_sha = file_sha256(binary)?;
    let resources_sha = tree_sha256(resources)?;
    let helper = binary.with_file_name(helper_name());
    let helper = helper.is_file().then_some(helper.as_path());
    let helper_sha = helper.map(file_sha256).transpose()?.unwrap_or_default();
    // The packing code is an input too: an edit to it must pack again.
    let packer = include_str!("install_fixture.rs");
    let zip_packer = include_str!("install_fixture/zip.rs");
    let contents = hex(&Sha256::digest(format!(
        "{source_sha}\n{helper_sha}\n{resources_sha}\n{packer}\n{zip_packer}"
    )));

    let cache = snapshot::cache_dir()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cache.join("archive.lock"))?;
    lock.lock()?;
    let same_contents = format!("archive-{}-", &contents[..32]);
    let version_sha = hex(&Sha256::digest(version));
    let prefix = format!("{same_contents}{}-", &version_sha[..16]);
    let (cached, sha8) = if let Some(hit) = cached_archive(&cache, &prefix)? {
        hit
    } else {
        remove_other_contents(&cache, &same_contents)?;
        pack_into_cache(
            &cache,
            &prefix,
            version,
            binary,
            helper,
            resources,
            &resources_sha,
        )?
    };
    fs::create_dir_all(out_dir)?;
    let path = out_dir.join(archive_name(version, &sha8));
    fs::copy(cached, &path)?;
    archive(path, version, &sha8)
}

/// The cached archive named `<prefix><sha8>.<ext>`, with that sha8 (of the
/// packed binary).
fn cached_archive(cache: &Path, prefix: &str) -> Result<Option<(PathBuf, String)>, HarnessError> {
    let suffix = format!(".{}", extension());
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let sha8 = name
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(&suffix));
        if let Some(sha8) = sha8 {
            return Ok(Some((entry.path(), sha8.to_owned())));
        }
    }
    Ok(None)
}

/// Removes the archives of other contents, leaving one per version of these.
fn remove_other_contents(cache: &Path, same_contents: &str) -> Result<(), HarnessError> {
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("archive-") && !name.starts_with(same_contents) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Packs under a temporary name and renames, so that a run killed halfway
/// leaves no usable name.
fn pack_into_cache(
    cache: &Path,
    prefix: &str,
    version: &str,
    binary: &Path,
    helper: Option<&Path>,
    resources: &Path,
    resources_sha: &str,
) -> Result<(PathBuf, String), HarnessError> {
    // Windows keeps symbols in a separate file.
    let windows = launcher::node_platform() == "win32";
    let stripped = cache.join("agent.stripped");
    let packed = if windows {
        binary
    } else {
        strip(binary, &stripped)?;
        &stripped
    };
    let partial = cache.join("archive.partial");
    let binary_sha = file_sha256(packed)?;
    pack(
        &partial,
        version,
        packed,
        &binary_sha,
        helper,
        resources,
        resources_sha,
    )?;
    if !windows {
        fs::remove_file(&stripped)?;
    }
    let sha8 = binary_sha[..8].to_owned();
    let path = cache.join(format!("{prefix}{sha8}.{}", extension()));
    fs::rename(partial, &path)?;
    Ok((path, sha8))
}

fn strip(binary: &Path, target: &Path) -> Result<(), HarnessError> {
    // A killed run may have left a read-only copy.
    let _ = fs::remove_file(target);
    let output = Command::new("strip")
        .arg("-o")
        .arg(target)
        .arg(binary)
        .output()?;
    if !output.status.success() {
        return Err(harness_error(format!(
            "strip {}: {}: {}",
            binary.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

fn helper_name() -> String {
    format!("butler-sandbox{}", std::env::consts::EXE_SUFFIX)
}

fn extension() -> &'static str {
    if launcher::node_platform() == "win32" {
        "zip"
    } else {
        "tar.gz"
    }
}

fn archive_name(version: &str, sha8: &str) -> String {
    format!("butler-agent-{version}-{sha8}.{}", extension())
}

fn archive(path: PathBuf, version: &str, sha8: &str) -> Result<Archive, HarnessError> {
    Ok(Archive {
        sha256: file_sha256(&path)?,
        path,
        version: version.to_owned(),
        dir: format!("{version}-{sha8}"),
    })
}

/// [`build_archive`] around a tiny stand-in executable that differs per
/// `version` and `tag` and a two-file resource tree: the installer only
/// hashes and unpacks what it installs, so scenarios that never start the
/// installed Agent need not carry a real binary.
pub fn build_stub_archive(
    out_dir: &Path,
    version: &str,
    tag: &str,
) -> Result<Archive, HarnessError> {
    stub(out_dir, version, tag, 0)
}

/// [`build_stub_archive`] whose executable exits with status 1: an update to
/// it installs, and the restart onto it fails.
pub fn build_failing_archive(
    out_dir: &Path,
    version: &str,
    tag: &str,
) -> Result<Archive, HarnessError> {
    stub(out_dir, version, tag, 1)
}

fn stub(out_dir: &Path, version: &str, tag: &str, status: u8) -> Result<Archive, HarnessError> {
    let stage = out_dir.join(format!("stub-{version}-{tag}"));
    fs::create_dir_all(stage.join("resources/nested"))?;
    let binary = stage.join("butler-agent");
    let aliases = [Role::Memory, Role::Restart, Role::Update].map(Role::file_name);
    let prepare_links = aliases
        .iter()
        .map(|name| format!("  ln \"$0\" \"${{0%/*}}/{name}\""))
        .collect::<Vec<_>>()
        .join("\n");
    executable::write_script(
        &binary,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"--prepare-process-links\" ]; then\n  set -e\n{prepare_links}\n  exit 0\nfi\n# {version} {tag}\nexit {status}\n"
        ),
    )?;
    fs::write(stage.join("resources/a.txt"), "a")?;
    fs::write(stage.join("resources/nested/b.txt"), "b")?;
    let resources = stage.join("resources");
    let binary_sha = file_sha256(&binary)?;
    let path = out_dir.join(archive_name(version, &binary_sha[..8]));
    pack(
        &path,
        version,
        &binary,
        &binary_sha,
        None,
        &resources,
        &tree_sha256(&resources)?,
    )?;
    fs::remove_dir_all(&stage)?;
    archive(path, version, &binary_sha[..8])
}

/// Writes the archive of `binary`, whose SHA-256 is `binary_sha`, to `path`.
fn pack(
    path: &Path,
    version: &str,
    binary: &Path,
    binary_sha: &str,
    helper: Option<&Path>,
    resources: &Path,
    resources_sha: &str,
) -> Result<(), HarnessError> {
    let helper_name = helper_name();
    let helper = helper.map(|helper| (helper_name.as_str(), helper));
    let mut manifest = serde_json::json!({
        "schema": "butler.native-agent-install.v1",
        "version": version,
        "appVersion": null,
        "platform": launcher::node_platform(),
        "architecture": launcher::node_architecture(),
        "binary": AGENT_BINARY,
        "resources": "resources",
        "launcher": STANDALONE_LAUNCHER,
        "binarySha256": binary_sha,
        "resourcesSha256": resources_sha,
    });
    if let Some((_, helper)) = helper {
        manifest["sandboxSha256"] = file_sha256(helper)?.into();
    }
    let manifest = serde_json::to_vec_pretty(&manifest)?;
    if launcher::node_platform() == "win32" {
        zip::write_release(path, binary, helper, resources, &manifest)?;
    } else {
        write_tar(path, binary, helper, resources, &manifest)?;
    }
    Ok(())
}

fn write_tar(
    path: &Path,
    binary: &Path,
    helper: Option<(&str, &Path)>,
    resources: &Path,
    manifest: &[u8],
) -> Result<(), HarnessError> {
    let mut builder = Builder::new(GzEncoder::new(File::create(path)?, Compression::fast()));
    let programs = std::iter::once((AGENT_BINARY, binary)).chain(helper);
    for (name, source) in programs {
        let mut header = Header::new_gnu();
        header.set_size(fs::metadata(source)?.len());
        header.set_mode(FileMode::EXECUTABLE.bits());
        builder.append_data(&mut header, name, File::open(source)?)?;
    }
    let mut link = Header::new_gnu();
    link.set_entry_type(EntryType::Symlink);
    link.set_size(0);
    link.set_mode(FileMode::EXECUTABLE.bits());
    builder.append_link(&mut link, STANDALONE_LAUNCHER, AGENT_BINARY)?;
    builder.append_dir_all("resources", resources)?;
    let mut header = Header::new_gnu();
    header.set_size(manifest.len() as u64);
    header.set_mode(FileMode::ORDINARY.bits());
    builder.append_data(&mut header, "native-agent-manifest.json", manifest)?;
    builder.into_inner()?.finish()?.flush()?;
    Ok(())
}

/// Makes every file and directory under `root` read-only, as an unpacked
/// release archive leaves them (children first, so each directory is still
/// searchable while its entries change).
pub fn make_read_only(root: &Path) -> Result<(), HarnessError> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.is_dir() {
            make_read_only(&path)?;
        } else {
            secure_fs::set_file_mode(&path, FileMode::READ_ONLY).transpose()?;
        }
    }
    secure_fs::set_file_mode(root, FileMode::READ_ONLY_DIRECTORY).transpose()?;
    Ok(())
}

/// The `<os>-<arch>` label of this host's release artifact.
pub fn release_platform() -> String {
    butler_platform::launcher::release_platform()
}

/// Writes an update manifest with one artifact per `(platform, archive)`;
/// a platform of `None` leaves the artifact unlabelled.
pub fn write_update_manifest(
    path: &Path,
    artifacts: &[(Option<String>, &Archive)],
) -> Result<(), HarnessError> {
    let artifacts: Vec<_> = artifacts
        .iter()
        .map(|(platform, archive)| {
            let mut artifact = serde_json::json!({
                "component": "service",
                "canonical_component": "agent",
                "product": "butler-agent",
                "profile": "agent-standalone",
                "version": archive.version,
                "channel": "stable",
                "artifact_url": archive.path,
                "sha256": archive.sha256,
                "integrity": {"digestAlgorithm": "sha256", "digest": archive.sha256, "signature": null},
                "bundled_components": ["service"],
                "protocol_compatibility": {
                    "protocol": "butler.agent.v1",
                    "minimumAgentProtocol": "butler.agent.v1",
                    "maximumAgentProtocol": "butler.agent.v1"
                },
                "update_policy": "explicit",
                "restart_policy": "restart-service",
                "updater_owner": "butler-agent",
                "payload_format": "agent-archive",
                "staging_policy": "butler-data-updates",
                "activation_policy": "butler-managed",
                "rollback_policy": "supported",
            });
            if let Some(platform) = platform {
                artifact["platform"] = platform.clone().into();
            }
            artifact
        })
        .collect();
    let newest = artifacts
        .last()
        .and_then(|artifact| artifact["version"].as_str())
        .unwrap_or_default()
        .to_owned();
    let manifest = serde_json::json!({
        "schema": "butler.update-manifest.v1",
        "product": "butler-agent",
        "agent_version": newest,
        "artifacts": artifacts,
    });
    fs::write(path, serde_json::to_vec_pretty(&manifest)?)?;
    Ok(())
}

/// One entry of a hostile archive, written without the checks the tar
/// library applies to paths (so `..` and absolute names get through).
pub struct RawEntry<'a> {
    pub name: &'a str,
    pub kind: EntryType,
    pub link: Option<&'a str>,
    pub data: &'a [u8],
}

/// Writes a gzip tar of `entries` exactly as given.
pub fn hostile_archive(path: &Path, entries: &[RawEntry<'_>]) -> Result<(), HarnessError> {
    let mut builder = Builder::new(GzEncoder::new(File::create(path)?, Compression::fast()));
    for entry in entries {
        let mut header = Header::new_gnu();
        let gnu = header
            .as_gnu_mut()
            .ok_or_else(|| harness_error("not a GNU header"))?;
        let name = entry.name.as_bytes();
        gnu.name
            .get_mut(..name.len())
            .ok_or_else(|| harness_error("entry name too long"))?
            .copy_from_slice(name);
        if let Some(link) = entry.link {
            let link = link.as_bytes();
            gnu.linkname
                .get_mut(..link.len())
                .ok_or_else(|| harness_error("link name too long"))?
                .copy_from_slice(link);
        }
        header.set_entry_type(entry.kind);
        header.set_size(entry.data.len() as u64);
        header.set_mode(FileMode::ORDINARY.bits());
        header.set_cksum();
        builder.append(&header, entry.data)?;
    }
    builder.into_inner()?.finish()?.flush()?;
    Ok(())
}

pub fn file_sha256(path: &Path) -> Result<String, HarnessError> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest)?;
    Ok(hex(&digest.finalize()))
}

/// The resource-tree digest of the install manifest: entries sorted by name,
/// each as a `d:`, `f:` or `l:` line, files followed by their bytes.
pub fn tree_sha256(root: &Path) -> Result<String, HarnessError> {
    let mut digest = Sha256::new();
    tree_into(&mut digest, root, "")?;
    Ok(hex(&digest.finalize()))
}

fn tree_into(digest: &mut Sha256, directory: &Path, relative: &str) -> Result<(), HarnessError> {
    let mut entries: Vec<_> = fs::read_dir(directory)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let label = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            let target = fs::read_link(entry.path())?;
            digest.update(format!("l:{label}:{}\n", target.display()).as_bytes());
        } else if kind.is_dir() {
            digest.update(format!("d:{label}\n").as_bytes());
            tree_into(digest, &entry.path(), &label)?;
        } else {
            digest.update(format!("f:{label}\n").as_bytes());
            digest.update(fs::read(entry.path())?);
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}
