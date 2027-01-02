//! Linux (and other Unix systems but macOS): the freedesktop Secret Service
//! (GNOME Keyring, KWallet) over the D-Bus session bus, spoken in pure Rust.
//! Without a session bus or a Secret Service the store does not open
//! ([`SecretError::Unavailable`]).

use std::{cell::Cell, collections::HashMap, sync::Arc, time::Duration};

use zbus::{blocking::connection::Builder, zvariant::OwnedObjectPath};

use super::{SecretBackend, SecretError, SecretKey};

pub(super) const CHECKS_SIGNATURE: bool = false;

pub(super) const BACKEND: SecretBackend = SecretBackend::SecretService;

pub(super) fn open() -> Result<Arc<keyring_core::CredentialStore>, SecretError> {
    let store: Arc<keyring_core::CredentialStore> =
        zbus_secret_service_keyring_store::Store::new().map_err(SecretError::Unavailable)?;
    Ok(store)
}

/// Linux has no Developer ID: the system store is turned on by
/// configuration only.
pub(super) fn developer_id_signed() -> bool {
    false
}

const SERVICE: &str = "org.freedesktop.secrets";

pub(super) fn gnome_owns_collection() -> bool {
    use zbus::blocking::{connection::Builder, fdo::DBusProxy};
    let owner = || -> zbus::Result<_> {
        let connection = Builder::session()?
            .method_timeout(std::time::Duration::from_secs(3))
            .build()?;
        let bus = DBusProxy::new(&connection)?;
        let name = bus.get_name_owner(SERVICE.try_into()?)?;
        Ok(bus.get_connection_unix_process_id(name.into())?)
    };
    owner().is_ok_and(|pid| {
        // Unlike exe, comm is readable for non-dumpable daemons and keeps 15 characters.
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .is_ok_and(|name| name.trim() == "gnome-keyring-d")
    })
}

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

struct QuietGuard;

impl Drop for QuietGuard {
    fn drop(&mut self) {
        QUIET.set(false);
    }
}

pub(super) fn check_quiet_item(key: &SecretKey) -> Result<(), SecretError> {
    if !QUIET.get() {
        return Ok(());
    }
    // The keyring crate tries to unlock matching items before using them.
    let search = || -> zbus::Result<bool> {
        let connection = Builder::session()?
            .method_timeout(Duration::from_secs(3))
            .build()?;
        let attributes = HashMap::from([
            ("service", key.service.as_str()),
            ("username", key.account.as_str()),
        ]);
        let reply = connection.call_method(
            Some(SERVICE),
            "/org/freedesktop/secrets",
            Some("org.freedesktop.Secret.Service"),
            "SearchItems",
            &(attributes,),
        )?;
        let (_, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            reply.body().deserialize()?;
        Ok(locked.is_empty())
    };
    if !search().unwrap_or(false) {
        return Err(SecretError::AccessDenied(
            keyring_core::Error::NoStorageAccess(Box::new(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Secret Service could not confirm the item is unlocked",
            ))),
        ));
    }
    Ok(())
}

pub(super) fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> {
    use std::io::ErrorKind;
    use zbus::Error;

    let f = || {
        QUIET.set(true);
        let _guard = QuietGuard;
        f()
    };

    let connection = match Builder::session()
        .and_then(|builder| builder.method_timeout(Duration::from_secs(3)).build())
    {
        Ok(connection) => connection,
        Err(Error::InputOutput(error))
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            return Some(f());
        }
        Err(_) => return None,
    };
    let alias = connection.call_method(
        Some(SERVICE),
        "/org/freedesktop/secrets",
        Some("org.freedesktop.Secret.Service"),
        "ReadAlias",
        &("default",),
    );
    let path: OwnedObjectPath = match alias {
        Ok(reply) => reply.body().deserialize().ok()?,
        Err(Error::MethodError(name, _, _))
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
            return Some(f());
        }
        Err(_) => return None,
    };
    if path.as_str() == "/" {
        return None;
    }
    let reply = connection
        .call_method(
            Some(SERVICE),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.Secret.Collection", "Locked"),
        )
        .ok()?;
    let locked: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    (!bool::try_from(locked).ok()?).then(f)
}
