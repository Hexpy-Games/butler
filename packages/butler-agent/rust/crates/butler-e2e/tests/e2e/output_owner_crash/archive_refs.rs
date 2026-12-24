use super::*;

pub(super) fn reference(
    data: &Path,
    id: &str,
    turn: &str,
    session: &str,
) -> Result<(), HarnessError> {
    let actual: String = db(data)?.query_row(
        "SELECT session FROM output_refs WHERE id=?1 AND turn=?2",
        params![id, turn],
        |r| r.get(0),
    )?;
    assert_eq!(
        actual, session,
        "source transcript reference left the archive"
    );
    let cards = OutputStore::new(data).message_summaries(session, &[turn.to_owned()])?;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].output_id, id);
    assert_eq!(cards[0].turn_id, turn);
    Ok(())
}

async fn card(s: &Scenario, session: &str, turn: &str, id: &str) -> Result<(), HarnessError> {
    let reply = s.gw.get(&format!("/messages?chat_id={session}")).await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let data = reply.data();
    let messages = data["messages"].as_array().unwrap();
    assert!(
        messages.iter().any(|m| {
            m["turn_id"] == turn
                && m["artifacts"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|a| a["id"] == id))
        }),
        "archive transcript lost the card: {reply:?}"
    );
    Ok(())
}

async fn published(s: &mut Scenario) -> Result<(String, String), HarnessError> {
    let (turn, result) = s.turn("general", "Publish").await?;
    assert_eq!(result["state"], "delivered", "{result}");
    let outputs = OutputStore::new(&s.sandbox.data).summaries("general")?;
    assert_eq!(outputs.len(), 1);
    Ok((outputs[0].output_id.clone(), turn))
}

#[tokio::test]
async fn normal_adopt_archive_keeps_child_turn_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("OWNER-NORMAL-ARCHIVE-REF")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let parent = chat(&s).await?;
    let (id, turn) = published(&mut s).await?;
    s.agent.terminate().await?;
    OutputStore::new(&s.sandbox.data).adopt(&id, &parent, "parent-turn", "parent-message")?;
    assert!(!markers(&s.sandbox.data, "general").join(&id).exists());
    s.gw = s.agent.start_again().await?;
    let archived = archive(&s).await?;
    live_rows(&s.sandbox.data, &id, &parent)?;
    card(&s, &archived, &turn, &id).await?;
    s.finish().await
}
