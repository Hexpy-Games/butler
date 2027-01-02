use super::{fill, host::admin};
use age::secrecy::ExposeSecret;
use butler_e2e::e2e::{
    HarnessError,
    fake_servers::{ChatBehavior, FakeServer, LOCAL_MODEL},
    fixtures,
    gateway::{Reply, turn_state},
    scenario::{Fixture, Scenario, Setup},
};
use butler_e2e::e2e::{
    ssh_shim,
    sshd::{TestSshd, user_ssh_config},
};
use butler_platform::{
    secrets::{
        SecretText, delete_system_secret_for_test, put_system_secret_for_test,
        take_system_secret_for_test,
    },
    sqlite,
};
use butler_vault::vault::keychain_key;
use reqwest::Method;
use rusqlite::OpenFlags;
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, process::Command, time::Duration};

async fn enabled_vault(setup: Setup, chat: &FakeServer) -> Result<Scenario, HarnessError> {
    let setup = setup
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "")
        .env("BUTLER_KIMI_BASE_URL", format!("{}/v1", chat.base_url))
        .clock_after_daily_jobs(fixtures::FIXTURE_TIME)?;
    let data = setup.sandbox.data.clone();
    let home = setup.sandbox.home.clone();
    fill::link_keychains(&home)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let s = setup.start().await?;
    let slot = keychain_key(&data).unwrap();
    let runner = std::env::current_exe()?;
    let key = SecretText::new(
        age::x25519::Identity::generate()
            .to_string()
            .expose_secret()
            .to_owned(),
    );
    put_system_secret_for_test(&home, &slot, &key, &[&runner, &s.agent.launch.binary])?;
    let saved =
        s.gw.post(
            "/model-catalog/provider-credentials",
            json!({"provider_id":"kimi","auth_type":"api_key","api_key":"sk-e2e-vault-legacy"}),
        )
        .await?;
    assert_eq!(saved.status, 201);
    let enabled = s.gw.post("/setup/butler-vault/enable", json!({})).await?;
    assert_eq!(enabled.data()["state"], "protected");

    Ok(s)
}

async fn assert_vault_key_missing(s: &Scenario) -> Result<Reply, HarnessError> {
    let locked = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(locked.data()["state"], "locked");
    assert_eq!(locked.data()["key_missing"], true);
    Ok(locked)
}

#[tokio::test]
async fn a_lost_vault_key_can_be_renewed_even_after_the_old_key_returns() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let chat = FakeServer::local_models(ChatBehavior::default()).await?;
    let mut s = enabled_vault(Setup::new("VA-T7")?, &chat).await?;
    let data = s.sandbox.data.clone();
    let home = s.sandbox.home.clone();
    let slot = keychain_key(&data).unwrap();
    let files = ["vault-migration.json", "vault.age", "vault.age.prev"];
    let original = files.map(|name| fs::read(data.join("auth").join(name)));
    let old_key = take_system_secret_for_test(&home, &slot)?;
    s.restart().await?;
    let locked = assert_vault_key_missing(&s).await?;
    assert_eq!(locked.data()["can_renew"], true);
    let denied = s.gw.post("/setup/butler-vault/renew", json!({})).await?;
    assert_eq!(denied.status, 403);

    let runner = std::env::current_exe()?;
    put_system_secret_for_test(&home, &slot, &old_key, &[&runner, &s.agent.launch.binary])?;
    s.restart().await?;
    let reopened = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(reopened.data()["state"], "protected");
    let requests_before_turn = chat.seen().len();
    let (_, turn) = s.turn("general", "Which key do you use?").await?;
    assert_eq!(turn_state(&turn), "delivered");
    assert!(
        chat.seen()
            .iter()
            .skip(requests_before_turn)
            .any(|request| {
                request.path.ends_with("/chat/completions")
                    && request
                        .headers
                        .get("authorization")
                        .is_some_and(|header| header == "Bearer sk-e2e-vault-legacy")
            })
    );
    take_system_secret_for_test(&home, &slot)?;
    s.restart().await?;
    assert_vault_key_missing(&s).await?;
    let renewed = admin(&s)
        .send(Method::POST, "/setup/butler-vault/renew", None, &[])
        .await?;
    assert_eq!(renewed.data()["state"], "protected");
    let requests_before_turn = chat.seen().len();
    let (_, turn) = s.turn("general", "Which key do you use?").await?;
    assert_eq!(turn_state(&turn), "delivered");
    assert!(
        chat.seen()
            .iter()
            .skip(requests_before_turn)
            .any(|request| {
                request.path.ends_with("/chat/completions")
                    && request
                        .headers
                        .get("authorization")
                        .is_some_and(|header| header == "Bearer sk-e2e-vault-legacy")
            })
    );
    let aside = fs::read_dir(data.join("auth/vault-aside"))?
        .next()
        .unwrap()?
        .path();
    for (name, bytes) in files.into_iter().zip(original) {
        assert!(
            fs::read(aside.join(name))? == bytes?,
            "set-aside file changed: {name}"
        );
    }
    delete_system_secret_for_test(&home, &slot)?;
    put_system_secret_for_test(&home, &slot, &old_key, &[&s.agent.launch.binary])?;
    s.restart().await?;
    assert_vault_key_missing(&s).await?;
    let renewed = admin(&s)
        .send(Method::POST, "/setup/butler-vault/renew", None, &[])
        .await?;
    assert_eq!(renewed.data()["state"], "protected");
    s.finish().await
}

#[tokio::test]
async fn renewing_the_vault_regenerates_the_device_ssh_key() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        Path::new("/usr/sbin/sshd").exists(),
        "Requires a local sshd"
    );
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    let chat = FakeServer::local_models(ChatBehavior::default()).await?;
    let setup = Setup::new("VA-T7-SSH")?;
    let data = setup.sandbox.data.clone();
    let home = setup.sandbox.home.clone();
    let config = user_ssh_config(&home)?;
    let login_key = home.join("ssh-login");
    let generated = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&login_key)
        .output()?;
    assert!(generated.status.success());
    let sshd = TestSshd::start_with_user_keys(
        &home.join("sshd"),
        &login_key.with_extension("pub"),
        &home,
    )?;
    writeln!(
        fs::OpenOptions::new().append(true).open(&config)?,
        "\nHost vault-host\n  HostName 127.0.0.1\n  Port {}\n  IdentityFile none\n  IdentityAgent none",
        sshd.port,
    )?;
    let host = fs::read_to_string(sshd.host_key.with_extension("pub"))?;
    fs::write(
        home.join(".ssh/known_hosts"),
        format!("[127.0.0.1]:{} {host}", sshd.port),
    )?;
    let password = "fixture-password";
    let path = ssh_shim::write(&setup.sandbox.root.join("ssh-bin"), &login_key, password)?;
    let mut s = enabled_vault(
        setup
            .env(
                butler_platform::remote_ssh::CONFIG_FIXTURE,
                config.to_string_lossy(),
            )
            .env("PATH", path),
        &chat,
    )
    .await?;
    let computer =
        json!({"name":"First computer","address":"vault-host","folder":"~","password":password});
    let added = admin(&s)
        .send(Method::POST, "/computers", Some(computer.clone()), &[])
        .await?;
    assert_eq!(added.status, 201, "{}", added.text);
    let ssh_record = data.join("auth/device-ssh-key.json");
    let original_ssh: Value = serde_json::from_slice(&fs::read(&ssh_record)?)?;
    let slot = keychain_key(&data).unwrap();
    take_system_secret_for_test(&home, &slot)?;
    s.restart().await?;
    let renewed = admin(&s)
        .send(Method::POST, "/setup/butler-vault/renew", None, &[])
        .await?;
    assert_eq!(renewed.data()["state"], "protected");
    let mut computer = computer;
    computer["name"] = json!("Second computer");
    let added = admin(&s)
        .send(Method::POST, "/computers", Some(computer), &[])
        .await?;
    assert_eq!(added.status, 201, "{}", added.text);
    let replacement: Value = serde_json::from_slice(&fs::read(&ssh_record)?)?;
    assert_ne!(replacement["public_key"], original_ssh["public_key"]);

    s.finish().await
}

#[tokio::test]
async fn nightly_work_rebuilds_the_profile_after_vault_renewal() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(fill::keychain_opt_in(), "system keychain opt-in required");
    const FACT: &str = "My preferred garden flower is the blue iris.";
    const NOW: &str = "2026-10-02T04:01:00.000Z";
    let chat = FakeServer::local_models(ChatBehavior {
        answer: json!({"status":"processed","entities":[],"items":[
            {"kind":"preference","subject":null,"text":FACT,"evidence":[0]}
        ],"attributes":[]})
        .to_string(),
        ..ChatBehavior::default()
    })
    .await?;
    let setup = Setup::new("VA-T9")?
        .fixture(Fixture::Empty)
        .env("BUTLER_SECRET_STORE", "")
        .env(
            "BUTLER_E2E_EMBED_MANIFEST",
            format!("{}/unavailable", chat.base_url),
        );
    let data = setup.sandbox.data.clone();
    let home = setup.sandbox.home.clone();
    fill::link_keychains(&home)?;
    fs::write(
        data.join("butler.config.json"),
        br#"{"secrets":{"store":"system"}}"#,
    )?;
    let mut s = setup.clock_after_daily_jobs(NOW)?.start().await?;
    let slot = keychain_key(&data).unwrap();
    let identity = age::x25519::Identity::generate();
    let key = SecretText::new(identity.to_string().expose_secret().to_owned());
    put_system_secret_for_test(
        &home,
        &slot,
        &key,
        &[&std::env::current_exe()?, &s.agent.launch.binary],
    )?;
    let enabled = s.gw.post("/setup/butler-vault/enable", json!({})).await?;
    assert_eq!(enabled.data()["state"], "protected");
    let local =
        s.gw.post(
            "/model-catalog/local-models",
            json!({
                "provider_id":"local","api_type":"openai_compatible","platform":"ollama",
                "server_url":chat.base_url,"model_id":LOCAL_MODEL,"display_name":LOCAL_MODEL,
                "context_window_tokens":131_072,"source":"discovered"
            }),
        )
        .await?;
    let model = &local.data()["model"]["model_ref"];
    s.patch_settings(
        json!({"model":model,"consolidation_model":model}),
        "memory model",
    )
    .await?;
    let (turn_id, _) = s.turn("general", FACT).await?;

    let memory = data.join("cognition/memory");
    let descriptor = memory.join("active-generation.json");
    let mut active: Option<Value> = None;
    wait_until(|| {
        active = fs::read(&descriptor)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        active.is_some()
    })
    .await
    .expect("the active memory generation is recorded");
    let generation = memory
        .join("generations")
        .join(active.unwrap()["generation_id"].as_str().unwrap());
    let graph = generation.join("graph.sqlite");
    let source = format!("conversation_turn:{turn_id}");
    wait_until(|| {
        sqlite::open_with_flags(&graph, OpenFlags::SQLITE_OPEN_READ_ONLY).is_ok_and(|db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_chunks WHERE source_key=?1 AND summary_status='complete' AND instr(summary, ?2)>0)",
                [source.as_str(), FACT],
                |row| row.get::<_, bool>(0),
            )
            .unwrap_or(false)
        })
    })
    .await
    .expect("the remembered fact reached the active memory graph");
    let profile = generation.join("hot/standing.md");
    let feedback = data.join("cognition/feedback");
    let lessons = feedback.join("lessons/general.json");
    fs::create_dir_all(feedback.join("work/general"))?;
    let recipient = identity.to_public();
    let originals = [
        (
            &profile,
            "<!-- butler-standing {\"v\":3,\"through_at\":\"\",\"through_id\":\"\",\"sources\":0,\"model\":\"local\",\"updated_at\":\"2026-10-02T04:01:00Z\"} -->\n- Old profile.",
        ),
        (
            &lessons,
            r#"{"scope":"general","items":[{"id":"l-000000000001","scope":"general","branch":"failure","when":"Summarizing notes","do":"Use a heading","example":"","state":"active","arm":"delivered","from_now_on":false,"situations":2,"created":"2026-10-01","updated":"2026-10-01","last_supported":"2026-10-01"}]}"#,
        ),
    ];
    let mut sealed = Vec::new();
    for (path, plain) in originals {
        fs::create_dir_all(path.parent().unwrap())?;
        let mut bytes = Vec::new();
        let mut writer =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .unwrap()
                .wrap_output(&mut bytes)
                .unwrap();
        writer.write_all(plain.as_bytes())?;
        writer.finish()?;
        fs::write(path, &bytes)?;
        sealed.push(bytes);
    }

    take_system_secret_for_test(&home, &slot)?;
    s.restart().await?;
    let locked = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(locked.data()["key_missing"], true);
    let renewed = admin(&s)
        .send(Method::POST, "/setup/butler-vault/renew", None, &[])
        .await?;
    assert_eq!(renewed.data()["state"], "protected");
    s.agent
        .launch
        .set_env("BUTLER_E2E_APP_NOW", "2026-10-03T04:01:00.000Z");
    s.restart().await?;

    let marker = data.join("state/scheduler/consolidation-cycle.json");
    wait_until(|| {
        fs::read(&marker)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|state| state["lastRunDate"] == "2026-10-03")
    })
    .await
    .expect("the nightly job finished");
    assert!(profile.is_file(), "the nightly job rebuilt the profile");
    let before = chat.chat_requests().len();
    s.turn("general", "What do you know about me?").await?;
    assert!(chat.chat_requests()[before..].iter().any(|request| {
        let body = request.to_string();
        body.contains("What Butler knows about the user") && body.contains(FACT)
    }));
    for (root, bytes) in [&memory, &feedback].into_iter().zip(sealed) {
        let aside = fs::read_dir(root.join("vault-aside"))?
            .next()
            .unwrap()?
            .path();
        assert!(fs::read(aside)? == bytes, "set-aside file changed");
    }
    s.finish().await
}

async fn wait_until(mut ready: impl FnMut() -> bool) -> Result<(), tokio::time::error::Elapsed> {
    tokio::time::timeout(Duration::from_secs(90), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
}
