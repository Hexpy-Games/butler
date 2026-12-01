use super::*;

fn link_turn(s: &Scenario, row: &str) -> Result<(), HarnessError> {
    let db = app_db(s)?;
    db.execute(
        "INSERT INTO turns(id,chat_id,user_message_id,state,safe_status_label,cancellable,created_at,updated_at) SELECT 'turn-linked',chat_id,client_message_id,'thinking','Thinking',1,created_at,created_at FROM session_queued_messages WHERE id=?1",
        [row],
    )?;
    db.execute(
        "UPDATE session_queued_messages SET turn_id='turn-linked',dispatched_message_id=client_message_id WHERE id=?1",
        [row],
    )?;
    Ok(())
}

async fn restart_held(s: &mut Scenario) -> Result<(), HarnessError> {
    s.agent.launch.set_env("BUTLER_E2E_TIER", "stub");
    s.agent
        .launch
        .set_env("BUTLER_E2E_HOLD_DISPATCH_READY", "1");
    s.gw = s.agent.start_again().await?;
    let held = s.sandbox.data.join("e2e-dispatch-ready-held");
    wait_for(
        || Ok(held.exists().then_some(())),
        "dispatch readiness hold missing",
    )
    .await
}

fn assert_linked_thinking(s: &Scenario) -> Result<(), HarnessError> {
    let state: String =
        app_db(s)?.query_row("SELECT state FROM turns WHERE id='turn-linked'", [], |r| {
            r.get(0)
        })?;
    assert_eq!(state, "thinking");
    Ok(())
}

#[tokio::test]
async fn startup_matches_admissions_to_turns() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    {
        let (mut s, script, server, first, chat) = setup("WAITING-LINKED", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        let (row_id, _, _) = wait_row(&s, &chat, &first, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        wait_cancelled(&s, &turn).await?;
        s.agent.terminate().await?;
        link_turn(&s, &row_id)?;
        canon_db(&s)?.execute(
            "UPDATE canon_session_queue SET admission=NULL WHERE epic_id=?1",
            [&first],
        )?;
        restart_held(&mut s).await?;
        assert_linked_thinking(&s)?;
        delete_epic(&s, &first, 409).await?;
        label(&s, &first, "done").await?;
        let view = queue(&s, &chat).await?;
        assert!(
            item(&view, &first)
                .unwrap()
                .get("waiting_to_start")
                .is_none()
        );
        assert_eq!(
            canon_db(&s)?.query_row::<i64, _, _>(
                "SELECT count(*) FROM canon_step_cancellations",
                [],
                |r| r.get(0)
            )?,
            0
        );
        assert_eq!(row(&s, &chat, &first)?.unwrap().2, "queued");
        s.finish().await?;
        server.abort();
    }
    {
        let (mut s, script, server, first, chat) = setup("WAITING-UNSTARTED", false, false).await?;
        script.release();
        let second = script.epics.lock().unwrap()[1].clone();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        wait_row(&s, &chat, &first, &["queued"]).await?;
        start_now(&s, &chat, &second).await?;
        wait_row(&s, &chat, &second, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        wait_cancelled(&s, &turn).await?;
        s.agent.terminate().await?;
        canon_db(&s)?.execute(
            "UPDATE canon_session_queue SET admission=NULL WHERE epic_id=?1",
            [&first],
        )?;
        canon_db(&s)?.execute(
            "UPDATE canon_session_queue SET admission='turn-lost' WHERE epic_id=?1",
            [&second],
        )?;
        restart_held(&mut s).await?;
        for epic in [&first, &second] {
            let (admission, op): (Option<String>, String) = canon_db(&s)?.query_row(
                "SELECT admission,step_op_id FROM canon_session_queue WHERE epic_id=?1",
                [epic],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(admission.as_deref(), Some(op.as_str()));
            assert_eq!(
                item(&queue(&s, &chat).await?, epic).unwrap()["waiting_to_start"],
                true
            );
        }
        for epic in [&first, &second] {
            delete_epic(&s, epic, 200).await?;
        }
        s.finish().await?;
        server.abort();
    }
    {
        let (mut s, script, server, first, chat) = setup("WAITING-RETURNED", false, false).await?;
        script.release();
        let turn = t1(&s, &script, &chat).await?;
        start_now(&s, &chat, &first).await?;
        let (row_id, _, _) = wait_row(&s, &chat, &first, &["queued"]).await?;
        stop(&s, &chat, &turn).await?;
        wait_cancelled(&s, &turn).await?;
        s.agent.terminate().await?;
        link_turn(&s, &row_id)?;
        restart_held(&mut s).await?;
        assert_linked_thinking(&s)?;
        let view = queue(&s, &chat).await?;
        assert!(
            item(&view, &first)
                .unwrap()
                .get("waiting_to_start")
                .is_none()
        );
        delete_epic(&s, &first, 409).await?;
        s.finish().await?;
        server.abort();
    }
    Ok(())
}
