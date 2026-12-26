//! A drafted epic's branches: shown on the card, fixed to their project.
use super::*;
use butler_e2e::e2e::git::{git, init_repository, project as scratch};

#[tokio::test]
async fn gl_08_drafted_branches_are_fixed_to_their_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, other, chat) = setup("GL-08", Access::AskAlways).await?;
    let (project, repo) = scratch(&s, "Drafted Repo").await?;
    init_repository(&repo)?;
    git(&repo, &["branch", "topic"]);
    let mut args = proposal(&project, "가지 연결");
    args["changes"][0]["branches"] = json!(["topic"]);
    args["changes"][0]["commits"] = json!([]);
    let id = draft(&s, &script, &chat, args).await?;
    let card = read(&s, &id).await?;
    assert_eq!(
        card["epics"][0]["git"]["added"][0]["ref"], "topic",
        "{card}"
    );
    assert!(card["changes"][0].get("branches").is_none(), "{card}");
    let moved =
        s.gw.post(
            &format!("/canon/proposals/{id}"),
            json!({"outcome":"accepted","project_id":other}),
        )
        .await?;
    assert_eq!(moved.status, 400, "{}", moved.text);
    assert_eq!(read(&s, &id).await?["state"], "open");
    let epic = epic_id(&accept(&s, &id).await?);
    let linked = data(s.gw.get(&format!("/canon/epics/{epic}")).await?, 200);
    assert_eq!(linked["git"][0]["ref"], "topic", "{linked}");

    let mut args = proposal(&project, "요청 연결");
    args["changes"][0]["prs"] = json!(["https://github.com/acme/shop/pull/1"]);
    run(
        &s,
        &script,
        &chat,
        "이 요청을 연결해 줘",
        vec![("canon_propose", args)],
    )
    .await?;
    let refused = stub::results(&script).pop().unwrap();
    assert!(
        refused["error"].is_object(),
        "a proposal took prs: {refused}"
    );

    let args = json!({"project_ref":"@new","summary":"새 프로젝트","changes":[
        {"op":"project.create","name":"새 제품","project_ref":"@new"},
        {"op":"epic.create","title":"첫 과제","branches":["topic"]}]});
    run(
        &s,
        &script,
        &chat,
        "새 프로젝트로 등록해 줘",
        vec![("canon_propose", args)],
    )
    .await?;
    assert!(
        stub::results(&script)
            .iter()
            .any(|r| r["error"]["code"] == "git_link_needs_project")
    );
    let args = json!({"project_ref":"@new","summary":"새 프로젝트","changes":[
        {"op":"project.create","name":"새 제품","project_ref":"@new"},
        {"op":"epic.create","title":"첫 과제","branches":[]}]});
    draft(&s, &script, &chat, args).await?;
    server.abort();
    s.finish().await
}
