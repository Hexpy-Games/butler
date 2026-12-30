use tokio_util::sync::CancellationToken;

use super::{UpdateError, manifest::read_manifest, manifest_client};

const DEFAULT_SOURCE: &str =
    "https://github.com/Hexpy-Games/butler/releases/download/model-catalog/model-catalog-1.json";

pub struct ModelCatalogSource {
    client: butler_log::http::Client,
    url: String,
}

impl ModelCatalogSource {
    pub fn from_environment() -> Result<Option<Self>, UpdateError> {
        let url = std::env::var("BUTLER_MODEL_CATALOG_URL").unwrap_or_default();
        let url = match url.trim() {
            "off" => return Ok(None),
            "" => DEFAULT_SOURCE.to_owned(),
            url => url.to_owned(),
        };
        Ok(Some(Self {
            client: manifest_client()?,
            url,
        }))
    }

    pub async fn fetch(&self, stop: &CancellationToken) -> Result<Vec<u8>, UpdateError> {
        read_manifest(&self.client, stop, &self.url).await
    }
}
