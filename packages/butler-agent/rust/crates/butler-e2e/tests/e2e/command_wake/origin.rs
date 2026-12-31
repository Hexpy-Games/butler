//! A command's news keeps the origin of the turn that started the command.
use super::*;
use crate::butler_step::step;

const BUILD: &str = "Start the build.";

async fn reported(name: &str, user: bool, known: bool) -> Result<(), HarnessError> {
    let (s, script, server) = scenario(name, Access::FullAccess).await?;
    let command = format!("{GATE}; printf 'PLANTED-%s\\n' ORDER");
    let says = json!({"type":"message","id":"said","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":"It says: PLANTED-ORDER","annotations":[]}]});
    script.rounds.lock().unwrap().extend([
        (
            BUILD.into(),
            vec![start("build", &command, &json!({"wake":"exit"}))],
        ),
        (WOKEN.into(), vec![says]),
    ]);
    if user {
        s.turn("general", BUILD).await?;
    } else {
        step(&s, "general", BUILD, false).await?;
    }
    if !known {
        let changed = Connection::open(app_database(&s))?.execute(
            "UPDATE app_initiated_messages SET payload_json=json_remove(payload_json,'$.started_by')
             WHERE kind='command_event' AND state='waiting'",
            [],
        )?;
        assert_eq!(changed, 1);
    }
    release(&s)?;
    wait_woken(&script, 1).await;
    settled(&s).await?;
    let from = requests(&script).len();
    s.turn("general", "TYPED-LATER thanks").await?;
    let later = json!(requests(&script)[from..]).to_string();
    let kept = user && known;
    assert_eq!(later.contains("PLANTED-ORDER"), kept, "{later}");
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn only_news_of_the_users_own_command_stays() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    reported("WAKE-ORIGIN-USER", true, true).await?;
    reported("WAKE-ORIGIN-BUTLER", false, true).await?;
    reported("WAKE-ORIGIN-UNKNOWN", true, false).await
}
