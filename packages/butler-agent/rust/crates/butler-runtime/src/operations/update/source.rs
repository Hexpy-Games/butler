//! Where an Agent archive may be fetched from.

pub(super) fn redirect_policy() -> butler_log::http::RedirectPolicy {
    butler_log::http::RedirectPolicy::custom(|attempt| {
        if redirect_allowed(attempt.previous(), attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// Whether a download may be redirected from the first URL of `previous` (or
/// this one) to `next`: to https; to plain http only within this machine,
/// and only when the download began on this machine; never more than five
/// times.
pub(super) fn redirect_allowed(previous: &[url::Url], next: &url::Url) -> bool {
    let loopback = |url: &url::Url| {
        url.host_str()
            .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1"))
    };
    if previous.len() >= 5 {
        return false;
    }
    match next.scheme() {
        "https" => true,
        "http" => loopback(next) && previous.first().is_none_or(loopback),
        _ => false,
    }
}

/// Whether `source` may be downloaded: a local file, `https`, or `http` to
/// this machine.
pub(super) fn secure_source(source: &str) -> bool {
    // Native absolute paths (including drive-letter paths) are files, even
    // when a URL parser interprets their prefix as a scheme.
    if std::path::Path::new(source).is_absolute() {
        return true;
    }
    let Ok(url) = url::Url::parse(source) else {
        // A plain path is a local file.
        return !source.contains("://");
    };
    match url.scheme() {
        "https" | "file" => true,
        "http" => url
            .host_str()
            .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")),
        _ => false,
    }
}
