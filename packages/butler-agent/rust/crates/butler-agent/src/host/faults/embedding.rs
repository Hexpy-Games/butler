//! Local asset fixtures for the explicitly selected fault build.
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Deserialize)]
pub(in crate::host) struct Asset {
    pub relative: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Deserialize)]
pub(in crate::host) struct Manifest {
    pub assets: Vec<Asset>,
    pub sources: Vec<String>,
}

fn local_source(source: &str) -> bool {
    reqwest::Url::parse(source)
        .is_ok_and(|url| url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
}

pub(in crate::host) fn embedding_manifest(pinned: &[&str]) -> Option<Manifest> {
    local_manifest("BUTLER_E2E_EMBED_MANIFEST", pinned)
}

pub(in crate::host) fn voice_manifest(pinned: &[&str]) -> Option<Manifest> {
    local_manifest("BUTLER_E2E_VOICE_MANIFEST", pinned)
}

pub(in crate::host) fn voice_text(
    model: &std::path::Path,
    pcm_bytes: usize,
    owner_gone: &AtomicBool,
) -> Option<String> {
    std::env::var_os("BUTLER_E2E_VOICE_MANIFEST")?;
    let mut path = model.as_os_str().to_owned();
    path.push(".txt");
    let path = std::path::Path::new(&path);
    while !path.exists() {
        if owner_gone.load(Ordering::Relaxed) {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let content = std::fs::read_to_string(path).ok()?;
    Some(format!("{} {pcm_bytes}", content))
}

fn local_manifest(variable: &str, pinned: &[&str]) -> Option<Manifest> {
    let raw = std::env::var(variable).ok()?;
    let value = serde_json::from_str::<Manifest>(&raw).ok()?;
    (value.assets.len() == pinned.len()
        && value.assets.iter().zip(pinned).all(|(asset, relative)| {
            asset.relative == *relative && asset.bytes > 0 && asset.bytes < 1024 * 1024
        })
        && !value.sources.is_empty()
        && value.sources.iter().all(|source| local_source(source)))
    .then_some(value)
}

pub(in crate::host) fn embedding_sources() -> Option<Vec<String>> {
    std::env::var("BUTLER_E2E_EMBED_SOURCES")
        .ok()
        .filter(|source| local_source(source))
        .map(|source| vec![source])
}

/// The harness opts into local-only acquisition independently of its test tier.
pub(in crate::host) fn local_asset_sources(sources: &[String]) -> Result<(), &'static str> {
    if std::env::var("BUTLER_E2E_EMBED_LOCAL_ONLY").as_deref() == Ok("1")
        && !sources.iter().all(|source| local_source(source))
    {
        eprintln!(
            "embed_asset_real_download_forbidden_in_stub: BUTLER_E2E_EMBED_LOCAL_ONLY=1 requires \
             local BUTLER_E2E_EMBED_SOURCES or BUTLER_E2E_EMBED_MANIFEST; \
             supply cached assets with BUTLER_E2E_EMBEDDING_ASSETS"
        );
        return Err("embed_asset_real_download_forbidden_in_stub");
    }
    Ok(())
}
