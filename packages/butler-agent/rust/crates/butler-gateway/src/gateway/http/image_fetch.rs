//! Guarded outbound requests and sandboxed responses for browser images.
use super::favicons::policy;
use axum::{body::Body, http::StatusCode, response::Response};
use butler_log::http::RedirectPolicy as Policy;
use butler_runtime::browser::site_of_host;
use reqwest::{
    Response as Upstream, Url,
    header::{self, ACCEPT, HeaderValue, USER_AGENT},
};
use std::time::Duration;

#[cfg(feature = "e2e-fixtures")]
#[path = "favicons/fetch/fixtures.rs"]
mod fixtures;
#[cfg(feature = "e2e-fixtures")]
pub(super) fn fixture_root() -> Option<Url> {
    fixtures::root()
}

pub(super) async fn request(
    mut url: Url,
    site: Option<&str>,
    user_agent: Option<&HeaderValue>,
    cap: usize,
    head: bool,
    purpose: &'static str,
    answered: impl Fn(),
) -> Option<(Vec<u8>, Url)> {
    let accept = if head {
        "text/html,application/xhtml+xml,*/*;q=0.8"
    } else {
        "image/*"
    };
    for hop in 0..=3 {
        let addresses = addresses(&url, site).await?;
        let host = url.host_str()?.to_owned();
        // Native trust-store loading may read files; keep it off Tokio workers.
        let client = tokio::task::spawn_blocking(move || {
            butler_log::http::external(butler_log::http::Purpose::new(purpose))
                .no_proxy()
                .redirect(Policy::none())
                .connect_timeout(Duration::from_secs(2))
                .resolve_to_addrs(&host, &addresses)
                .build()
        })
        .await
        .ok()?
        .ok()?;
        let mut request = client.get(url.clone()).header(ACCEPT, accept);
        if let Some(user_agent) = user_agent {
            request = request.header(USER_AGENT, user_agent.clone());
        }
        let response = request.send().await.ok()?;
        answered();
        if response.status().is_redirection() {
            if hop == 3 {
                return None;
            }
            url = url
                .join(response.headers().get("location")?.to_str().ok()?)
                .ok()?;
            continue;
        }
        if !response.status().is_success() {
            return None;
        }
        let bytes = read(response, cap, head).await?;
        if !head {
            policy::raster(&bytes)?;
        }
        return Some((bytes, url));
    }
    None
}

async fn addresses(url: &Url, site: Option<&str>) -> Option<Vec<std::net::SocketAddr>> {
    #[cfg(feature = "e2e-fixtures")]
    if let Some(addresses) = fixtures::addresses(url) {
        return Some(addresses);
    }
    let host = url.host_str()?;
    // Favicon requests stay on the original site. Preview images may use a CDN.
    if url.scheme() != "https"
        || site.is_some_and(|site| site_of_host(host) != site_of_host(site))
        || !policy::valid_host(host)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return None;
    }
    let addresses: Vec<_> = tokio::net::lookup_host((host, 443)).await.ok()?.collect();
    if addresses.is_empty() || addresses.iter().any(|addr| !policy::public_ip(addr.ip())) {
        return None;
    }
    Some(addresses)
}

async fn read(mut response: Upstream, cap: usize, head: bool) -> Option<Vec<u8>> {
    if !head
        && response
            .content_length()
            .is_some_and(|size| size > cap as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if head {
            let search_start = bytes.len().saturating_sub(6);
            bytes.extend_from_slice(&chunk[..chunk.len().min(cap - bytes.len())]);
            if let Some(end) = bytes[search_start..]
                .windows(7)
                .position(|part| part.eq_ignore_ascii_case(b"</head>"))
            {
                bytes.truncate(search_start + end + 7);
                return Some(bytes);
            }
            if bytes.len() == cap {
                return Some(bytes);
            }
        } else {
            if bytes.len() + chunk.len() > cap {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    Some(bytes)
}

pub(super) fn response(image: Option<(Vec<u8>, &'static str)>) -> Response {
    let mut response = match image {
        Some((bytes, mime)) => {
            let mut response = Response::new(Body::from(bytes));
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            response
        }
        None => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NOT_FOUND;
            response
        }
    };
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}
