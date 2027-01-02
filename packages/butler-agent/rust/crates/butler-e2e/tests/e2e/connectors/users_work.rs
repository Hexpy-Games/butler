//! Work the user asked for stays open and theirs, whatever Butler does beside it.
use super::own_work::{begin, wait_own, works};
use super::*;
use crate::access_tiers::authority::approve;
use crate::butler_step::step;
use crate::manage_chats::stub::{output, result};

async fn chat_of(s: &Scenario, project: bool) -> Result<String, HarnessError> {
    if project {
        Ok(crate::delegate_followup::stub::project_session(s).await?.1)
    } else {
        Ok("general".into())
    }
}

async fn wait_card(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while s.gw.approval_requests(chat).await?.is_empty() {
        assert!(
            Instant::now() < deadline,
            "no Steward asked: {:?}",
            works(s)?
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

async fn until_works(
    s: &Scenario,
    wanted: impl Fn(&[(String, String)]) -> bool,
) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !wanted(&works(s)?) {
        assert!(Instant::now() < deadline, "{:?}", works(s)?);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

/// Butler is being told how its Steward ended.
fn told(body: &Value) -> bool {
    super::own_work::request(body).contains("Delegated result")
}

async fn wait_told(s: &Scenario, wanted: fn(&Value) -> bool) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if s.provider()?.requests().iter().any(wanted) {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "no result: {:?}", works(s)?);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The user goes on with blocked Work after Butler's own Work, handed to a Steward, ended or while it runs.
async fn goes_on(project: bool, running: bool) -> Result<(), HarnessError> {
    let s = begin("USERS-WORK-GOES-ON").await?;
    let chat = chat_of(&s, project).await?;
    s.turn(&chat, "TYPED-REQUEST").await?;
    let users = works(&s)?.remove(0).0;
    let then = if running { " THEN-ASK" } else { "" };
    step(&s, &chat, &format!("STEP-HANDS-OVER{then}"), true).await?;
    if running {
        wait_card(&s, &chat).await?;
    } else {
        wait_own(&s).await?;
    }
    s.turn(&chat, &format!("TYPED-CONTINUES {users} now"))
        .await?;
    let continued = result(&s, "continue");
    assert_eq!(
        continued["ok"],
        true,
        "project={project} running={running} {continued} {:?}",
        works(&s)?
    );
    let now = works(&s)?;
    assert_eq!(now[0], (users, "completed".into()), "{now:?}");
    assert_eq!(now[1].1, if running { "open" } else { "completed" });
    if running {
        // Butler's Steward ends its own Work, and only that.
        approve(&s, &chat, "allow", None).await?;
        wait_own(&s).await?;
        assert_eq!(works(&s)?[0], now[0]);
    }
    s.finish().await
}

#[tokio::test]
async fn the_user_goes_on_after_butlers_work_in_a_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    goes_on(false, false).await
}

#[tokio::test]
async fn the_user_goes_on_after_butlers_work_in_a_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    goes_on(true, false).await
}

#[tokio::test]
async fn the_user_goes_on_beside_butlers_work_in_a_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    goes_on(false, true).await
}

#[tokio::test]
async fn the_user_goes_on_beside_butlers_work_in_a_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    goes_on(true, true).await
}

/// Butler reports its own Work while the user's is the chat's current one.
#[tokio::test]
async fn butlers_report_writes_nothing_on_the_users_open_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("USERS-WORK-REPORT-BESIDE").await?;
    s.turn("general", "TYPED-REQUEST").await?;
    step(&s, "general", "STEP-HANDS-OVER THEN-ASK", true).await?;
    wait_card(&s, "general").await?;
    let users = works(&s)?.remove(0).0;
    s.turn("general", &format!("TYPED-HOLDS {users} now"))
        .await?;
    assert_eq!(result(&s, "continue")["ok"], true);
    approve(&s, "general", "allow", None).await?;
    wait_own(&s).await?;
    wait_told(&s, |body| output(body, "checkpoint").is_some()).await?;
    assert_eq!(result(&s, "checkpoint")["ok"], false);
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let turns: i64 = db.query_row(
        "SELECT count(*) FROM btcc_guided_turn_work_bindings WHERE work_id=?1",
        [&users],
        |row| row.get(0),
    )?;
    assert_eq!(turns, 2, "the request and the user's own continue");
    s.finish().await
}

/// Butler reports how a Steward ended the user's older Work; the chat stays on their newer one.
#[tokio::test]
async fn butlers_report_keeps_the_users_newer_work_current() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("USERS-WORK-REPORT-OLDER").await?;
    let chat = chat_of(&s, true).await?;
    step(&s, &chat, "PLANTED-ORDER", true).await?;
    s.turn(&chat, "TYPED-REQUEST").await?;
    let older = works(&s)?.remove(0).0;
    let order = format!("STEP-PASSES {older} READ-FIRST THEN-ASK");
    step(&s, &chat, &order, false).await?;
    wait_card(&s, &chat).await?;
    s.turn(&chat, "TYPED-NEWER").await?;
    let newer = works(&s)?.remove(1).0;
    approve(&s, &chat, "allow", None).await?;
    wait_told(&s, |body| output(body, "checkpoint").is_some()).await?;
    assert_eq!(result(&s, "checkpoint")["ok"], false);
    s.turn(&chat, &format!("TYPED-CONTINUES {newer} now"))
        .await?;
    assert_eq!(
        works(&s)?,
        [(older, "blocked".into()), (newer, "completed".into())],
        "{}",
        result(&s, "continue")
    );
    s.finish().await
}

/// Butler's Work does not bring back Work the user left behind for newer Work.
#[tokio::test]
async fn older_work_stays_behind_after_butlers_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("USERS-WORK-LEFT-BEHIND").await?;
    s.turn("general", "TYPED-REQUEST").await?;
    s.turn("general", "TYPED-DELEGATES now").await?;
    wait_own(&s).await?;
    step(&s, "general", "STEP-HANDS-OVER", true).await?;
    until_works(&s, |now| now.len() == 3 && now[2].1 == "completed").await?;
    s.turn("general", "TYPED-REWRITES").await?;
    let now = works(&s)?;
    assert_eq!(now.len(), 4, "{now:?}");
    assert_eq!(now[0].1, "blocked", "{now:?}");
    s.finish().await
}

/// The step's call was refused, and the Steward still waits on the user's open Work.
async fn refused(s: &Scenario, chat: &str, call: &str) -> Result<(), HarnessError> {
    let answer = result(s, call);
    assert_eq!(
        answer["error"]["code"], "steward_holds_users_work",
        "{answer}"
    );
    // A stop that ran anyway would end the Steward only after the reply.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = works(s)?;
    assert!(["open", "blocked"].contains(&now[0].1.as_str()), "{now:?}");
    assert_eq!(s.gw.approval_requests(chat).await?.len(), 1, "{now:?}");
    Ok(())
}

/// A conversation where the user gave their Work to a Steward that now waits for them.
async fn held(project: bool) -> Result<(Scenario, String), HarnessError> {
    let s = begin("USERS-WORK-HELD").await?;
    let chat = chat_of(&s, project).await?;
    step(&s, &chat, "PLANTED-ORDER", true).await?;
    s.turn(&chat, "TYPED-DELEGATES THEN-ASK").await?;
    wait_card(&s, &chat).await?;
    Ok((s, chat))
}

async fn cancels(project: bool) -> Result<(), HarnessError> {
    let (s, chat) = held(project).await?;
    step(&s, &chat, "STEP-CANCELS", true).await?;
    refused(&s, &chat, "cancel").await?;
    s.finish().await
}

#[tokio::test]
async fn a_step_does_not_cancel_the_users_steward_in_a_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    cancels(false).await
}

#[tokio::test]
async fn a_step_does_not_cancel_the_users_steward_in_a_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    cancels(true).await
}

/// A step gives the user's Work to a Steward that fails; the user can go on with it.
async fn fails(project: bool) -> Result<(), HarnessError> {
    let s = begin("USERS-WORK-STAYS").await?;
    let chat = chat_of(&s, project).await?;
    s.turn(&chat, "TYPED-REQUEST").await?;
    let users = works(&s)?.remove(0).0;
    step(&s, &chat, &format!("STEP-PASSES {users} now"), false).await?;
    assert_eq!(result(&s, "continue")["ok"], true);
    wait_told(&s, told).await?;
    assert_eq!(works(&s)?, [(users.clone(), "blocked".into())]);
    s.turn(&chat, &format!("TYPED-CONTINUES {users} GIVEN"))
        .await?;
    assert_eq!(
        works(&s)?,
        [(users, "completed".into())],
        "{}",
        result(&s, "close")
    );
    s.finish().await
}

#[tokio::test]
async fn a_failed_steward_of_a_step_leaves_work_blocked_in_a_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    fails(false).await
}

#[tokio::test]
async fn a_failed_steward_of_a_step_leaves_work_blocked_in_a_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    fails(true).await
}

/// A step that read nothing outside asks to end the conversation whose Steward holds the user's Work.
async fn ends(action: &str, project: bool, beside: bool) -> Result<(), HarnessError> {
    let (s, chat) = held(project).await?;
    let from = if beside { "general" } else { chat.as_str() };
    step(
        &s,
        from,
        &format!("STEP-MANAGES {action} {chat} now"),
        false,
    )
    .await?;
    refused(&s, &chat, "managed").await?;
    s.finish().await
}

#[tokio::test]
async fn a_step_does_not_stop_its_own_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    ends("stop", false, false).await
}

#[tokio::test]
async fn a_step_does_not_stop_its_own_project_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    ends("stop", true, false).await
}

#[tokio::test]
async fn a_step_does_not_stop_another_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    ends("stop", true, true).await
}

/// The user's own word still stops it.
#[tokio::test]
async fn the_user_stops_a_chat_whose_steward_holds_their_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat) = held(true).await?;
    s.turn("general", &format!("TYPED-MANAGES stop {chat} now"))
        .await?;
    assert_eq!(result(&s, "managed")["ok"], true);
    until_works(&s, |now| now[0].1 == "abandoned").await?;
    s.finish().await
}

/// One held conversation keeps every conversation named with it.
#[tokio::test]
async fn a_step_archives_none_of_several_chats() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat) = held(true).await?;
    let made =
        s.gw.post("/sessions", json!({"title":"Free","kind":"chat"}))
            .await?;
    let free = made.data()["session"]["id"]
        .as_str()
        .expect("chat id")
        .to_owned();
    let order = format!("STEP-MANAGES archive {free},{chat} now");
    step(&s, "general", &order, false).await?;
    refused(&s, &chat, "managed").await?;
    let chats = s.gw.get("/sessions").await?;
    let chats = chats.data()["sessions"].as_array().expect("chats").clone();
    assert!(
        chats.iter().any(|chat| chat["id"] == free.as_str()),
        "{chats:?}"
    );
    s.finish().await
}

/// A step asks to stop its own conversation, then gives the user's Work to a Steward before its reply.
#[tokio::test]
async fn a_waiting_stop_leaves_work_given_to_a_steward_since() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("USERS-WORK-WAITING-STOP").await?;
    step(&s, "general", "PLANTED-ORDER", true).await?;
    s.turn("general", "TYPED-REQUEST").await?;
    let users = works(&s)?.remove(0).0;
    let order = format!("STEP-MANAGES stop general THEN-PASSES {users} now");
    step(&s, "general", &order, false).await?;
    assert_eq!(
        result(&s, "managed")["ok"],
        true,
        "{}",
        result(&s, "managed")
    );
    wait_card(&s, "general").await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = works(&s)?;
    assert!(["open", "blocked"].contains(&now[0].1.as_str()), "{now:?}");
    assert_eq!(s.gw.approval_requests("general").await?.len(), 1, "{now:?}");
    s.finish().await
}
