//! Contract validation before backend choice or native dispatch.
use super::{HttpError, HttpState, error};
use serde_json::{Value, json};
pub(super) fn validate(
    state: &HttpState,
    frame: &mut Value,
    op: &str,
    session: &str,
) -> Result<(), HttpError> {
    if session.is_empty()
        || session.len() > 128
        || !session
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(error(400, "invalid_session"));
    }
    validate_op(op)?;
    super::assets::validate(op, &frame["args"])?;
    if op == "tab.open" {
        mount_loopback(state, frame, session)?;
        let raw = frame["args"]["url"].as_str().unwrap_or("").to_owned();
        let content = url::Url::parse(&raw).ok().filter(|u| {
            u.host_str() == Some("127.0.0.1")
                && super::super::content::port(state).is_some_and(|port| u.port() == Some(port))
                && u.scheme() == "http"
                && u.username().is_empty()
                && u.password().is_none()
                && (u.path().starts_with("/__o/")
                    || super::super::content::preview::owner_id(state, session, &raw).is_some())
        });
        let url = match content {
            Some(url) => url,
            None => butler_runtime::browser::public_url(&raw)
                .map_err(|_| error(400, "navigation_denied"))?,
        };
        if let Some(origin) = super::signed_in::content_origin(state) {
            frame["args"]["policy"] =
                butler_runtime::browser::navigation_policy(&origin, url.as_str());
        }
        if let Some(id) = super::super::content::preview::owner_id(state, session, &raw) {
            frame["args"]["preview_id"] = json!(id);
        }
        if state
            .background_commands
            .owned(session, frame["args"]["preview_id"].as_str().unwrap_or(""))
        {
            frame["args"]["policy"]["preview"] = json!(true);
        }
    }
    if op == "tab.act"
        && frame["args"]["steps"]
            .as_array()
            .is_none_or(|s| s.is_empty() || s.len() > 10)
    {
        return Err(error(400, "invalid_steps"));
    }
    Ok(())
}
/// The conversation's explicit open of a local server: an `http` loopback URL
/// on a port other than Butler's own opens through the content
/// proxy, at the same path and query.
fn mount_loopback(state: &HttpState, frame: &mut Value, session: &str) -> Result<(), HttpError> {
    let Some(url) = frame["args"]["url"]
        .as_str()
        .and_then(|raw| url::Url::parse(raw).ok())
    else {
        return Ok(());
    };
    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    let content = super::super::content::port(state);
    let Some(port) = url
        .port_or_known_default()
        .filter(|port| Some(*port) != state.security.port() && Some(*port) != content)
    else {
        return Ok(());
    };
    if url.scheme() != "http" || !loopback || !url.username().is_empty() || url.password().is_some()
    {
        return Ok(());
    }
    let content = content.ok_or_else(|| error(400, "no_browser"))?;
    let id = state
        .background_commands
        .mount(session, port)
        .map_err(|reason| error(400, reason))?;
    let origin = format!("http://127.0.0.1:{content}");
    let mounted = super::super::content::preview::url(state, &origin, &id)?;
    frame["args"]["url"] = json!(format!(
        "{mounted}{}",
        &url[url::Position::BeforePath..url::Position::AfterQuery]
    ));
    frame["args"]["preview_id"] = json!(id);
    Ok(())
}
fn validate_op(op: &str) -> Result<(), HttpError> {
    if !matches!(
        op,
        "tab.open"
            | "tab.observe"
            | "tab.read"
            | "tab.selection"
            | "tab.devtools"
            | "tab.zoom"
            | "tab.screenshot"
            | "tab.image_collect"
            | "tab.prepare"
            | "tab.act"
            | "tab.dialog"
            | "tab.close"
            | "tabs.list"
            | "assets.lookup"
            | "images.resolve"
            | "images.store"
            | "images.usage"
            | "tab.wait"
            | "tab.waiting"
            | "tab.cancel"
            | "owner.closed"
            | "signin.lookup"
            | "signin.fill"
            | "signin.grant"
            | "pay.allow_site"
            | "pay.inspect"
            | "pay.lookup"
            | "pay.fill"
            | "autofill.fill"
    ) {
        return Err(error(400, "invalid_browser_op"));
    }
    Ok(())
}
