use super::stub::{self, call};
use super::{approve, assert_counts, delivered, outputs, paused, read};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Setup},
};
use butler_platform::command_sandbox::WINDOWS_SHELL;
use serde_json::json;

const RECURSIVE: &str = if WINDOWS_SHELL {
    "Get-ChildItem -Recurse -Name ."
} else {
    "ls -R ."
};

#[tokio::test]
async fn home_folder_keeps_credentials_and_data_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("APPROVAL-HOME")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_READ_SANDBOX", "unavailable")
        .env("BUTLER_TEST_SECRET_READ_DENIAL", "unavailable");
    let project = setup.sandbox.home.join("proj");
    let credentials = setup.sandbox.home.join(".aws");
    let data_file = setup.sandbox.data.join("carveout.txt");
    let data_parent = setup.sandbox.data.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&project)?;
    std::fs::create_dir_all(&credentials)?;
    std::fs::write(project.join("a.txt"), "home-project-marker")?;
    std::fs::write(credentials.join("credentials"), "aws-key-marker")?;
    std::fs::write(&data_file, "data-marker")?;
    let s = setup.start().await?;
    let chat = "general";
    script.rounds.lock().unwrap().extend([
        ("Read home project.".into(), vec![read("read-project", "~/proj/a.txt")]),
        ("Run home project read.".into(), vec![call("run-project", "run_command",
            &json!({"command":"cat a.txt","cwd":"~/proj","state_effect":"read_only","summary":"Read home project"}))]),
        ("List home.".into(), vec![call("list-home", "list_files", &json!({"root":"~"}))]),
        ("Search home.".into(), vec![call("grep-home", "grep_files",
            &json!({"root":"~","pattern":"aws-key-marker","literal":true}))]),
        ("List home recursively.".into(), vec![call("recursive", "run_command",
            &json!({"command":RECURSIVE,"cwd":"~","state_effect":"read_only","summary":"List home recursively"}))]),
        ("Read cloud key.".into(), vec![call("read-key", "run_command",
            &json!({"command":"cat .aws/credentials","cwd":"~","state_effect":"read_only","summary":"Read cloud key"}))]),
        ("List data parent.".into(), vec![call("list-parent", "list_files",
            &json!({"root":data_parent.to_string_lossy()}))]),
        ("Read data file.".into(), vec![read("read-data", &data_file.to_string_lossy())]),
    ]);
    let added = s.gw.post("/allowed-folders", json!({"path":"~"})).await?;
    assert_eq!(added.status, 200, "{}", added.text);
    for prompt in ["Read home project.", "Run home project read."] {
        let turn = s.gw.say_turn(chat, prompt).await?;
        delivered(&s, chat, &turn).await?;
        assert_counts(&s, &turn, 0, 0)?;
        let output = outputs(&s, chat, &turn, &script, prompt).await?.join("\n");
        assert!(output.contains("home-project-marker"));
    }
    let prompt = "List home.";
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, chat, &turn, &script, prompt).await?.join("\n");
    assert!(output.contains("proj/a.txt"));
    assert!(!output.contains(".aws"));
    let prompt = "Search home.";
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, chat, &turn, &script, prompt).await?.join("\n");
    assert!(!output.contains(".aws/credentials"));
    // Covered by the home grant, these run without a card; the credentials
    // stay out of the output (the lexical guard on this host without a sandbox).
    for prompt in ["List home recursively.", "Read cloud key."] {
        let turn = s.gw.say_turn(chat, prompt).await?;
        delivered(&s, chat, &turn).await?;
        assert_counts(&s, &turn, 0, 0)?;
        let output = outputs(&s, chat, &turn, &script, prompt).await?.join("\n");
        assert!(!output.contains("aws-key-marker"), "{prompt}: {output}");
    }
    let added =
        s.gw.post(
            "/allowed-folders",
            json!({"path":data_parent.to_string_lossy()}),
        )
        .await?;
    assert_eq!(added.status, 200, "{}", added.text);
    let prompt = "List data parent.";
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, chat, &turn, &script, prompt).await?.join("\n");
    assert!(!output.contains("carveout.txt"));
    let turn = paused(&s, chat, "Read data file.").await?;
    approve(&s, chat, "deny", None).await?;
    delivered(&s, chat, &turn).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn home_folder_asks_before_startup_files() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("APPROVAL-HOME-STARTUP")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = setup.sandbox.home.clone();
    let data = setup.sandbox.data.clone();
    let s = setup.start().await?;
    let chat = "general";
    script.rounds.lock().unwrap().extend([
        (
            "Write home note.".into(),
            vec![call(
                "note",
                "write_file",
                &json!({"path":"~/note.txt","content":"home-note"}),
            )],
        ),
        (
            "Write shell startup.".into(),
            vec![call(
                "zshrc",
                "write_file",
                &json!({"path":"~/.zshrc","content":"startup-marker"}),
            )],
        ),
    ]);
    let added = s.gw.post("/allowed-folders", json!({"path":"~"})).await?;
    assert_eq!(added.status, 200, "{}", added.text);
    let turn = s.gw.say_turn(chat, "Write home note.").await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    assert_eq!(std::fs::read_to_string(home.join("note.txt"))?, "home-note");
    let turn = paused(&s, chat, "Write shell startup.").await?;
    assert!(!home.join(".zshrc").exists());
    use butler_platform::command_sandbox::{self, ShellAccess};
    if command_sandbox::secret_reads_deniable() {
        std::fs::create_dir_all(data.join("bin"))?;
        let environment = [
            ("HOME".into(), home.display().to_string()),
            ("BUTLER_DATA".into(), data.display().to_string()),
        ]
        .into();
        let shell = command_sandbox::login_shell(
            r#"printf planted > "$BUTLER_DATA/bin/git""#,
            ShellAccess::Full,
            &environment,
        )
        .unwrap();
        let sandboxed = command_sandbox::deny_secret_reads(shell, &environment, None).unwrap();
        let output = std::process::Command::new(sandboxed.program)
            .args(sandboxed.arguments)
            .current_dir(&home)
            .env_clear()
            .envs(&environment)
            .output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success()
                && stderr
                    .to_ascii_lowercase()
                    .contains("operation not permitted"),
            "{stderr}"
        );
    }
    approve(&s, chat, "allow", None).await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 1, 0)?;
    assert_eq!(
        std::fs::read_to_string(home.join(".zshrc"))?,
        "startup-marker"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}
