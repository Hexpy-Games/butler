use super::helpers::{admin, advance, browser, devices};
use butler_e2e::e2e::{HarnessError, gateway::Gateway, scenario::Setup};
use reqwest::Method;
use serde_json::{Value, json};

async fn pair(
    gw: &Gateway,
    client: &reqwest::Client,
    code: &str,
) -> Result<reqwest::Response, HarnessError> {
    Ok(client
        .post(format!("{}/devices/pair", gw.base))
        .json(&json!({"code": code, "device_name": "Test phone", "platform": "ios"}))
        .send()
        .await?)
}

#[tokio::test]
async fn invite_pairs_without_approval_until_uses_run_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("invite-uses")?
        .data_folder_token()
        .start()
        .await?;
    let app = admin(&s);
    let client = browser();
    let created = app
        .send(
            Method::POST,
            "/security/invites",
            Some(json!({"uses": 2, "days": 1})),
            &[],
        )
        .await?;
    assert_eq!(created.status, 200);
    let code = created.data()["code"].as_str().unwrap();
    assert!(code.len() == 12 && code.bytes().all(|byte| byte.is_ascii_digit()));
    assert_eq!(created.data()["uses_left"], 2);

    for remaining in [1, 0] {
        let response = pair(&s.gw, &client, code).await?;
        assert_eq!(response.status().as_u16(), 201);
        let body: Value = response.json().await?;
        assert!(
            body["data"]["device_token"]
                .as_str()
                .unwrap()
                .starts_with("bdt_")
        );
        let listed = app
            .send(Method::GET, "/security/invites", None, &[])
            .await?;
        assert_eq!(listed.status, 200);
        let invites = listed.data().as_array().unwrap();
        assert_eq!(invites.len(), remaining);
        if remaining == 1 {
            assert_eq!(invites[0]["uses_left"], 1);
            assert!(invites[0].get("code").is_none());
        }
    }
    let response = pair(&s.gw, &client, code).await?;
    assert_eq!(response.status().as_u16(), 401);
    assert_eq!(
        response.json::<Value>().await?["error"]["code"],
        "invalid_connection_code"
    );
    assert_eq!(devices(&app).await?.as_array().unwrap().len(), 2);
    s.finish().await
}

#[tokio::test]
async fn revoked_and_expired_invites_are_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("invite-refusal")?
        .data_folder_token()
        .start()
        .await?;
    let app = admin(&s);
    let client = browser();
    let created = s
        .agent
        .cli(&["remote", "invite", "--uses", "1", "--days", "1"])?;
    assert_eq!(created.code, Some(0));
    let code = created
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Invite code: "))
        .unwrap();
    let id = created
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Invite ID: "))
        .unwrap();
    let listed = s.agent.cli(&["remote", "invite", "--list"])?;
    assert!(listed.stdout.contains(id));
    assert_eq!(
        s.agent.cli(&["remote", "invite", "--revoke", id])?.code,
        Some(0)
    );
    assert_eq!(pair(&s.gw, &client, code).await?.status().as_u16(), 401);

    let expiring = app
        .send(
            Method::POST,
            "/security/invites",
            Some(json!({"days": 1})),
            &[],
        )
        .await?;
    assert_eq!(expiring.status, 200);
    for _ in 0..25 {
        advance(&app, 3600).await?;
    }
    let expired = pair(&s.gw, &client, expiring.data()["code"].as_str().unwrap()).await?;
    let wrong = pair(&s.gw, &client, "000000000000").await?;
    assert_eq!(expired.status().as_u16(), 401);
    assert_eq!(expired.text().await?, wrong.text().await?);
    let invalid = app
        .send(
            Method::POST,
            "/security/invites",
            Some(json!({"uses": 21})),
            &[],
        )
        .await?;
    assert_eq!(invalid.status, 400);
    assert_eq!(invalid.error_code(), Some("invalid_request"));
    assert!(devices(&app).await?.as_array().unwrap().is_empty());
    s.finish().await
}

#[tokio::test]
async fn pairing_link_lists_allowed_host_before_lan() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("invite-address-order")?
        .data_folder_token()
        .start()
        .await?;
    let app = admin(&s);
    let patched = app
        .send(
            Method::PATCH,
            "/settings",
            Some(json!({"security": {
                "remote_access_enabled": true,
                "allowed_hosts": ["butler.example.com"],
            }})),
            &[],
        )
        .await?;
    assert_eq!(patched.status, 200);
    let host = "https://butler.example.com";
    assert_eq!(app.view().await?["lan_urls"][0], host);
    let created = app
        .send(Method::POST, "/security/invites", Some(json!({})), &[])
        .await?;
    assert_eq!(created.status, 200);
    let link = url::Url::parse(created.data()["link"].as_str().unwrap()).unwrap();
    let addresses: Vec<_> = link
        .query_pairs()
        .filter(|(key, _)| key == "a")
        .map(|(_, address)| address.into_owned())
        .collect();
    assert_eq!(addresses[0], host);
    assert!(
        addresses[1..]
            .iter()
            .any(|address| address.starts_with("http://"))
    );
    assert!(addresses.len() <= 4);
    assert_eq!(json!(addresses), created.data()["addresses"]);
    s.finish().await
}

#[tokio::test]
async fn device_self_returns_current_addresses() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("invite-device-self")?
        .data_folder_token()
        .start()
        .await?;
    let app = admin(&s);
    let client = browser();
    let created = app
        .send(Method::POST, "/security/invites", Some(json!({})), &[])
        .await?;
    assert_eq!(created.status, 200);
    let paired = pair(&s.gw, &client, created.data()["code"].as_str().unwrap()).await?;
    assert_eq!(paired.status().as_u16(), 201);
    let paired: Value = paired.json().await?;
    let response = client
        .get(format!("{}/devices/self", s.gw.base))
        .bearer_auth(paired["data"]["device_token"].as_str().unwrap())
        .send()
        .await?;
    assert_eq!(response.status().as_u16(), 200);
    let current: Value = response.json().await?;
    assert_eq!(current["data"]["device_id"], paired["data"]["device_id"]);
    assert_eq!(current["data"]["addresses"], created.data()["addresses"]);
    let denied = app.send(Method::GET, "/devices/self", None, &[]).await?;
    assert_eq!(denied.status, 403);
    assert_eq!(denied.error_code(), Some("device_token_required"));
    s.finish().await
}
