use super::{fill, host::admin};
use butler_e2e::e2e::{
    HarnessError,
    fake_servers::{ChatBehavior, FakeServer},
    fixtures,
    gateway::turn_state,
    scenario::{Fixture, Setup},
};
use butler_platform::secrets::{
    make_system_keychain_unavailable_for_test, restore_system_keychain_for_test, sealed_available,
};
use reqwest::Method;
use serde_json::json;
use std::{fs, time::Duration};

#[tokio::test]
async fn consent_turns_on_the_vault_and_a_missing_marker_preserves_its_key()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let setup = Setup::new("VAULT-CONSENT")?
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "");
    let data = setup.sandbox.data.clone();
    fill::link_keychains(&setup.sandbox.home)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let mut s = setup.start().await?;
    let vault = data.join("auth/vault.age");
    let marker = data.join("auth/vault-migration.json");
    assert!(!vault.exists());
    assert!(!marker.exists());

    s.patch_settings(
        json!({"onboarding":{"accepted_at":fixtures::FIXTURE_TIME}}),
        "consent",
    )
    .await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "protected");
    let saved =
        s.gw.post(
            "/model-catalog/provider-credentials",
            json!({
                "provider_id":"kimi", "auth_type":"api_key", "api_key":"sk-e2e-vault-consent-0001"
            }),
        )
        .await?;
    assert_eq!(saved.status, 201);
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["counts"]["api_key"], 1);
    let legacy = data.join("auth/credential-store.json");
    assert!(!legacy.exists() || !fs::read_to_string(legacy)?.contains("sk-e2e-vault-consent-0001"));

    fs::remove_file(marker)?;
    s.restart().await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "protected");
    assert_eq!(view.data()["counts"]["api_key"], 1);
    s.finish().await
}

#[tokio::test]
async fn a_locked_keychain_vault_opens_when_the_store_returns() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let chat = FakeServer::local_models(ChatBehavior::default()).await?;
    let setup = Setup::new("VAULT-KEYCHAIN-RETURN")?
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "")
        .env("BUTLER_KIMI_BASE_URL", format!("{}/v1", chat.base_url));
    let data = setup.sandbox.data.clone();
    fill::link_keychains(&setup.sandbox.home)?;
    fixtures::onboarding_complete(&data)?;
    fixtures::scheduler_ran_today(&data, fixtures::FIXTURE_TIME)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let mut s = setup.start().await?;
    let enabled = s.gw.post("/setup/butler-vault/enable", json!({})).await?;
    assert_eq!(enabled.data()["unlock"], "keychain");
    let saved =
        s.gw.post(
            "/model-catalog/provider-credentials",
            json!({
                "provider_id":"kimi", "auth_type":"api_key", "api_key":"sk-e2e-vault-retry-0001"
            }),
        )
        .await?;
    assert_eq!(saved.status, 201);

    make_system_keychain_unavailable_for_test(&s.sandbox.home)?;
    s.restart().await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.status, 200);
    assert_eq!(view.data()["state"], "locked");
    assert_eq!(view.data()["key_missing"], false);
    let refused = admin(&s)
        .send(Method::POST, "/setup/butler-vault/renew", None, &[])
        .await?;
    assert_eq!(refused.status, 409);
    assert_eq!(refused.error_code(), Some("vault_key_not_missing"));
    assert!(data.join("auth/vault-migration.json").is_file());
    assert!(data.join("auth/vault.age").is_file());
    assert!(!data.join("auth/vault-aside").exists());
    restore_system_keychain_for_test(&s.sandbox.home)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let view = s.gw.get("/setup/butler-vault").await?;
        if view.data()["state"] == "protected" {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the vault stayed locked"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let (_, turn) = s.turn("general", "Reply with one word.").await?;
    assert_eq!(turn_state(&turn), "delivered");
    s.finish().await
}

#[tokio::test]
async fn consent_with_an_existing_key_defers_the_switch_until_restart() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let setup = Setup::new("VAULT-CONSENT-EXISTING-KEY")?
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "");
    let data = setup.sandbox.data.clone();
    fill::link_keychains(&setup.sandbox.home)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let mut s = setup.start().await?;
    let saved =
        s.gw.post(
            "/model-catalog/provider-credentials",
            json!({
                "provider_id":"kimi", "auth_type":"api_key", "api_key":"sk-e2e-vault-existing-0001"
            }),
        )
        .await?;
    assert_eq!(saved.status, 201);

    s.patch_settings(
        json!({"onboarding":{"accepted_at":fixtures::FIXTURE_TIME}}),
        "consent",
    )
    .await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "off");
    s.restart().await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "protected");
    assert_eq!(view.data()["counts"]["api_key"], 1);
    s.finish().await
}

#[tokio::test]
async fn a_missing_system_store_leaves_the_legacy_signin_for_the_next_start()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(sealed_available(), "sealed unlock is unavailable");
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let setup = Setup::new("VAULT-MISSING-SYSTEM-STORE")?
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "");
    let data = setup.sandbox.data.clone();
    fill::link_keychains(&setup.sandbox.home)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let mut s = setup.start().await?;
    let client = admin(&s);
    let saved = client
        .send(
            Method::POST,
            "/security/signins",
            Some(json!({
                "origin":"https://login.fixture-shop.test", "username":"owner@fixture.test",
                "password":fill::CANARY
            })),
            &[],
        )
        .await?;
    assert_eq!(saved.status, 200);
    let mut cleanup = fill::Cleanup::new(&client);
    cleanup.track(saved.data()["id"].as_str().unwrap());
    s.patch_settings(
        json!({"onboarding":{"completed_at":fixtures::FIXTURE_TIME}}),
        "completion",
    )
    .await?;

    make_system_keychain_unavailable_for_test(&s.sandbox.home)?;
    s.restart().await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "off");
    assert!(!data.join("auth/vault.age").exists());
    restore_system_keychain_for_test(&s.sandbox.home)?;
    s.restart().await?;
    let view = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(view.data()["state"], "protected");
    assert_eq!(view.data()["counts"]["signin"], 1);
    drop(cleanup);
    s.finish().await
}
