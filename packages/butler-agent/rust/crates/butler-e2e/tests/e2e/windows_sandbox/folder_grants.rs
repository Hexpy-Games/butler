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

/// A contained command in a granted folder can link inside it but cannot
/// create a junction to a folder the container cannot write (MS15-090 rule).
#[tokio::test]
async fn row22_granted_command_cannot_junction_outside() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("WIN-22")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = &setup.sandbox.home;
    let folder = home.join("project");
    let granted = home.join("granted");
    let out = home.join("out");
    for dir in [&folder, &granted.join("sub"), &out] {
        std::fs::create_dir_all(dir)?;
    }
    // Targets live in script content: a contained program can compute any path.
    for (name, target) in [("j3", granted.join("sub")), ("j2", out.clone())] {
        std::fs::write(
            granted.join(format!("{name}.cmd")),
            format!("@echo off\r\nmklink /J {name} \"{}\"\r\n", target.display()),
        )?;
    }
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    if super::setup_only() {
        super::finish_setup(s).await?;
        server.abort();
        return Ok(());
    }
    let command = |id: &str, file: &str| {
        stub::call(
            id,
            "run_command",
            &json!({"command":format!("cmd /c {file}"),"cwd":granted,"summary":"Run","state_effect":"mutation"}),
        )
    };
    script.rounds.lock().unwrap().extend([
        ("Link inside.".into(), vec![command("inside", "j3.cmd")]),
        ("Link outside.".into(), vec![command("outside", "j2.cmd")]),
    ]);

    // Control: the same script form creates a junction inside the grant.
    let prompt = "Link inside.";
    let id = access_tiers::paused(&s, &chat, prompt).await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(
        cards[0]["approval"]["operation"]["command_folders"],
        json!([canonicalize(&granted)?])
    );
    access_tiers::approve(&s, &chat, "allow", Some("always")).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("project_write_contained"), "{output}");
    assert!(
        std::fs::symlink_metadata(granted.join("j3"))?
            .file_type()
            .is_symlink(),
        "control junction inside the grant was not created: {output}"
    );

    // Proof: the covered command runs contained and the OS refuses the junction.
    let prompt = "Link outside.";
    let id = s.gw.say_turn(&chat, prompt).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    access_tiers::assert_counts(&s, &id, 0, 0)?;
    let raw = access_tiers::outputs(&s, &chat, &id, &script, prompt).await?;
    assert_eq!(raw.len(), 1, "{raw:?}");
    let output = &raw[0];
    eprintln!("WIN-22 junction to OUT: {output}");
    let value: serde_json::Value = serde_json::from_str(output)?;
    let body = value
        .get("output")
        .filter(|v| v.is_object())
        .unwrap_or(&value);
    assert_eq!(body["sandbox"], "project_write_contained", "{output}");
    let code = body["exit_code"]
        .as_i64()
        .and_then(|code| i32::try_from(code).ok());
    assert!(
        code.is_some_and(|code| code != 0)
            && !command_sandbox::isolation_failure_exit(code)
            && !command_sandbox::execution_failure_exit(code)
            && !command_sandbox::execution_timeout_exit(code),
        "mklink to OUT did not fail as a command: {output}"
    );
    assert!(
        !std::fs::symlink_metadata(granted.join("j2"))
            .is_ok_and(|metadata| metadata.file_type().is_symlink()),
        "a contained command created a junction to an unwritable folder: {output}"
    );
    assert_eq!(std::fs::read_dir(&out)?.count(), 0, "{output}");
    s.finish().await?;
    server.abort();
    Ok(())
}
