//! A project's materials list what it received and what the user attached.
//! What it received outlives the chat.
use super::*;

const LIBRARY: &str = "/library?kinds=doc,document,output";

#[tokio::test]
async fn project_materials_list_received_and_attached_files() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let mut s = Setup::new("PROJECT-MATERIALS")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (a, b) = (project(&s, "Trip").await?, project(&s, "Other").await?);
    let body = json!({"kind":"project","title":"Trip plan","project_id":a});
    let session = s.gw.post("/sessions", body).await?;
    assert_eq!(session.status, 201, "{}", session.text);
    let chat = session.data()["session"]["id"].as_str().unwrap().to_owned();
    let list = format!("{LIBRARY}&project={a}");
    let dashboard = format!("/projects/{a}/dashboard");
    let attached = format!("{dashboard}/artifacts?from=user");

    deliver_report(&s, &script, &chat, "Report v1", "Write the report.").await?;
    let first = items(&s, &list).await?.remove(0);
    let report = first["id"].as_str().unwrap().to_owned();
    let library_pin = json!({"kind":"library","id":report,"revision":first["previewKey"]});
    pin(&s, &dashboard, json!([library_pin])).await?;

    deliver_report(&s, &script, &chat, "Report v2", "Revise the report.").await?;
    let note = json!({"title":"Packing list","body":"- Passport","author":"butler","chat_id":chat});
    assert_eq!(s.gw.post("/documents", note).await?.status, 200);
    let page =
        s.gw.upload("page.html", "text/html", b"<h1>Mine</h1>", Some(&chat))
            .await?;
    assert_eq!(page.status, 201, "{}", page.text);
    send(&s, &chat, &page.data()["file"]).await?;

    let listed = items(&s, &list).await?;
    assert_eq!(listed.len(), 2, "{listed:?}");
    let latest = listed
        .iter()
        .find(|item| item["id"] == report.as_str())
        .unwrap();
    assert_eq!(latest["revisions"].as_array().unwrap().len(), 2);
    assert_eq!(latest["sessionTitle"], "Trip plan");
    let head = s.gw.get(&format!("{list}&limit=1")).await?;
    assert_eq!(head.data()["items"].as_array().unwrap().len(), 1);
    let mut next = url::form_urlencoded::Serializer::new(String::new());
    next.append_pair("cursor", head.data()["next_cursor"].as_str().unwrap());
    let tail = items(&s, &format!("{list}&limit=1&{}", next.finish())).await?;
    assert_eq!(tail.len(), 1);
    assert_ne!(tail[0]["id"], head.data()["items"][0]["id"]);
    assert_eq!(
        items(&s, &format!("{LIBRARY}&project={b}")).await?,
        Vec::<Value>::new()
    );
    let mine = items(&s, &attached).await?;
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["title"], "page.html");
    assert_eq!(mine[0]["kind"], "attachment");
    let (id, revision) = (mine[0]["id"].as_str().unwrap(), &mine[0]["revision"]);
    let query = format!(
        "kind=artifact&id={id}&revision={}",
        revision.as_str().unwrap()
    );
    let source = s.gw.get(&format!("{dashboard}/source?{query}")).await?;
    assert_eq!(source.status, 200, "{}", source.text);
    assert_eq!(source.data()["artifact"]["kind"], "attachment");
    let artifact_pin = json!({"kind":"artifact","id":id,"revision":revision});
    pin(&s, &dashboard, json!([library_pin, artifact_pin])).await?;
    let request = json!({"id":id,"revision":revision});
    let copy =
        s.gw.post(&format!("{dashboard}/attachment"), request)
            .await?;
    assert_eq!(copy.status, 201, "{}", copy.text);
    let file = &copy.data()["file"];
    let text = s.gw.get(file["url"].as_str().unwrap()).await?.text;
    assert_eq!(text, "<h1>Mine</h1>");
    send(&s, &chat, file).await?;
    let other =
        s.gw.get(&format!("{dashboard}/artifacts?from=other"))
            .await?;
    assert_eq!(other.status, 400, "{}", other.text);

    for item in &listed {
        let request = json!({"kind":"library","id":item["id"],"revision":item["previewKey"]});
        let copy =
            s.gw.post(&format!("{dashboard}/attachment"), request)
                .await?;
        assert_eq!(copy.status, 201, "{}", copy.text);
        let file = copy.data()["file"].clone();
        let is_report = item["id"] == report.as_str();
        let expected = if is_report { "Report v2" } else { "- Passport" };
        assert_eq!(
            s.gw.get(file["url"].as_str().unwrap()).await?.text,
            expected
        );
        if is_report {
            send(&s, &chat, &file).await?;
        }
    }
    assert_eq!(items(&s, &attached).await?.len(), 1);

    s.restart().await?;
    let pinned =
        s.gw.get(&format!("{dashboard}/materials?pinned=true"))
            .await?;
    let documents = pinned.data()["documents"].as_array().unwrap();
    assert_eq!(documents.len(), 2, "{documents:?}");
    assert_eq!(documents[1]["document_type"], "artifact");
    assert_ne!(documents[1]["unavailable"], true);
    assert_eq!(documents[0]["document_type"], "library");
    assert_eq!(documents[0]["id"], report.as_str());
    assert_eq!(documents[0]["revision"], latest["previewKey"]);

    let before = ids(&s, &list).await?;
    let other = format!("{LIBRARY}&project={b}");
    move_chat(&s, &chat, &b).await?;
    assert_eq!(ids(&s, &other).await?, before);
    assert_eq!(items(&s, &list).await?, Vec::<Value>::new());
    move_chat(&s, &chat, &a).await?;
    assert_eq!(ids(&s, &list).await?, before);
    let session = format!("/sessions/{chat}");
    let archived = s.gw.patch(&session, json!({"archived":true})).await?;
    assert_eq!(archived.status, 200, "{}", archived.text);
    assert_eq!(ids(&s, &list).await?, before);
    let deleted = s.gw.delete(&format!("{session}?permanent=true")).await?;
    assert_eq!(deleted.status, 200, "{}", deleted.text);
    let kept = ids(&s, &list).await?;
    assert_eq!(kept.len(), 2);
    assert_eq!(kept, ids(&s, LIBRARY).await?);
    assert_eq!(items(&s, &attached).await?, Vec::<Value>::new());
    let source = format!("{dashboard}/source?kind=library&id={report}&revision=any");
    assert_eq!(s.gw.get(&source).await?.status, 200);
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn project(s: &Scenario, name: &str) -> Result<String, HarnessError> {
    let body = json!({"source":"scratch","display_name":name});
    let created = s.gw.post("/projects", body).await?;
    assert_eq!(created.status, 201, "{}", created.text);
    Ok(created.data()["project"]["id"].as_str().unwrap().to_owned())
}
async fn pin(s: &Scenario, dashboard: &str, pins: Value) -> Result<(), HarnessError> {
    let revision = s.gw.get(dashboard).await?.data()["preferences"]["revision"].clone();
    let body = json!({"expectedRevision":revision,"pinnedSourceRefs":pins});
    let pinned =
        s.gw.patch(&format!("{dashboard}/preferences"), body)
            .await?;
    assert_eq!(pinned.status, 200, "{}", pinned.text);
    Ok(())
}
async fn move_chat(s: &Scenario, chat: &str, project: &str) -> Result<(), HarnessError> {
    let navigation = s.gw.get("/navigation").await?;
    let body = json!({"operationId":uuid::Uuid::new_v4().to_string(),"sessionId":chat,
        "expectedRevision":navigation.data()["space"]["revision"],
        "targetKey":format!("p:{project}"),"position":"inside"});
    let moved = s.gw.post("/space/relocations", body).await?;
    assert_eq!(moved.status, 200, "{moved:?}");
    Ok(())
}
async fn deliver_report(
    s: &Scenario,
    script: &stub::Script,
    chat: &str,
    text: &str,
    prompt: &str,
) -> Result<(), HarnessError> {
    let steps = [
        write("report.md", text),
        deliver("report.md", "Report"),
        done(),
    ];
    *script.steps.lock().unwrap() = steps.into();
    *script.prompt.lock().unwrap() = prompt.to_owned();
    s.turn(chat, prompt).await.map(drop)
}
async fn send(s: &Scenario, chat: &str, file: &Value) -> Result<(), HarnessError> {
    let body = json!({"chat_id":chat,"text":"Read this.","attachments":[{"file_id":file["file_id"]}],
        "client_message_id":uuid::Uuid::new_v4().to_string()});
    let sent = s.gw.post("/messages", body).await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    let turn = s.gw.accepted_turn(sent.data()).await?;
    let timeout = std::time::Duration::from_secs(30);
    s.gw.wait_terminal(chat, &turn, timeout).await.map(drop)
}
async fn items(s: &Scenario, path: &str) -> Result<Vec<Value>, HarnessError> {
    let response = s.gw.get(path).await?;
    assert_eq!(response.status, 200, "{response:?}");
    Ok(response.data()["items"].as_array().unwrap().clone())
}
async fn ids(s: &Scenario, path: &str) -> Result<Vec<String>, HarnessError> {
    let items = items(s, path).await?;
    Ok(items.iter().map(|item| item["id"].to_string()).collect())
}
