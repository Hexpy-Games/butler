//! Loaded once, write-through credentials; one-shot expiry after authentication.
use super::super::HttpError;
use super::invites::InviteRegistry;
use crate::gateway::{
    DeviceKind, DeviceOrigin, GatewayApplication, PairedDevice,
    crypto::{constant_time_eq, random_bytes},
};
use axum::http::{HeaderMap, HeaderValue, header};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use parking_lot::RwLock;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Fixed lifetime from issuance; activity never renews a captured credential.
const SESSION_TTL: u64 = 30 * 24 * 60 * 60;

const DEVICE_TOKEN_PREFIX: &str = "bdt_";

/// A browser credential past its fixed lifetime can never authenticate again.
fn expired(device: &PairedDevice, now: u64) -> bool {
    device.kind == DeviceKind::Browser && now >= device.created_at.saturating_add(SESSION_TTL)
}

/// A paired device's credential on this request: its stream closer, and
/// whether it came as a device token (else the cookie).
pub(in crate::gateway::http) struct DeviceAuth {
    pub(in crate::gateway::http) closed: CancellationToken,
    pub(in crate::gateway::http) token: bool,
}

struct Entry {
    device: PairedDevice,
    seen: AtomicU64,
    persisted: AtomicU64,
    closed: CancellationToken,
    expiry_scheduled: AtomicBool,
}

pub(in crate::gateway::http) struct DeviceRegistry {
    application: Arc<dyn GatewayApplication>,
    invites: InviteRegistry,
    entries: RwLock<Arc<HashMap<String, Arc<Entry>>>>,
    changes: tokio::sync::Mutex<()>,
    shutdown: CancellationToken,
    cookie_name: String,
    host_cookie_name: String,
    butler_id: String,
    #[cfg(feature = "e2e-fixtures")]
    clock_offset: AtomicU64,
}

impl DeviceRegistry {
    pub(in crate::gateway::http) async fn load(
        application: Arc<dyn GatewayApplication>,
        port: Option<u16>,
        shutdown: CancellationToken,
    ) -> Result<Self, HttpError> {
        let butler_id = application.butler_id().await?;
        let now = super::unix_seconds(std::time::SystemTime::now());
        let mut devices = application.load_devices().await?;
        for device in devices.iter().filter(|device| expired(device, now)) {
            application
                .revoke_devices(Some(device.id.clone()), now)
                .await?;
        }
        devices.retain(|device| !expired(device, now));
        let entries = devices
            .into_iter()
            .map(|device| {
                let entry = Arc::new(Entry {
                    seen: AtomicU64::new(device.last_seen_at),
                    persisted: AtomicU64::new(device.last_seen_at),
                    closed: shutdown.child_token(),
                    expiry_scheduled: AtomicBool::new(false),
                    device,
                });
                (entry.device.id.clone(), entry)
            })
            .collect();
        let suffix = port.map_or_else(String::new, |port| format!("_{port}"));
        Ok(Self {
            invites: InviteRegistry::new(application.clone()),
            application,
            entries: RwLock::new(Arc::new(entries)),
            changes: tokio::sync::Mutex::new(()),
            shutdown,
            cookie_name: format!("butler_session{suffix}"),
            host_cookie_name: format!("__Host-butler_session{suffix}"),
            butler_id,
            #[cfg(feature = "e2e-fixtures")]
            clock_offset: AtomicU64::new(0),
        })
    }

    pub(in crate::gateway::http) fn butler_id(&self) -> &str {
        &self.butler_id
    }

    pub(in crate::gateway::http) fn invites(&self) -> &InviteRegistry {
        &self.invites
    }

    pub(in crate::gateway::http) fn now(&self) -> u64 {
        let now = super::unix_seconds(std::time::SystemTime::now());
        #[cfg(feature = "e2e-fixtures")]
        let now = now.saturating_add(self.clock_offset.load(Ordering::Relaxed));
        now
    }

    #[cfg(feature = "e2e-fixtures")]
    pub(in crate::gateway::http) fn advance(&self, seconds: u64) {
        self.clock_offset.fetch_add(seconds, Ordering::Relaxed);
    }

    async fn insert(
        &self,
        name: &str,
        ip: &str,
        kind: DeviceKind,
        origin: DeviceOrigin,
        noise_static: Option<[u8; 32]>,
    ) -> Result<(String, String), HttpError> {
        let _change = self.changes.lock().await;
        let now = self.now();
        let secret = URL_SAFE_NO_PAD.encode(random_bytes());
        let id = uuid::Uuid::new_v4().to_string();
        let device = PairedDevice {
            id: id.clone(),
            secret_hash: Sha256::digest(secret.as_bytes()).to_vec(),
            name: name.into(),
            ip: ip.into(),
            created_at: now,
            last_seen_at: now,
            revoked_at: None,
            kind,
            origin,
            noise_static,
        };
        self.application.save_device(device.clone()).await?;
        let entry = Arc::new(Entry {
            device,
            seen: AtomicU64::new(now),
            persisted: AtomicU64::new(now),
            closed: self.shutdown.child_token(),
            expiry_scheduled: AtomicBool::new(false),
        });
        let mut entries = self.entries.write();
        Arc::make_mut(&mut entries).insert(id.clone(), entry);
        Ok((id, secret))
    }

    pub(in crate::gateway::http) async fn pair(
        &self,
        origin: DeviceOrigin,
        ip: &str,
        secure: bool,
    ) -> Result<(HeaderValue, String), HttpError> {
        let (id, secret) = self
            .insert("", ip, DeviceKind::Browser, origin, None)
            .await?;
        let name = if secure {
            &self.host_cookie_name
        } else {
            &self.cookie_name
        };
        let transport = if secure { "; Secure" } else { "" };
        let cookie = HeaderValue::from_str(&format!(
            "{name}=v2.{id}.{secret}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL}{transport}"
        ))
        .map_err(|_| HttpError::public(500, "session_unavailable", "Session unavailable."))?;
        Ok((cookie, id))
    }

    pub(in crate::gateway::http) async fn pair_token(
        &self,
        name: &str,
        ip: &str,
        kind: DeviceKind,
        noise_static: Option<[u8; 32]>,
    ) -> Result<(String, String), HttpError> {
        let (id, secret) = self
            .insert(name, ip, kind, DeviceOrigin::Remote, noise_static)
            .await?;
        let token = format!("{DEVICE_TOKEN_PREFIX}{id}.{secret}");
        Ok((id, token))
    }

    pub(in crate::gateway::http) fn authenticate(&self, headers: &HeaderMap) -> Option<DeviceAuth> {
        let now = self.now();
        if let Some(entry) = self.token_entry(headers) {
            entry.seen.fetch_max(now, Ordering::Relaxed);
            self.touch(entry.clone(), now);
            return Some(DeviceAuth {
                closed: entry.closed.clone(),
                token: true,
            });
        }
        let entry = self.presented_entry(headers)?;
        entry.seen.fetch_max(now, Ordering::Relaxed);
        Self::schedule_expiry(entry.clone(), now);
        self.touch(entry.clone(), now);
        Some(DeviceAuth {
            closed: entry.closed.clone(),
            token: false,
        })
    }

    pub(in crate::gateway::http) fn knows_token(&self, headers: &HeaderMap) -> bool {
        self.token_entry(headers).is_some()
    }

    pub(in crate::gateway::http) fn token_noise_static(
        &self,
        headers: &HeaderMap,
    ) -> Option<[u8; 32]> {
        self.token_entry(headers)?.device.noise_static
    }

    pub(in crate::gateway::http) fn knows_noise_static(&self, key: &[u8; 32]) -> bool {
        let snapshot = self.entries.read().clone();
        snapshot.values().any(|entry| {
            entry
                .device
                .noise_static
                .is_some_and(|stored| constant_time_eq(&stored, key))
                && !entry.closed.is_cancelled()
        })
    }

    pub(in crate::gateway::http) fn noise_device_count(&self) -> usize {
        self.entries
            .read()
            .values()
            .filter(|entry| entry.device.noise_static.is_some())
            .count()
    }

    fn token_entry(&self, headers: &HeaderMap) -> Option<Arc<Entry>> {
        let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        let token = crate::gateway::auth::bearer_token(value)?.strip_prefix(DEVICE_TOKEN_PREFIX)?;
        let (id, secret) = token.split_once('.')?;
        let snapshot = self.entries.read().clone();
        let hash = Sha256::digest(secret.as_bytes());
        let entry = snapshot.get(id);
        let target = entry.map_or(&[0; 32][..], |entry| entry.device.secret_hash.as_slice());
        let matches = constant_time_eq(&hash, target);
        entry
            .filter(|entry| {
                matches && entry.device.kind != DeviceKind::Browser && !entry.closed.is_cancelled()
            })
            .cloned()
    }

    pub(in crate::gateway::http) fn presented(&self, headers: &HeaderMap) -> Option<String> {
        self.presented_entry(headers).map(|e| e.device.id.clone())
    }

    /// The device id a valid device token on this request names.
    pub(in crate::gateway::http) fn token_device_id(&self, headers: &HeaderMap) -> Option<String> {
        self.token_entry(headers)
            .map(|entry| entry.device.id.clone())
    }

    fn presented_entry(&self, headers: &HeaderMap) -> Option<Arc<Entry>> {
        let snapshot = self.entries.read().clone();
        for value in headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
        {
            for pair in value.split(';') {
                let Some((name, value)) = pair.trim().split_once('=') else {
                    continue;
                };
                if name != self.cookie_name && name != self.host_cookie_name {
                    continue;
                }
                let mut parts = value.split('.');
                let (Some("v2"), Some(id), Some(secret), None) =
                    (parts.next(), parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let hash = Sha256::digest(secret.as_bytes());
                let entry = snapshot.get(id);
                let target =
                    entry.map_or(&[0; 32][..], |entry| entry.device.secret_hash.as_slice());
                let matches = constant_time_eq(&hash, target);
                if let Some(entry) = entry
                    && matches
                    && entry.device.kind == DeviceKind::Browser
                    && !entry.closed.is_cancelled()
                {
                    if expired(&entry.device, self.now()) {
                        entry.closed.cancel();
                        continue;
                    }
                    return Some(entry.clone());
                }
            }
        }
        None
    }

    fn schedule_expiry(entry: Arc<Entry>, now: u64) {
        if entry.expiry_scheduled.swap(true, Ordering::AcqRel) {
            return;
        }
        let remaining = entry
            .device
            .created_at
            .saturating_add(SESSION_TTL)
            .saturating_sub(now);
        tokio::spawn(async move {
            tokio::select! {
                () = entry.closed.cancelled() => {},
                () = tokio::time::sleep(Duration::from_secs(remaining)) => entry.closed.cancel(),
            }
        });
    }

    fn touch(&self, entry: Arc<Entry>, now: u64) {
        let previous = entry.persisted.load(Ordering::Relaxed);
        if now.saturating_sub(previous) < 900
            || entry
                .persisted
                .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        let application = self.application.clone();
        tokio::spawn(async move {
            if application
                .touch_device(entry.device.id.clone(), now)
                .await
                .is_err()
            {
                let _ = entry.persisted.compare_exchange(
                    now,
                    previous,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
            }
        });
    }

    pub(in crate::gateway::http) fn get(&self, id: &str) -> Option<PairedDevice> {
        self.entries.read().get(id).map(|entry| {
            let mut device = entry.device.clone();
            device.last_seen_at = entry.seen.load(Ordering::Relaxed);
            device
        })
    }

    pub(in crate::gateway::http) fn list(&self) -> Vec<PairedDevice> {
        let now = self.now();
        let mut devices: Vec<_> = self
            .entries
            .read()
            .values()
            .filter(|entry| !expired(&entry.device, now))
            .map(|entry| {
                let mut device = entry.device.clone();
                device.last_seen_at = entry.seen.load(Ordering::Relaxed);
                device
            })
            .collect();
        devices.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        devices
    }

    pub(in crate::gateway::http) async fn revoke(
        &self,
        id: Option<String>,
    ) -> Result<(), HttpError> {
        let _change = self.changes.lock().await;
        self.application
            .revoke_devices(id.clone(), self.now())
            .await?;
        let mut entries = self.entries.write();
        Arc::make_mut(&mut entries).retain(|key, entry| {
            if id.as_ref().is_none_or(|id| key == id) {
                entry.closed.cancel();
                false
            } else {
                true
            }
        });
        Ok(())
    }
}
