//! Whether this build may use Butler online services, and which server it talks to.

use std::path::Path;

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
