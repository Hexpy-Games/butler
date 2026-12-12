use super::super::access_tiers::{self, stub};
use super::*;
use butler_e2e::e2e::{cassette::Cassette, scenario::Access};
use butler_platform::secure_fs::canonicalize;
use serde_json::json;

#[tokio::test]
async fn row21_folder_grants_run_contained() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("WIN-21")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = &setup.sandbox.home;
    let folder = home.join("project");
    let outside = home.join("outside");
    for dir in [&folder, &outside] {
        std::fs::create_dir_all(dir)?;
    }
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    if super::setup_only() {
        super::finish_setup(s).await?;
        server.abort();
        return Ok(());
    }
    let project_file = folder.join("작업 Project").join("p.txt");
    let command = |id: &str, command: &str| {
        stub::call(
            id,
            "run_command",
            &json!({"command":command,"cwd":outside,"summary":"Run","state_effect":"mutation"}),
        )
    };
    script.rounds.lock().unwrap().extend([
        (
            "Create one.".into(),
            vec![command("one", "New-Item -ItemType File -Path made1.txt")],
        ),
        (
            "Create two.".into(),
            vec![command("two", "New-Item -ItemType File -Path made2.txt")],
        ),
        (
            "Create in the project.".into(),
            vec![command(
                "project",
                &format!("New-Item -ItemType File -Path '{}'", project_file.display()),
            )],
        ),
        (
            "Write f.".into(),
            vec![stub::call(
                "f",
                "write_file",
                &json!({"path":outside.join("f.txt"),"content":"f"}),
            )],
        ),
    ]);
    let prompt = "Create one.";
    let id = access_tiers::paused(&s, &chat, prompt).await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(
        cards[0]["approval"]["operation"]["command_folders"],
        json!([canonicalize(&outside)?])
    );
    access_tiers::approve(&s, &chat, "allow", Some("always")).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    assert!(outside.join("made1.txt").exists());
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("project_write_contained"), "{output}");

    let prompt = "Create two.";
    let id = s.gw.say_turn(&chat, prompt).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    access_tiers::assert_counts(&s, &id, 0, 0)?;
    assert!(outside.join("made2.txt").exists());
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("project_write_contained"), "{output}");

    let id = access_tiers::paused(&s, &chat, "Create in the project.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert!(
        cards[0]["approval"]["operation"]
            .get("command_folders")
            .is_none()
    );
    access_tiers::approve(&s, &chat, "deny", None).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    assert!(!project_file.exists());

    let id = access_tiers::paused(&s, &chat, "Write f.").await?;
    access_tiers::approve(&s, &chat, "deny", None).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
