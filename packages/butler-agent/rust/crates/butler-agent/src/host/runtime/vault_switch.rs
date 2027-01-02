//! Copy legacy secrets once when Butler Vault is turned on.
use crate::host::plugins::Plugins;
use butler_models::models::{self, FileOverride, SecretStoreFacts, vault_uses_system_store};
use butler_platform::{
    data_paths,
    secrets::{SecretStore, SecretText, quietly, sealed_available},
    sqlite,
};
use butler_vault::vault::{
    DECLINED_MARKER, KeychainSlot, LegacyItem, MIGRATION_MARKER, SwitchReport, VaultError, shared,
};
use rusqlite::OpenFlags;
use std::{io, path::Path, sync::Arc};

/// Turns Butler Vault on for `data_root`: creates or unlocks it with the
/// keychain key, copies every legacy secret once and writes the marker,
/// then clears a stored decline. Blocking.
pub(crate) fn enable(
    data_root: &Path,
    plugins: &Plugins,
    password: Option<SecretText>,
) -> Result<SwitchReport, VaultError> {
    let vault = shared(data_root);
    let _ready = vault.finish_set_aside()?;
    let store = product_store(data_root);
    let slot = select_slot(data_root, store.as_ref())?;
    if slot.is_none() && password.is_none() {
        return Err(VaultError::NotSystemStore);
    }
    let db = open_database(data_root)?;
    switch(
        data_root,
        &db,
        slot,
        store.as_ref(),
        password,
        false,
        || legacy_items(data_root, plugins, &db),
    )
}

pub(crate) fn turn_on_quietly(
    data_root: &Path,
    plugins: &Plugins,
    at_start: bool,
) -> Result<bool, VaultError> {
    let vault = shared(data_root);
    let _ready = vault.finish_set_aside()?;
    if data_root.join(MIGRATION_MARKER).is_file()
        || models::sealed::is_enabled()
        || !data_root
            .join(data_paths::APP_DB)
            .try_exists()
            .map_err(VaultError::Io)?
    {
        return Ok(false);
    }
    let db = open_database(data_root)?;
    if !butler_gateway::gateway::onboarding_recorded(&db).map_err(VaultError::Io)? {
        return Ok(false);
    }
    if !at_start
        && !legacy_items(data_root, plugins, &db)
            .map_err(VaultError::Io)?
            .is_empty()
    {
        return Ok(false);
    }
    quietly(|| {
        let store = product_store(data_root);
        let Some(slot) = select_slot(data_root, store.as_ref())? else {
            return Ok(false);
        };
        switch(
            data_root,
            &db,
            Some(slot),
            store.as_ref(),
            None,
            true,
            || legacy_items(data_root, plugins, &db),
        )?;
        Ok(true)
    })
    .unwrap_or(Ok(false))
}

fn open_database(data_root: &Path) -> Result<sqlite::Connection, VaultError> {
    sqlite::open_with_flags(
        data_root.join(data_paths::APP_DB),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|error| VaultError::Io(io::Error::other(error)))
}

fn legacy_items(
    data_root: &Path,
    plugins: &Plugins,
    db: &sqlite::Connection,
) -> io::Result<Vec<LegacyItem>> {
    let mut items = models::vault_legacy_items(data_root)?;
    items.extend(butler_gateway::gateway::vault_legacy_items(data_root, db)?);
    items.extend(plugins.vault_legacy_items());
    Ok(items)
}

fn switch(
    data_root: &Path,
    db: &sqlite::Connection,
    slot: Option<(KeychainSlot, &'static str)>,
    store: Option<&SecretStore>,
    password: Option<SecretText>,
    strict: bool,
    items: impl FnOnce() -> io::Result<Vec<LegacyItem>>,
) -> Result<SwitchReport, VaultError> {
    let vault = shared(data_root);
    let report = if let Some((slot, unlock)) = slot {
        vault.switch(&slot, unlock, store, strict, items)?
    } else if let Some(password) = password {
        vault.switch_with_password(&password, store, || {
            butler_gateway::gateway::vault_legacy_items(data_root, db)
        })?
    } else {
        return Err(VaultError::NotSystemStore);
    };
    match std::fs::remove_file(data_root.join(DECLINED_MARKER)) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(VaultError::Io(error)),
    }
    Ok(report)
}

fn product_store(data_root: &Path) -> Option<SecretStore> {
    let facts = SecretStoreFacts::for_data_root(data_root);
    if facts.file_override == FileOverride::Honored {
        None
    } else {
        SecretStore::system().ok()
    }
}

fn select_slot(
    data_root: &Path,
    store: Option<&SecretStore>,
) -> Result<Option<(KeychainSlot, &'static str)>, VaultError> {
    let facts = SecretStoreFacts::for_data_root(data_root);
    if let Some(store) = store
        && vault_uses_system_store(data_root, facts)
    {
        Ok(Some((
            KeychainSlot::new(store.clone(), data_root)?,
            "keychain",
        )))
    } else if facts.file_override != FileOverride::Honored && sealed_available() {
        Ok(Some((KeychainSlot::sealed(data_root)?, "sealed")))
    } else {
        Ok(None)
    }
}

pub(crate) fn product_slot(
    data_root: &Path,
) -> Result<Option<(KeychainSlot, &'static str)>, VaultError> {
    select_slot(data_root, product_store(data_root).as_ref())
}

pub(crate) fn restore_vault(
    data_root: &Path,
    staged: &Path,
    recovery_secret: &[u8; 32],
    unlock: &str,
) -> Result<(), VaultError> {
    let (slot, unlock) = match unlock {
        "keychain" => (
            KeychainSlot::new(SecretStore::system().map_err(VaultError::Store)?, data_root)?,
            "keychain",
        ),
        "sealed" => (KeychainSlot::sealed(data_root)?, "sealed"),
        _ => return Err(VaultError::NotSystemStore),
    };
    butler_vault::vault::rekey_restored(staged, recovery_secret, &slot, &data_root.join("auth"))?;
    shared(data_root).write_marker(unlock, 0)
}

/// Turns on an eligible vault, then opens it without holding up startup for a prompt.
pub(crate) async fn open_at_start(data_root: &Path, plugins: Arc<Plugins>) {
    let root = data_root.to_owned();
    match tokio::task::spawn_blocking(move || {
        drop(shared(&root).finish_set_aside()?);
        turn_on_quietly(&root, &plugins, true)
    })
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => butler_core::diagnostic!("[vault] turn-on failed: {error}"),
        Err(error) => butler_core::diagnostic!("[vault] turn-on failed: {error}"),
    }
    let vault = shared(data_root);
    let opening = vault.clone();
    match tokio::task::spawn_blocking(move || {
        let result = opening.active();
        if result.is_err() && opening.unlock_kind() == Some("keychain") {
            opening.start_asking(|error| butler_core::diagnostic!("[vault] open failed: {error}"));
        }
        result
    })
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => butler_core::diagnostic!("[vault] open failed: {error}"),
        Err(error) => butler_core::diagnostic!("[vault] open failed: {error}"),
    }
}
