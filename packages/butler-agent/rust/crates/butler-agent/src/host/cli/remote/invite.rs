use super::{Options, client::Client, pair::qr_text};
use crate::host::cli::error::CliError;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Invite {
    id: String,
    code: String,
    uses_left: u32,
    expires_at: i64,
    addresses: Vec<String>,
    link: Option<String>,
}

pub(super) async fn run(client: &Client, options: &Options) -> Result<(), CliError> {
    if let Some(id) = &options.revoke {
        client
            .request(Method::DELETE, &format!("/security/invites/{id}"), None)
            .await?;
    }
    if options.list || options.revoke.is_some() {
        let data = client
            .request(Method::GET, "/security/invites", None)
            .await?;
        println!(
            "{}",
            serde_json::to_string_pretty(&data).map_err(|_| CliError::failed(
                "remote_response_invalid",
                "Invalid invite response."
            ))?
        );
        return Ok(());
    }

    let body = json!({"uses": options.uses.unwrap_or(1), "days": options.days.unwrap_or(7)});
    let data = client
        .request(Method::POST, "/security/invites", Some(body))
        .await?;
    let invite: Invite = serde_json::from_value(data)
        .map_err(|_| CliError::failed("remote_response_invalid", "Invalid invite response."))?;
    let expires = chrono::DateTime::<chrono::Utc>::from_timestamp(invite.expires_at, 0)
        .ok_or_else(|| CliError::failed("remote_response_invalid", "Invalid invite response."))?;
    for address in invite.addresses {
        println!("Address: {address}");
    }
    if let Some(link) = invite.link {
        println!("\n{}", qr_text(&link)?);
        println!("Link: {link}");
    }
    println!("Invite code: {}", invite.code);
    println!("Invite ID: {}", invite.id);
    println!(
        "Uses: {} · Expires: {}",
        invite.uses_left,
        expires.to_rfc3339()
    );
    Ok(())
}
