//! Task drafts over the authenticated canon surface, with their attachment lifetimes.
use super::*;

mod requires_e2e_fixtures {
    use super::super::attachments::{requires_e2e_fixtures::jump, upload};
    use super::*;

    async fn put(s: &Scenario, project: &str, input: Value) -> Result<Value, HarnessError> {
        Ok(data(
            s.gw.post(&format!("/projects/{project}/canon/drafts"), input)
                .await?,
            200,
        ))
    }
    async fn drafts(s: &Scenario, project: &str) -> Result<Value, HarnessError> {
        Ok(data(
            s.gw.get(&format!("/projects/{project}/canon/drafts"))
                .await?,
            200,
        )["drafts"]
            .take())
    }
    async fn remove(s: &Scenario, project: &str, draft: &Value) -> Result<(), HarnessError> {
        let id = draft["id"].as_str().unwrap();
        let removed = data(
            s.gw.delete(&format!("/projects/{project}/canon/drafts/{id}"))
                .await?,
            200,
        );
        assert_eq!(removed["id"], draft["id"]);
        Ok(())
    }
    fn input(title: &str, description: &str) -> Value {
        json!({"kept":false,"body":{"title":title,"description":description,
            "plan_id":null,"assignee":null,"tags":[]}})
    }
    fn find<'a>(drafts: &'a Value, id: &Value) -> &'a Value {
        drafts
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == *id)
            .unwrap()
    }

    async fn task_from_draft(
        s: &Scenario,
        project: &str,
        draft: &Value,
        file: &Value,
        description: &str,
    ) -> Result<(), HarnessError> {
        let url = file["url"].as_str().unwrap();
        let stream = LiveEvents::subscribe(&s.gw, 0).await?;
        let app_path = s.sandbox.data.join("app-server/butler-client.sqlite");
        let db = rusqlite::Connection::open(&app_path)?;
        db.execute_batch("CREATE TRIGGER hold_attachment_relay BEFORE INSERT ON app_work_model_events BEGIN SELECT RAISE(ABORT,'relay interrupted'); END;")?;
        let epics = format!("/projects/{project}/canon/epics");
        let epic = data(
            s.gw.post(
                &epics,
                json!({"title":"From draft","description":description}),
            )
            .await?,
            201,
        );
        remove(s, project, draft).await?;
        upload(s, project).await?;
        // Between the draft and the task's own reference, only the write's pending
        // lifetime keeps the file.
        assert_eq!(
            db.query_row::<i64, _, _>(
                "SELECT count(*) FROM app_canon_epic_files WHERE file_id=?1",
                [file["file_id"].as_str()],
                |r| r.get(0)
            )?,
            0
        );
        assert_eq!(s.gw.download(url).await?.0, 200);
        db.execute_batch("DROP TRIGGER hold_attachment_relay")?;
        drop(db);
        // A failed drain waits for the next change.
        data(
            s.gw.post(&epics, json!({"title":"Wake the relay"})).await?,
            201,
        );
        let epic_id = epic["id"].as_str().unwrap();
        event(&stream, "canon.changed", epic_id).await?;
        assert_eq!(s.gw.download(url).await?.0, 200);
        let loaded = data(s.gw.get(&format!("/canon/epics/{epic_id}")).await?, 200);
        assert_eq!(loaded["attachments"][0]["file_id"], file["file_id"]);
        Ok(())
    }

    #[tokio::test]
    async fn dr_01_drafts_survive_restart_conflict_expiry_and_project_deletion()
    -> Result<(), HarnessError> {
        butler_e2e::gate!();
        let mut setup = Setup::new("DR-01")?.env("BUTLER_E2E_APP_NOW", "2026-10-24T10:00:00.000Z");
        let address = setup.clock_control()?;
        let mut s = setup.start().await?;
        let project_a = project(&s).await?;
        let project_b = data(
            s.gw.post(
                "/projects",
                json!({"source":"scratch","display_name":"Other"}),
            )
            .await?,
            201,
        )["project"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let file = upload(&s, &project_a).await?;
        let description = format!("![](attachment:{})", file["file_id"].as_str().unwrap());
        let url = file["url"].as_str().unwrap();

        let first = put(&s, &project_a, input("", &description)).await?;
        assert_eq!(first["revision"], 1);
        assert_eq!(first["attachments"][0]["file_id"], file["file_id"]);

        let mut edit = input("Mine", &description);
        edit["id"] = first["id"].clone();
        edit["revision"] = json!(1);
        let edited = put(&s, &project_a, edit.clone()).await?;
        assert_eq!(edited["id"], first["id"]);
        assert_eq!(edited["revision"], 2);
        edit["body"]["title"] = json!("Theirs");
        edit["body"]["description"] = json!("");
        let second = put(&s, &project_a, edit).await?;
        assert_ne!(second["id"], first["id"]);
        let saved = drafts(&s, &project_a).await?;
        assert_eq!(saved.as_array().unwrap().len(), 2);
        assert_eq!(find(&saved, &first["id"])["body"]["title"], "Mine");
        assert_eq!(find(&saved, &second["id"])["body"]["title"], "Theirs");
        assert_eq!(drafts(&s, &project_b).await?, json!([]));

        let loose = upload(&s, &project_a).await?;
        jump(address.clone(), "2026-10-25T10:00:01.000Z").await?;
        upload(&s, &project_a).await?;
        assert_eq!(s.gw.get(loose["url"].as_str().unwrap()).await?.status, 404);
        assert_eq!(s.gw.download(url).await?.0, 200);

        task_from_draft(&s, &project_a, &first, &file, &description).await?;

        let expiring = upload(&s, &project_a).await?;
        let third = put(
            &s,
            &project_a,
            input(
                "",
                &format!("![](attachment:{})", expiring["file_id"].as_str().unwrap()),
            ),
        )
        .await?;
        jump(address.clone(), "2026-10-26T10:00:02.000Z").await?;
        let mut cut = input("Cut", "");
        cut["id"] = third["id"].clone();
        cut["revision"] = third["revision"].clone();
        let cut = put(&s, &project_a, cut).await?;
        upload(&s, &project_a).await?;
        // Dropped, but it may come back.
        let expiring_url = expiring["url"].as_str().unwrap();
        assert_eq!(s.gw.download(expiring_url).await?.0, 200);
        jump(address, "2026-10-27T10:00:03.000Z").await?;
        remove(&s, &project_a, &cut).await?;
        upload(&s, &project_a).await?;
        assert_eq!(
            s.gw.get(expiring["url"].as_str().unwrap()).await?.status,
            404
        );

        let mut late = input("Late", &description);
        late["id"] = first["id"].clone();
        late["revision"] = json!(2);
        let late = put(&s, &project_a, late).await?;
        assert_ne!(late["id"], first["id"]);
        assert_eq!(late["body"]["title"], "Late");

        let saved = drafts(&s, &project_a).await?;
        assert_eq!(saved.as_array().unwrap().len(), 2);
        s.restart().await?;
        let restarted = drafts(&s, &project_a).await?;
        assert_eq!(restarted.as_array().unwrap().len(), 2);
        for draft in [&second, &late] {
            let id = &draft["id"];
            assert_eq!(find(&restarted, id)["body"], find(&saved, id)["body"]);
        }

        let deleted =
            s.gw.delete(&format!("/projects/{project_a}?permanent=true"))
                .await?;
        assert_eq!(deleted.status, 200, "{}", deleted.text);
        let db = rusqlite::Connection::open_with_flags(
            s.sandbox.data.join("app-server/butler-client.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        for sql in [
            "SELECT count(*) FROM app_canon_drafts",
            "SELECT count(*) FROM app_canon_epic_files WHERE epic_id LIKE 'draft-%'",
        ] {
            assert_eq!(
                db.query_row::<i64, _, _>(sql, [], |r| r.get(0))?,
                0,
                "{sql}"
            );
        }
        s.finish().await
    }
}
