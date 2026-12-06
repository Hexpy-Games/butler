//! Same-site HTTPS fetches with pinned DNS and bounded reads.
use super::{super::image_fetch, Icon};
use reqwest::{Url, header::HeaderValue};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(super) const ICON_LIMIT: usize = 100 * 1024;
const HEAD_LIMIT: usize = 512 * 1024;

pub(super) enum Fetched {
    Icon(Icon),
    /// The site answered without a usable icon.
    Missing,
    /// No answer at all, e.g. offline or a DNS failure.
    Unreachable,
}

/// One site's icon lookup, sent with the viewer's browser User-Agent.
struct Lookup<'a> {
    site: &'a str,
    user_agent: Option<&'a HeaderValue>,
    answered: AtomicBool,
}

pub(super) async fn fetch(site: &str, user_agent: Option<&HeaderValue>) -> Fetched {
    let lookup = Lookup {
        site,
        user_agent,
        answered: AtomicBool::new(false),
    };
    match tokio::time::timeout(Duration::from_millis(3500), lookup.icon()).await {
        Ok(Some(icon)) => Fetched::Icon(icon),
        _ if lookup.answered.load(Ordering::Relaxed) => Fetched::Missing,
        _ => Fetched::Unreachable,
    }
}

impl Lookup<'_> {
    async fn icon(&self) -> Option<Icon> {
        let root = Url::parse(&format!("https://{}/", self.site)).ok()?;
        #[cfg(feature = "e2e-fixtures")]
        let root = image_fetch::fixture_root().unwrap_or(root);
        if let Some((head, final_url)) = self.request(root.clone(), HEAD_LIMIT, true).await {
            for url in declared_icons(&head, &final_url) {
                if let Some(icon) = self.fetch_icon(url).await {
                    return Some(icon);
                }
            }
        }
        self.fetch_icon(root.join("/favicon.ico").ok()?).await
    }

    async fn fetch_icon(&self, url: Url) -> Option<Icon> {
        let (bytes, _) = self.request(url, ICON_LIMIT, false).await?;
        Icon::new(bytes)
    }

    async fn request(&self, url: Url, cap: usize, head: bool) -> Option<(Vec<u8>, Url)> {
        image_fetch::request(
            url,
            Some(self.site),
            self.user_agent,
            cap,
            head,
            "favicon",
            || {
                self.answered.store(true, Ordering::Relaxed);
            },
        )
        .await
    }
}

fn declared_icons(head: &[u8], base: &Url) -> Vec<Url> {
    // Parse attributes rather than trusting MIME declarations; sniff the downloaded raster.
    let Ok(links) = regex::Regex::new(r"(?is)<link\b[^>]*>") else {
        return vec![];
    };
    let Ok(attrs) = regex::Regex::new(r#"(?is)([\w-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
    else {
        return vec![];
    };
    let text = String::from_utf8_lossy(head);
    let mut icons = Vec::new();
    for link in links.find_iter(&text) {
        let mut values = std::collections::HashMap::new();
        for attr in attrs.captures_iter(link.as_str()) {
            if let Some(value) = attr.get(2).or_else(|| attr.get(3)).or_else(|| attr.get(4)) {
                values.insert(attr[1].to_ascii_lowercase(), value.as_str());
            }
        }
        let rel = values
            .get("rel")
            .copied()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !rel
            .split_whitespace()
            .any(|v| v == "icon" || v == "apple-touch-icon")
        {
            continue;
        }
        let Some(url) = values.get("href").and_then(|href| base.join(href).ok()) else {
            continue;
        };
        let preferred = values.get("type").is_some_and(|mime| {
            [
                "image/png",
                "image/x-icon",
                "image/vnd.microsoft.icon",
                "image/webp",
            ]
            .iter()
            .any(|accepted| mime.eq_ignore_ascii_case(accepted))
        }) || ["png", "ico", "webp"]
            .iter()
            .any(|ext| url.path().to_ascii_lowercase().ends_with(ext));
        let distance = values
            .get("sizes")
            .into_iter()
            .flat_map(|sizes| sizes.split_whitespace())
            .filter_map(|size| size.split_once('x')?.0.parse::<u32>().ok())
            .map(|size| {
                if size < 32 {
                    32 - size
                } else {
                    size.saturating_sub(64)
                }
            })
            .min()
            .unwrap_or(0);
        icons.push((!preferred, distance, url));
    }
    icons.sort_by_key(|(other, distance, _)| (*other, *distance));
    icons.into_iter().map(|(_, _, url)| url).collect()
}
