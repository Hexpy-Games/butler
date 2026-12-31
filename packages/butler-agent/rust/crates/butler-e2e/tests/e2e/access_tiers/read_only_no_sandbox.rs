use super::stub::{self, call};
use super::{assert_counts, delivered, outputs};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Setup},
};
use butler_platform::command_sandbox::WINDOWS_SHELL;
use serde_json::json;

#[tokio::test]
async fn read_only_pipeline_without_read_sandbox() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("APPROVAL-READ-PIPELINE")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
        .env("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable");
    let parent = setup.sandbox.home.join("project");
    std::fs::create_dir(&parent)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let project = parent.join("작업 Project");
    std::fs::create_dir(project.join("src"))?;
    std::fs::write(project.join("src/a.txt"), "marker")?;
    std::fs::write(project.join("a.txt"), "marker")?;
    std::fs::write(project.join("a.tmp"), "keep")?;
    std::fs::write(project.join(".env"), "secret-env-marker")?;
    for (id, prompt, command, marker) in [
        (
            "grep",
            "Count matching lines.",
            if WINDOWS_SHELL {
                "sls marker src/a.txt | Measure-Object"
            } else {
                "grep -n marker src/a.txt | wc -l"
            },
            "1",
        ),
        (
            "cat",
            "Read the first line.",
            if WINDOWS_SHELL {
                "gc a.txt | Select-Object -First 1"
            } else {
                "cat a.txt | head -1"
            },
            "marker",
        ),
    ] {
        script.rounds.lock().unwrap().insert(
            prompt.into(),
            vec![call(
                id,
                "run_command",
                &json!({"command":command,"summary":prompt,"state_effect":"read_only"}),
            )],
        );
        let turn = s.gw.say_turn(&chat, prompt).await?;
        delivered(&s, &chat, &turn).await?;
        assert_counts(&s, &turn, 0, 0)?;
        assert!(
            outputs(&s, &chat, &turn, &script, prompt)
                .await?
                .iter()
                .any(|output| output.contains(marker))
        );
    }
    let prompt = "Read the env file.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "env",
            "run_command",
            &json!({
                "command": if WINDOWS_SHELL { "gc .env" } else { "cat .env" },
                "summary": prompt,
                "state_effect": "read_only",
            }),
        )],
    );
    // Without a read sandbox the lexical guard refuses the secret; no card.
    let turn = s.gw.say_turn(&chat, prompt).await?;
    delivered(&s, &chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, &chat, &turn, &script, prompt).await?;
    assert!(
        output
            .iter()
            .any(|output| output.contains("protected_path")),
        "{output:?}"
    );
    assert!(
        output
            .iter()
            .all(|output| !output.contains("secret-env-marker"))
    );
    // A command labelled read-only runs uncontained in Auto on this host.
    let prompt = "Delete temporary files.";
    let delete = if WINDOWS_SHELL {
        "Remove-Item *.tmp"
    } else {
        "find . -name '*.tmp' -delete"
    };
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "delete",
            "run_command",
            &json!({"command":delete,"summary":prompt,"state_effect":"read_only"}),
        )],
    );
    let turn = s.gw.say_turn(&chat, prompt).await?;
    delivered(&s, &chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    assert!(!project.join("a.tmp").exists());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn read_only_turn_refuses_uncontained_commands() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("APPROVAL-READ-PIPELINE")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
        .env("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable");
    let parent = setup.sandbox.home.join("project");
    std::fs::create_dir(&parent)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let project = parent.join("작업 Project");
    let reply =
        s.gw.patch(
            &format!("/sessions/{chat}/controls"),
            json!({"access_mode":"read_only"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    for (prompt, args, file) in [
        (
            "Write one.",
            json!({"command":"echo x > one.txt","summary":"Write one","state_effect":"read_only","sandbox":"none"}),
            "one.txt",
        ),
        (
            "Write two.",
            json!({"command":"echo x > two.txt","summary":"Write two","state_effect":"read_only"}),
            "two.txt",
        ),
    ] {
        script
            .rounds
            .lock()
            .unwrap()
            .insert(prompt.into(), vec![call(prompt, "run_command", &args)]);
        let turn = s.gw.say_turn(&chat, prompt).await?;
        delivered(&s, &chat, &turn).await?;
        assert_counts(&s, &turn, 0, 0)?;
        assert!(!project.join(file).exists(), "{file} was written");
        let output = outputs(&s, &chat, &turn, &script, prompt).await?;
        assert!(
            output
                .iter()
                .any(|output| output.contains(r#""code":"read_only""#)),
            "{output:?}"
        );
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
