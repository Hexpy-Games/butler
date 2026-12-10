use super::*;

const RULE: &str = "Mention quince-copy-4182 in every answer.";

#[tokio::test]
async fn remote_session_prompt_carries_the_main_instructions() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        Path::new("/usr/sbin/sshd").exists(),
        "Requires a local sshd"
    );
    const ASK: &str = "Say hello from the computer.";
    let (d, script, server, authority, chat) =
        remote_chat_on("REMOTE-MEMORY-COPY", "full_access", true).await?;
    script.wait_for_tools.store(true, Ordering::Relaxed);
    script.rounds.lock().unwrap().insert(
        SAVE.into(),
        vec![call(
            "m",
            "update_explicit_memory",
            &json!({"kind":"instruction","text":RULE,"source":SAVE}),
        )],
    );
    let turn = d.s.gw.say_turn("general", SAVE).await?;
    let terminal =
        d.s.gw
            .wait_terminal("general", &turn, Duration::from_secs(90))
            .await?;
    assert_eq!(turn_state(&terminal), "delivered", "{terminal}");
    let listed = d.s.gw.get("/memory/instructions").await?;
    assert!(
        listed.data()["instructions"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["text"] == RULE)),
        "{}",
        listed.text
    );
    let personalization = d
        .api
        .send(
            Method::PATCH,
            "/personalization",
            Some(json!({"response_language":"ko"})),
            &[],
        )
        .await?;
    assert_eq!(personalization.status, 200, "{personalization:?}");
    let settings = d
        .api
        .send(
            Method::PATCH,
            "/settings",
            Some(json!({"language":"ko"})),
            &[],
        )
        .await?;
    assert_eq!(settings.status, 200, "{settings:?}");
    let data = &d.s.sandbox.data;
    fs::create_dir_all(data.join("personas"))?;
    fs::write(data.join("personas/active.md"), "plum-voice-7731")?;
    fs::write(data.join("eol.md"), "eol-fig-2290")?;
    let start = d
        .api
        .send(
            Method::POST,
            &format!("/computers/{}/start", d.id),
            None,
            &[],
        )
        .await?;
    assert_eq!(start.status, 200, "{start:?}");
    let turn = d.s.gw.say_turn(&chat, ASK).await?;
    let terminal =
        d.s.gw
            .wait_terminal(&chat, &turn, Duration::from_secs(60))
            .await?;
    assert_eq!(turn_state(&terminal), "delivered", "{terminal}");
    let requests = script.requests_for(ASK);
    let prompt = requests.first().unwrap().to_string();
    for text in [
        RULE,
        "Assistant Response Language: ko",
        "Interface Language (app labels only): ko",
        "plum-voice-7731",
        "eol-fig-2290",
    ] {
        assert!(prompt.contains(text), "the remote prompt lacks {text}");
    }
    let config: Value =
        serde_json::from_slice(&fs::read(d.remote.0.data.join("butler.config.json"))?)?;
    assert_eq!(
        config.pointer("/user/responseLanguageDefaultSource"),
        Some(&json!("fallback"))
    );
    let Deployed {
        s,
        remote,
        sshd,
        files,
        ..
    } = d;
    drop((remote, sshd, files, server, authority));
    s.finish().await
}
