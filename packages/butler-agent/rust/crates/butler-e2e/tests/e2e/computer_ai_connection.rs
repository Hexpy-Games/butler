//! The main records computer sign-in and refuses to deploy into the remote home.
use super::computer_account::{Deployed, deployed};
use butler_e2e::e2e::HarnessError;
use reqwest::Method;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[tokio::test]
async fn computer_records_ai_connection_and_applies_its_default_model() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        Path::new("/usr/sbin/sshd").exists(),
        "Requires a local sshd"
    );
    let Deployed {
        s,
        remote,
        sshd,
        files,
        api,
        id,
        ..
    } = deployed("COMPUTER-AI-CONNECTION", &[]).await?;
    let added = api
        .send(
            Method::POST,
            "/computers",
            Some(json!({
                "name": "Home",
                "address": "127.0.0.1",
                "port": sshd.port,
                "key_file": s.sandbox.home.join("key"),
                "folder": remote.0.home,
            })),
            &[],
        )
        .await?;
    assert_eq!(added.status, 201, "{added:?}");
    let home_id = added.data()["computer"]["id"].as_str().unwrap();
    let refused = api
        .send(
            Method::POST,
            &format!("/computers/{home_id}/start"),
            None,
            &[],
        )
        .await?;
    assert_eq!(refused.status, 422, "{refused:?}");
    assert_eq!(refused.error_code(), Some("project_folder_unsafe"));
    assert!(
        remote
            .0
            .home
            .join(".butler-remote/current")
            .symlink_metadata()
            .is_err()
    );
    assert!(fs::read_dir(&remote.1)?.next().is_none());

    let ai_connected = |list: &Value| {
        list["computers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|computer| computer["id"] == id)
            .unwrap()["ai_connected"]
            .as_bool()
    };
    let list = api.send(Method::GET, "/computers", None, &[]).await?;
    assert_eq!(list.status, 200);
    assert_eq!(ai_connected(list.data()), Some(false));
    let key = uuid::Uuid::new_v4().to_string();
    let saved = api
        .send(
            Method::POST,
            "/credentials",
            Some(json!({
                "provider_id": "openai", "api_key": key,
            })),
            &[],
        )
        .await?;
    assert_eq!(saved.status, 201);
    let cid = saved.data()["credential"]["id"].as_str().unwrap();
    let sent = api
        .send(
            Method::PATCH,
            &format!("/computers/{id}"),
            Some(json!({"model_source":{"key":cid}})),
            &[],
        )
        .await?;
    assert_eq!(sent.status, 200);
    let list = api.send(Method::GET, "/computers", None, &[]).await?;
    assert_eq!(list.status, 200);
    assert_eq!(ai_connected(list.data()), Some(true));
    let computer = &sent.data()["computer"];
    assert_eq!(computer["model_state"], "ready");
    let catalog = api.send(Method::GET, "/model-catalog", None, &[]).await?;
    assert_eq!(catalog.status, 200);
    let routine_model = catalog.data()["default_model_ref"].as_str().unwrap();
    assert_eq!(computer["applied_model"], routine_model);

    for model_id in ["gpt-5.5", "gpt-5.4"] {
        let registered = api.send(
            Method::POST,
            "/model-catalog/registered-models",
            Some(json!({"provider_id":"openai","model_id":model_id,"auth_type":"api_key","credential_id":cid})),
            &[],
        ).await?;
        assert_eq!(registered.status, 201, "{registered:?}");
    }
    let path = format!("/computers/{id}");
    let sent = api
        .send(
            Method::PATCH,
            &path,
            Some(json!({"model_source":{"key":cid}})),
            &[],
        )
        .await?;
    assert_eq!(sent.status, 200, "{sent:?}");
    assert_eq!(sent.data()["computer"]["model_state"], "ready");

    let second = "openai/gpt-5.4";
    let applied = api
        .send(
            Method::PATCH,
            &path,
            Some(json!({"default_model":second})),
            &[],
        )
        .await?;
    assert_eq!(applied.status, 200, "{applied:?}");
    let config: Value =
        serde_json::from_slice(&fs::read(remote.0.data.join("butler.config.json"))?)?;
    assert_eq!(config["system"]["defaultModel"], second);
    assert_eq!(applied.data()["computer"]["default_model"], second);
    assert_eq!(applied.data()["computer"]["applied_model"], second);

    let unavailable = api
        .send(
            Method::PATCH,
            &path,
            Some(json!({"default_model":"openai/absent"})),
            &[],
        )
        .await?;
    assert_eq!(unavailable.status, 400, "{unavailable:?}");
    assert_eq!(unavailable.error_code(), Some("computer_model_unavailable"));
    drop((remote, sshd, files));
    s.finish().await
}
