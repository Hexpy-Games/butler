pub(crate) use super::error::WebAccessError;
use butler_log::http::RedirectPolicy as Policy;
use parking_lot::Mutex;
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use butler_log::http::Client;
use reqwest::Url;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{providers, spool::TemporarySpool};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const SEARCH_ENDPOINT: &str = "https://html.duckduckgo.com/html/";

mod fetch;
mod registry;
pub use registry::address_key;
mod session;

use crate::web_access::WebAccessCode;
pub(crate) use fetch::{DirectPageRoute, PageRoute};
pub use registry::{LivePage, SearchResultRef};
pub(crate) use registry::{page_key, tab_key};

/// Page reader modes. `browser` (the default) reads in Butler's browser: the
/// App, its hidden host, else the headless browser; `lightweight` fetches.
pub(crate) const READER_BACKENDS: [&str; 6] = butler_core::configuration::WEB_READER_BACKENDS;

#[derive(Clone)]
pub struct WebAccess {
    inner: Arc<WebAccessInner>,
}

struct WebAccessInner {
    data_root: PathBuf,
    client: Client,
    /// `web_read` page fetches: behind the browser egress guard.
    page_client: Client,
    fixtures: crate::browser::LoopbackFixtures,
    search_endpoint: Url,
    configuration: Option<Arc<butler_models::models::ModelConfiguration>>,
    prompt: Option<Arc<dyn butler_models::models::ProviderPromptPort>>,
    metrics: Arc<crate::operations::WebSearchMetrics>,
    /// Search-test commands run searches without the prompt planner.
    planning_disabled: bool,
    page_route: Arc<dyn PageRoute>,
}

#[derive(Clone)]
pub struct WebSession {
    pub(super) usage_attribution: Option<butler_turn::btcc::UsageAttribution>,
    pub(super) access: WebAccess,
    state: Arc<Mutex<WebSessionState>>,
    planning_gate: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct WebSessionState {
    first_search_consumed: bool,
    original_request: String,
    page_cache: HashMap<String, TemporarySpool>,
    observation_cache: HashMap<String, Value>,
    registry: registry::Registry,
}

impl WebAccess {
    pub fn new(
        data_root: PathBuf,
        configuration: Arc<butler_models::models::ModelConfiguration>,
        prompt: Arc<dyn butler_models::models::ProviderPromptPort>,
        metrics: Arc<crate::operations::WebSearchMetrics>,
    ) -> Result<Self, WebAccessError> {
        Self::configured(
            data_root,
            SEARCH_ENDPOINT,
            Some(configuration),
            Some(prompt),
            metrics,
            false,
            (
                Arc::new(DirectPageRoute),
                crate::browser::LoopbackFixtures::none(),
            ),
        )
    }

    /// Reader and search-status commands need no Models provider or runtime.
    pub fn new_reader(
        data_root: PathBuf,
        metrics: Arc<crate::operations::WebSearchMetrics>,
    ) -> Result<Self, WebAccessError> {
        Self::configured(
            data_root,
            SEARCH_ENDPOINT,
            None,
            None,
            metrics,
            false,
            (
                Arc::new(DirectPageRoute),
                crate::browser::LoopbackFixtures::none(),
            ),
        )
    }

    /// Search-test commands compose provider auth without a prompt planner.
    pub fn new_search(
        data_root: PathBuf,
        configuration: Arc<butler_models::models::ModelConfiguration>,
        metrics: Arc<crate::operations::WebSearchMetrics>,
    ) -> Result<Self, WebAccessError> {
        Self::configured(
            data_root,
            SEARCH_ENDPOINT,
            Some(configuration),
            None,
            metrics,
            true,
            (
                Arc::new(DirectPageRoute),
                crate::browser::LoopbackFixtures::none(),
            ),
        )
    }

    pub(crate) fn configured(
        data_root: PathBuf,
        endpoint: &str,
        configuration: Option<Arc<butler_models::models::ModelConfiguration>>,
        prompt: Option<Arc<dyn butler_models::models::ProviderPromptPort>>,
        metrics: Arc<crate::operations::WebSearchMetrics>,
        planning_disabled: bool,
        (page_route, fixtures): (Arc<dyn PageRoute>, crate::browser::LoopbackFixtures),
    ) -> Result<Self, WebAccessError> {
        let search_endpoint = Url::parse(endpoint).map_err(|source| {
            WebAccessError::new(
                WebAccessCode::WebAccessConfigurationInvalid,
                "Search endpoint is invalid.",
            )
            .with_source(source)
        })?;
        let client = butler_log::http::external(butler_log::http::Purpose::new("web_search"))
            .redirect(Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    return attempt.error("too many redirects");
                }
                if !attempt.url().username().is_empty() || attempt.url().password().is_some() {
                    return attempt.stop();
                }
                // A search answer can point anywhere, and following it would contact a site nobody chose.
                if attempt
                    .previous()
                    .first()
                    .is_some_and(|first| first.host_str() != attempt.url().host_str())
                {
                    return attempt.stop();
                }
                attempt.follow()
            }))
            .timeout(REQUEST_TIMEOUT)
            .user_agent("butler-native-web-access/0.1")
            .build()
            .map_err(|source| {
                WebAccessError::new(
                    WebAccessCode::WebAccessUnavailable,
                    "Public web client is unavailable.",
                )
                .with_source(source)
            })?;
        let page_client = crate::browser::guarded_client(
            butler_log::http::external(butler_log::http::Purpose::new("web_fetch"))
                .timeout(REQUEST_TIMEOUT)
                .user_agent("butler-native-web-access/0.1"),
            fixtures.clone(),
        )
        .build()
        .map_err(|source| {
            WebAccessError::new(
                WebAccessCode::WebAccessUnavailable,
                "Public web client is unavailable.",
            )
            .with_source(source)
        })?;
        Ok(Self {
            inner: Arc::new(WebAccessInner {
                data_root,
                client,
                page_client,
                fixtures,
                search_endpoint,
                configuration,
                prompt,
                metrics,
                planning_disabled,
                page_route,
            }),
        })
    }

    pub fn session_for_turn(&self, original_request: String) -> WebSession {
        WebSession {
            usage_attribution: None,
            access: self.clone(),
            state: Arc::new(Mutex::new(WebSessionState {
                original_request,
                ..WebSessionState::default()
            })),
            planning_gate: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub(super) fn config(&self) -> Result<Value, WebAccessError> {
        butler_core::configuration::read_json_object(
            &self.inner.data_root.join("butler.config.json"),
        )
        .map_err(|source| {
            WebAccessError::new(
                WebAccessCode::WebAccessConfigurationInvalid,
                "Butler web configuration could not be read.",
            )
            .with_source(source)
        })
    }

    pub(super) fn private_environment(&self) -> Result<HashMap<String, String>, WebAccessError> {
        butler_core::configuration::read_private_environment(&self.inner.data_root.join(".env"))
            .map_err(|_| {
                WebAccessError::new(
                    WebAccessCode::WebAccessConfigurationInvalid,
                    "Private web settings could not be read.",
                )
            })
    }

    pub(super) fn environment_value(&self, name: &str) -> Result<Option<String>, WebAccessError> {
        if let Some(value) = nonempty_env(name) {
            return Ok(Some(value));
        }
        Ok(self
            .private_environment()?
            .get(name)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()))
    }

    pub(super) fn fresh_default_model(&self) -> Result<String, WebAccessError> {
        if let Some(configuration) = self.configuration() {
            return Ok(configuration.fresh_default_model());
        }
        let catalog = butler_models::models::ModelCatalog::new().map_err(|error| {
            WebAccessError::new(
                super::WebAccessCode::WebSearchProviderModelMissing,
                error.to_string(),
            )
        })?;
        Ok(catalog
            .default_preset(&serde_json::Value::Null, &serde_json::Value::Null)
            .model)
    }

    pub(super) fn configuration(&self) -> Option<&Arc<butler_models::models::ModelConfiguration>> {
        self.inner.configuration.as_ref()
    }

    pub(super) fn prompt(&self) -> Option<&Arc<dyn butler_models::models::ProviderPromptPort>> {
        self.inner.prompt.as_ref()
    }

    pub(super) fn metrics(&self) -> &crate::operations::WebSearchMetrics {
        self.inner.metrics.as_ref()
    }

    pub(super) fn planning_disabled(&self) -> bool {
        self.inner.planning_disabled
    }

    /// Whether `web_read` may fetch `url` (the browser egress guard).
    pub(super) fn page_permitted(&self, url: &Url) -> bool {
        crate::browser::fetch_permitted(url, &self.inner.fixtures)
    }

    pub(super) fn client(&self) -> &Client {
        &self.inner.client
    }

    pub(super) fn data_root(&self) -> &std::path::Path {
        &self.inner.data_root
    }

    pub(super) fn configured_provider(&self) -> Result<String, WebAccessError> {
        if let Some(value) = self.environment_value("BUTLER_WEB_SEARCH_PROVIDER")? {
            return Ok(value);
        }
        let config = self.config()?;
        Ok(config["webSearch"]["provider"]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("duckduckgo-html")
            .to_owned())
    }

    pub(super) fn configured_reader(
        &self,
        explicit: Option<&str>,
    ) -> Result<String, WebAccessError> {
        use butler_core::configuration::{normalize_web_reader, web_reader_backend};
        if let Some(value) = explicit {
            return Ok(normalize_web_reader(value).into());
        }
        if let Some(value) = self.environment_value("BUTLER_WEB_READER_BACKEND")? {
            return Ok(normalize_web_reader(&value).into());
        }
        let config = self.config()?;
        Ok(web_reader_backend(&config["webSearch"]).into())
    }

    pub fn search_status(&self) -> Result<Value, WebAccessError> {
        providers::status(self)
    }

    pub async fn search_test(
        &self,
        query: &str,
        cancellation: &CancellationToken,
    ) -> Result<Value, WebAccessError> {
        providers::test_search(self, query, cancellation).await
    }

    pub(super) fn search_url(&self, query: &str) -> Url {
        let mut url = self.inner.search_endpoint.clone();
        url.query_pairs_mut().append_pair("q", query);
        url
    }
}

fn nonempty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}
