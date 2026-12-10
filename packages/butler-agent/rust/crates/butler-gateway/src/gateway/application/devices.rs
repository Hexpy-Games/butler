//! All credential writes use the App's single SQLite lane.
mod push;

use super::settings::persistence;
use super::{AppApplication, AppStorageError, app_error};
use crate::gateway::{
    ApplicationFuture, DeviceKind, DeviceOrigin, GatewayDevices, PairedDevice, PairingInvite,
};

impl GatewayDevices for AppApplication {
    fn load_tunnel(&self) -> ApplicationFuture<serde_json::Value> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(|db| Ok(persistence::read_json(db, "gateway.tunnel")?.unwrap_or_default()))
                .await
                .map_err(app_error)
        })
    }

    fn save_tunnel(&self, value: serde_json::Value) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        let now = self.dependencies.identity_clock.now_iso();
        Box::pin(async move {
            storage
                .execute(move |db| persistence::write_json(db, "gateway.tunnel", &value, &now))
                .await
                .map_err(app_error)
        })
    }

    fn save_invite(&self, invite: PairingInvite) -> ApplicationFuture<bool> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                db.execute(
                    "INSERT INTO pairing_invites(id,code_hash,uses_left,expires_at,created_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(code_hash) DO NOTHING",
                    rusqlite::params![invite.id, invite.code_hash.as_slice(), invite.uses_left, invite.expires_at, invite.created_at],
                ).map(|changed| changed == 1).map_err(AppStorageError::sqlite)
            }).await.map_err(app_error)
        })
    }

    fn redeem_invite(&self, code_hash: [u8; 32], now: u64) -> ApplicationFuture<bool> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                db.execute(
                    "UPDATE pairing_invites SET uses_left = uses_left - 1 WHERE code_hash = ?1 AND revoked_at IS NULL AND uses_left > 0 AND expires_at > ?2",
                    rusqlite::params![code_hash.as_slice(), now],
                ).map(|changed| changed == 1).map_err(AppStorageError::sqlite)
            }).await.map_err(app_error)
        })
    }

    fn list_invites(&self, now: u64) -> ApplicationFuture<Vec<PairingInvite>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                let mut query = db.prepare(
                    "SELECT id, code_hash, uses_left, expires_at, created_at FROM pairing_invites WHERE revoked_at IS NULL AND uses_left > 0 AND expires_at > ?1 ORDER BY created_at, id",
                ).map_err(AppStorageError::sqlite)?;
                let invites = query.query_map([now], |row| Ok(PairingInvite {
                    id: row.get(0)?,
                    code_hash: row.get(1)?,
                    uses_left: row.get(2)?,
                    expires_at: row.get(3)?,
                    created_at: row.get(4)?,
                })).map_err(AppStorageError::sqlite)?;
                invites.collect::<Result<Vec<_>, _>>().map_err(AppStorageError::sqlite)
            }).await.map_err(app_error)
        })
    }

    fn revoke_invites(&self, id: Option<String>, now: u64) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                if let Some(id) = id {
                    db.execute(
                        "UPDATE pairing_invites SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL",
                        rusqlite::params![now, id],
                    )
                } else {
                    db.execute(
                        "UPDATE pairing_invites SET revoked_at = ?1 WHERE revoked_at IS NULL AND uses_left > 0 AND expires_at > ?1",
                        [now],
                    )
                }.map_err(AppStorageError::sqlite)?;
                Ok(())
            }).await.map_err(app_error)
        })
    }

    fn load_devices(&self) -> ApplicationFuture<Vec<PairedDevice>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(|db| {
                let mut query = db.prepare("SELECT id,secret_hash,name,ip,created_at,last_seen_at,revoked_at,kind,noise_static,origin FROM paired_devices WHERE revoked_at IS NULL")
                    .map_err(AppStorageError::sqlite)?;
                let devices = query.query_map([], |row| Ok((PairedDevice {
                    id: row.get(0)?, secret_hash: row.get(1)?, name: row.get(2)?,
                    ip: row.get(3)?, created_at: row.get(4)?, last_seen_at: row.get(5)?,
                    revoked_at: row.get(6)?, kind: DeviceKind::Browser, origin: DeviceOrigin::Remote,
                    noise_static: row.get_ref(8)?.as_blob().ok().and_then(|blob| blob.try_into().ok()),
                }, row.get::<_, String>(7)?, row.get::<_, String>(9)?))).map_err(AppStorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>().map_err(AppStorageError::sqlite)?;
                Ok(devices.into_iter().filter_map(|(device, kind, origin)| {
                    Some(PairedDevice {
                        kind: DeviceKind::parse(&kind)?,
                        origin: DeviceOrigin::parse(&origin)?,
                        ..device
                    })
                }).collect())
            }).await.map_err(app_error)
        })
    }
    fn save_device(&self, device: PairedDevice) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                db.execute("INSERT INTO paired_devices(id,secret_hash,name,ip,created_at,last_seen_at,kind,noise_static,origin) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    rusqlite::params![device.id,device.secret_hash,device.name,device.ip,device.created_at,device.last_seen_at,device.kind.as_str(),device.noise_static.as_ref().map(<[u8; 32]>::as_slice),device.origin.as_str()])
                    .map_err(AppStorageError::sqlite)?;
                Ok(())
            }).await.map_err(app_error)
        })
    }
    fn set_device_push_token(
        &self,
        id: String,
        token: Option<String>,
        lang: Option<String>,
        kinds: Option<String>,
    ) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        let setup = self.dependencies.setup.clone();
        Box::pin(async move {
            let changed = storage.execute(move |db| {
                let cleared = if let Some(token) = &token {
                    db.execute("UPDATE paired_devices SET push_token=NULL, push_lang=NULL, push_kinds=NULL WHERE push_token=?1 AND id<>?2",
                        rusqlite::params![token,id]).map_err(AppStorageError::sqlite)?
                } else {
                    0
                };
                let updated = db.execute(
                    "UPDATE paired_devices SET push_token=?1, push_lang=?2, push_kinds=?3 WHERE id=?4 AND revoked_at IS NULL AND push_token IS NOT ?1",
                    rusqlite::params![token,lang,kinds,id]).map_err(AppStorageError::sqlite)?;
                if updated == 0 {
                    db.execute(
                        "UPDATE paired_devices SET push_lang=?1, push_kinds=?2 WHERE id=?3 AND revoked_at IS NULL AND (push_lang IS NOT ?1 OR push_kinds IS NOT ?2)",
                        rusqlite::params![lang,kinds,id]).map_err(AppStorageError::sqlite)?;
                }
                Ok(cleared + updated > 0)
            }).await.map_err(app_error)?;
            if changed {
                tokio::spawn(push::sync_tokens(storage, setup));
            }
            Ok(())
        })
    }
    fn revoke_devices(&self, id: Option<String>, now: u64) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        let setup = self.dependencies.setup.clone();
        Box::pin(async move {
            let changed = storage.execute(move |db| {
                let changed = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM paired_devices WHERE revoked_at IS NULL AND (?1 IS NULL OR id=?1) AND push_token IS NOT NULL)",
                    [&id], |row| row.get::<_, bool>(0),
                ).map_err(AppStorageError::sqlite)?;
                db.execute("UPDATE paired_devices SET revoked_at=?1, noise_static=NULL, push_token=NULL, push_lang=NULL, push_kinds=NULL WHERE revoked_at IS NULL AND (?2 IS NULL OR id=?2)",
                    rusqlite::params![now,id]).map_err(AppStorageError::sqlite)?;
                Ok(changed)
            }).await.map_err(app_error)?;
            if changed {
                tokio::spawn(push::sync_tokens(storage, setup));
            }
            Ok(())
        })
    }
    fn touch_device(&self, id: String, now: u64) -> ApplicationFuture<()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage.execute(move |db| {
                db.execute("UPDATE paired_devices SET last_seen_at=MAX(last_seen_at,?1) WHERE id=?2 AND revoked_at IS NULL",
                    rusqlite::params![now,id]).map_err(AppStorageError::sqlite)?;
                Ok(())
            }).await.map_err(app_error)
        })
    }
    fn butler_id(&self) -> ApplicationFuture<String> {
        let storage = self.storage.clone();
        let now = self.dependencies.identity_clock.now_iso();
        Box::pin(async move {
            storage
                .execute(move |db| {
                    if let Some(serde_json::Value::String(id)) =
                        persistence::read_json(db, "gateway.butler_id")?
                    {
                        return Ok(id);
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    persistence::write_json(
                        db,
                        "gateway.butler_id",
                        &serde_json::Value::String(id.clone()),
                        &now,
                    )?;
                    Ok(id)
                })
                .await
                .map_err(app_error)
        })
    }
}
