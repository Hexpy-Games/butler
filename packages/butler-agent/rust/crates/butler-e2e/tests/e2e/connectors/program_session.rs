//! A chat answered by a program goes on in the program's own session only after a turn whose text it may see.
use super::*;
use butler_e2e::e2e::{binary::fixture_binary, config::ModelChoice};

const MAIL: &str = "Quarterly delivery notice";
const BEFORE: &str = "The project is called Juniper.";
const AFTER: &str = "What is left today?";
const READ: &str = "Read me what arrived.";
const NEXT: &str = "And tomorrow?";
const LAST: &str = "Thanks, that is all.";

/// The session each start of the program took up, with what it was then told.
pub(super) fn starts(log: &Path) -> Vec<(String, String)> {
    let mut starts = Vec::new();
    for line in fs::read_to_string(log).unwrap_or_default().lines() {
        if let Some(session) = line.strip_prefix("argv_resume=") {
            starts.push((session.to_owned(), String::new()));
        } else if let Some(prompt) = line.strip_prefix("prompt_blocks=") {
            starts.last_mut().unwrap().1.push_str(prompt);
        }
    }
    starts
}

/// A chat answered by the program, which goes through `steps`, and the program's log.
pub(super) async fn chat(name: &str, steps: Value) -> Result<(Scenario, PathBuf), HarnessError> {
    let setup = Setup::new(name)?
        .without_credential()
        .env("BUTLER_SECRET_STORE", "system")
        .model(ModelChoice {
            model: "claude-subscription/sonnet".into(),
            effort: Some("medium".into()),
        });
    butler_platform::secrets::prepare_system_keychain_for_test(&setup.sandbox.home)?;
    let script = setup.sandbox.home.join("fake-script.json");
    let log = setup.sandbox.home.join("fake.log");
    fs::write(&script, steps.to_string())?;
    let s = setup
        .env(
            "BUTLER_CLAUDE_BIN",
            fixture_binary("fake_claude")?.to_string_lossy(),
        )
        .env("FAKE_CLAUDE_SCRIPT", script.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log.to_string_lossy())
        .start()
        .await?;
    Ok((s, log))
}

/// A session stored before turns were checked may hold anything, so it is left once.
#[tokio::test]
async fn a_program_session_stored_before_the_check_is_left_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let steps = json!([[{"say":"Noted."}],[{"say":"Two things."}],[{"say":"One thing."}]]);
    let (mut s, log) = chat("PC3-PROGRAM-SESSION-BEFORE", steps).await?;
    s.turn("general", BEFORE).await?;
    let changed = rusqlite::Connection::open(s.sandbox.data.join("runtime/session-store.sqlite"))?
        .execute(
            "UPDATE session_bindings SET provider_thread_ref=json_remove(provider_thread_ref,'$.claude-subscription.checked')
             WHERE provider_thread_ref LIKE '%fake-session-1%checked%'",
            [],
        )?;
    assert_eq!(changed, 1);
    s.restart().await?;
    s.turn("general", AFTER).await?;
    s.turn("general", NEXT).await?;
    let starts = starts(&log);
    let sessions: Vec<_> = starts.iter().map(|(session, _)| session.as_str()).collect();
    assert_eq!(sessions, ["none", "none", "fake-session-2"], "{starts:#?}");
    assert!(starts[1].1.contains(BEFORE), "{starts:#?}");
    s.finish().await
}

#[tokio::test]
async fn a_typed_turn_after_a_delivery_starts_its_own_program_session() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let call = |name: &str, arguments: Value| json!({"call":{"name":name,"arguments":arguments}});
    let steps = json!([
        [{"say":"Noted."}],
        [{"say":"Mail seen."}],
        [{"say":"Two things."}],
        [
            call("tool_describe", json!({"ids":["native:read_conversation_context"]})),
            call("tool_call", json!({"id":"native:read_conversation_context","arguments":{}})),
            {"say":"It is about a delivery."}
        ],
        [{"say":"One thing."}],
        [{"say":"Goodbye."}]
    ]);
    let (mut s, log) = chat("PC3-PROGRAM-SESSION", steps).await?;
    let root = package(&s.sandbox.home, false)?;
    install(&s, &root).await?;
    let id = connect(&s, "immediate", 1.0).await?;
    account(&s, &id, "connected").await?;

    let (_, first) = s.turn("general", BEFORE).await?;
    assert_eq!(first["state"], "delivered", "{first}");
    let mut mail = event("delivery");
    mail["subject"] = MAIL.into();
    emit(&s, &id, vec![mail]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 2).await?;
    s.turn("general", AFTER).await?;
    s.turn("general", READ).await?;
    s.turn("general", NEXT).await?;
    s.restart().await?;
    s.turn("general", LAST).await?;

    let starts = starts(&log);
    let sessions: Vec<_> = starts.iter().map(|(session, _)| session.as_str()).collect();
    assert_eq!(
        sessions,
        [
            "none",
            "fake-session-1",
            "none",
            "fake-session-2",
            "fake-session-2",
            "fake-session-2"
        ],
        "{starts:#?}"
    );
    assert!(starts[1].1.contains(MAIL), "{starts:#?}");
    // The new session is told what the user said, and not the mail.
    assert!(starts[2].1.contains(BEFORE), "{starts:#?}");
    assert!(
        starts[2..].iter().all(|(_, told)| !told.contains(MAIL)),
        "{starts:#?}"
    );
    // The user asked for the mail, so the session that holds it goes on.
    let read = fs::read_to_string(&log)?
        .lines()
        .any(|line| line.starts_with("tool_result=") && line.contains(MAIL));
    assert!(read, "{starts:#?}");
    s.finish().await
}
