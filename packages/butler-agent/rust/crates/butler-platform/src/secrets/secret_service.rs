//! Linux (and other Unix systems but macOS): the freedesktop Secret Service
//! (GNOME Keyring, KWallet) over the D-Bus session bus, spoken in pure Rust.
//! Without a session bus or a Secret Service the store does not open
//! ([`SecretError::Unavailable`]).

use std::sync::Arc;

use super::{SecretBackend, SecretError};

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

pub(super) fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> {
    use std::{io::ErrorKind, time::Duration};
    use zbus::{Error, blocking::connection::Builder, zvariant::OwnedObjectPath};

    const SERVICE: &str = "org.freedesktop.secrets";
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
