//! Connection addresses shared by Settings → Security and the remote CLI.
use super::super::{HttpState, listeners::RemoteSnapshot};
use axum::http::uri::Authority;
use std::net::IpAddr;

const MAX_PAIR_ADDRESSES: usize = 4;

pub(super) fn connection_urls(remote: &RemoteSnapshot, port: u16) -> Vec<String> {
    let mut urls: Vec<_> = remote
        .lan_authorities
        .iter()
        .map(|authority| format!("http://{authority}"))
        .collect();
    for host in &remote.exposure.allowed_hosts {
        let Ok(authority) = host.parse::<Authority>() else {
            continue;
        };
        let name = authority.host().trim_end_matches('.');
        let local = name.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
            || !name.contains('.')
            || [".localhost", ".local", ".lan", ".home.arpa"]
                .iter()
                .any(|suffix| name.ends_with(suffix));
        if local && !remote.exposure.remote_access_enabled {
            continue;
        }
        let url = if local {
            format!(
                "http://{}:{}",
                authority.host(),
                authority.port_u16().unwrap_or(port)
            )
        } else {
            format!("https://{}", authority.host())
        };
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls.sort_by_key(|url| !url.starts_with("https://"));
    urls
}

pub(in crate::gateway::http) fn pair_addresses(state: &HttpState) -> Vec<String> {
    let mut addresses = state.security.port().map_or_else(Vec::new, |port| {
        connection_urls(&state.remote.snapshot(), port)
    });
    addresses.truncate(MAX_PAIR_ADDRESSES);
    addresses
}

pub(super) fn pair_link(
    addresses: &[String],
    code: &str,
    relay: Option<(String, String, Option<String>)>,
) -> Option<String> {
    if addresses.is_empty() && relay.is_none() {
        return None;
    }
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("v", "1");
    for address in addresses.iter().take(MAX_PAIR_ADDRESSES) {
        query.append_pair("a", address);
    }
    if let Some((key, id, cloud)) = relay {
        query.append_pair("k", &key);
        query.append_pair("t", &id);
        if let Some(cloud) = cloud {
            query.append_pair("u", &cloud);
        }
    }
    query.append_pair("c", code);
    Some(format!("butler://pair?{}", query.finish()))
}
