//! Whether this build may use Butler online services, and which server it talks to.

use std::path::Path;

use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;

use crate::host::build_info::dev_build;

/// Flip to true in the release that launches online services.
const ONLINE_SERVICES: bool = false;

pub(crate) const DEFAULT_API_URL: &str = "https://api.butler.hexpy.games";
pub(crate) const DEV_API_URL: &str = "https://butler-cloud-api-dev.hexpy-dev.workers.dev";

/// The owner's access token pair for the locked dev server; its presence also turns
/// online services on in a dev build that has no `butlerAccountEnabled` setting.
pub(crate) const DEV_ACCESS_FILE: &str = "auth/cloud-dev-access.json";

/// A shipped release build. Test-instrumented agents (`e2e-fixtures`, never shipped)
/// are treated like dev builds, so CI can run the online E2E on its release-shaped builds.
fn locked() -> bool {
    !dev_build() && !cfg!(feature = "e2e-fixtures")
}

/// A release build follows `ONLINE_SERVICES` only. A dev build follows the
/// `butlerAccountEnabled` setting, else is on only when the dev access file exists.
pub(crate) fn online_enabled(data_root: &Path, setting: Option<bool>) -> bool {
    if locked() {
        return ONLINE_SERVICES;
    }
    setting.unwrap_or_else(|| data_root.join(DEV_ACCESS_FILE).is_file())
}

/// The butler-cloud base URL. A shipped release build never honors `BUTLER_CLOUD_API_URL`.
pub(crate) fn cloud_api_url() -> String {
    std::env::var("BUTLER_CLOUD_API_URL")
        .ok()
        .filter(|_| !locked())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            if dev_build() {
                DEV_API_URL
            } else {
                DEFAULT_API_URL
            }
            .to_owned()
        })
        .trim_end_matches('/')
        .to_owned()
}

/// Cloudflare Access service-token headers from the dev access file, sent only to the dev server.
pub(crate) fn dev_access_headers(data_root: &Path, base_url: &str) -> HeaderMap {
    #[derive(Deserialize)]
    struct Access {
        client_id: String,
        client_secret: String,
    }
    let mut headers = HeaderMap::new();
    if base_url != DEV_API_URL {
        return headers;
    }
    let Some(access) = std::fs::read(data_root.join(DEV_ACCESS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Access>(&bytes).ok())
    else {
        return headers;
    };
    for (name, value) in [
        ("cf-access-client-id", access.client_id),
        ("cf-access-client-secret", access.client_secret),
    ] {
        if let Ok(mut value) = HeaderValue::from_str(&value) {
            value.set_sensitive(true);
            headers.insert(name, value);
        }
    }
    headers
}
