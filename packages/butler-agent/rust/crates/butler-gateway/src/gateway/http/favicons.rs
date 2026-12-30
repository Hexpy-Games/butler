//! Authenticated same-origin favicon assets. Work happens only on a cache miss.
pub(super) mod disk;
mod fetch;
pub(super) mod policy;

use super::{HttpError, HttpState, query};
use crate::gateway::{AppHistoryCommand, AppLibraryCommand};
use axum::{
    http::{HeaderMap, HeaderValue, Uri, header},
    response::Response,
};
use indexmap::IndexMap;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore, watch};

#[derive(Clone)]
struct Icon {
    bytes: Vec<u8>,
    mime: &'static str,
    ext: &'static str,
}
impl Icon {
    fn new(bytes: Vec<u8>) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > fetch::ICON_LIMIT {
            return None;
        }
        let (mime, ext) = policy::raster(&bytes)?;
        Some(Self { bytes, mime, ext })
    }
}

enum Entry {
    Ready {
        icon: Option<Icon>,
        fetched: Instant,
    },
    Pending(watch::Receiver<Option<Option<Icon>>>),
}

pub(super) struct Favicons {
    root: Option<PathBuf>,
    cache: Mutex<IndexMap<String, Entry>>,
    outbound: Semaphore,
    writes: Arc<Mutex<()>>,
}
impl Favicons {
    pub(super) fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            cache: Mutex::new(IndexMap::new()),
            outbound: Semaphore::new(4),
            writes: Arc::new(Mutex::new(())),
        }
    }

    async fn lookup(
        self: &Arc<Self>,
        host: &str,
        user_agent: Option<HeaderValue>,
    ) -> Option<watch::Receiver<Option<Option<Icon>>>> {
        let mut cache = self.cache.lock().await;
        if let Some(entry) = cache.shift_remove(host) {
            match entry {
                Entry::Pending(receiver) => {
                    cache.insert(host.to_owned(), Entry::Pending(receiver.clone()));
                    return Some(receiver);
                }
                Entry::Ready { icon, fetched }
                    if icon.is_some() || fetched.elapsed() < Duration::from_secs(3600) =>
                {
                    let (_, receiver) = watch::channel(Some(icon.clone()));
                    cache.insert(host.to_owned(), Entry::Ready { icon, fetched });
                    return Some(receiver);
                }
                Entry::Ready { .. } => {}
            }
        }
        Self::make_room(&mut cache)?;
        let (sender, receiver) = watch::channel(None);
        cache.insert(host.to_owned(), Entry::Pending(receiver.clone()));
        let service = Arc::clone(self);
        let host = host.to_owned();
        tokio::spawn(async move { service.populate(host, user_agent, sender).await });
        Some(receiver)
    }

    fn make_room(cache: &mut IndexMap<String, Entry>) -> Option<()> {
        if cache.len() == 256 {
            let oldest = cache
                .iter()
                .position(|(_, entry)| matches!(entry, Entry::Ready { .. }))?;
            cache.shift_remove_index(oldest);
        }
        Some(())
    }

    async fn cached(&self, host: &str) -> Option<Option<Icon>> {
        {
            let mut cache = self.cache.lock().await;
            match cache.get_full(host) {
                Some((_, _, Entry::Pending(_))) => return None,
                Some((index, _, Entry::Ready { icon, fetched }))
                    if icon.is_some() || fetched.elapsed() < Duration::from_secs(3600) =>
                {
                    let icon = icon.clone();
                    let last = cache.len() - 1;
                    cache.move_index(index, last);
                    return Some(icon);
                }
                Some((index, _, Entry::Ready { .. })) => {
                    cache.shift_remove_index(index);
                }
                None => {}
            }
        }
        let root = self.root.clone()?;
        let host = host.to_owned();
        let (host, answer) = tokio::task::spawn_blocking(move || {
            let answer = disk::load(&root, &host);
            (host, answer)
        })
        .await
        .ok()?;
        let answer = answer?;
        if let Some(icon) = &answer {
            let mut cache = self.cache.lock().await;
            if !cache.contains_key(&host) && Self::make_room(&mut cache).is_some() {
                cache.insert(
                    host,
                    Entry::Ready {
                        icon: Some(icon.clone()),
                        fetched: Instant::now(),
                    },
                );
            }
        }
        Some(answer)
    }

    async fn icon(self: &Arc<Self>, host: &str, user_agent: Option<HeaderValue>) -> Option<Icon> {
        if !policy::valid_host(host) {
            return None;
        }
        let mut receiver = self.lookup(host, user_agent).await?;
        tokio::time::timeout(Duration::from_millis(3500), async {
            loop {
                if let Some(icon) = receiver.borrow_and_update().clone() {
                    return icon;
                }
                if receiver.changed().await.is_err() {
                    return None;
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    async fn populate(
        self: Arc<Self>,
        host: String,
        user_agent: Option<HeaderValue>,
        sender: watch::Sender<Option<Option<Icon>>>,
    ) {
        let icon = tokio::time::timeout(Duration::from_millis(3500), self.load(&host, user_agent))
            .await
            .ok()
            .flatten();
        let mut cache = self.cache.lock().await;
        cache.shift_remove(&host);
        cache.insert(
            host,
            Entry::Ready {
                icon: icon.clone(),
                fetched: Instant::now(),
            },
        );
        let _ = sender.send(Some(icon));
    }

    async fn load(&self, host: &str, user_agent: Option<HeaderValue>) -> Option<Icon> {
        if let Some(root) = self.root.clone() {
            let host = host.to_owned();
            if let Some(remembered) = tokio::task::spawn_blocking(move || disk::load(&root, &host))
                .await
                .ok()
                .flatten()
            {
                return remembered;
            }
        }
        let _permit = self.outbound.acquire().await.ok()?;
        let icon = match fetch::fetch(host, user_agent.as_ref()).await {
            fetch::Fetched::Icon(icon) => Some(icon),
            fetch::Fetched::Missing => None,
            fetch::Fetched::Unreachable => return None,
        };
        if let Some(root) = self.root.clone() {
            let write = Arc::clone(&self.writes).lock_owned().await;
            let host = host.to_owned();
            let copy = icon.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _write = write;
                disk::store(&root, &host, copy.as_ref())
            })
            .await;
        }
        icon
    }
}

/// The site sees the viewer's browser User-Agent, as when the browser itself asks.
pub(super) async fn get(
    state: Arc<HttpState>,
    uri: &Uri,
    headers: &HeaderMap,
) -> Result<Response, HttpError> {
    let params = query(uri);
    let host = params.get("host").map_or("", String::as_str);
    if !policy::valid_host(host) {
        return Ok(super::image_fetch::response(None));
    }
    let icon = if let Some(icon) = state.favicons.cached(host).await {
        icon
    } else if matches!(
        state
            .application
            .library(AppLibraryCommand::History(
                AppHistoryCommand::MayFetchIcon {
                    host: host.to_owned(),
                    turn: params.get("turn").cloned(),
                }
            ))
            .await,
        Ok(Value::Bool(true))
    ) {
        state
            .favicons
            .icon(host, headers.get(header::USER_AGENT).cloned())
            .await
    } else if let Some(root) = state.favicons.root.clone() {
        let host = host.to_owned();
        tokio::task::spawn_blocking(move || disk::stored(&root, &host))
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    Ok(super::image_fetch::response(
        icon.map(|icon| (icon.bytes, icon.mime)),
    ))
}
