//! Contained observations: project and allowed folders by real path, nothing else.
use super::super::access_tiers::{self, stub};
use super::*;
use butler_e2e::e2e::{cassette::Cassette, scenario::Access};
use serde_json::json;

#[test]
fn row19_contained_reads() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let f = Fixture::new("WIN-19")?;
    let home = f.setup.sandbox.home.clone();
    let allowed = home.join("work");
    let outside = home.join("outside");
    for dir in [&allowed, &outside, &home.join(".ssh")] {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(f.root.join("p.txt"), "project-marker")?;
    std::fs::write(allowed.join("a.txt"), "allowed-marker")?;
    std::fs::write(allowed.join(".env"), "secret-marker")?;
    std::fs::write(home.join(".ssh/id_rsa"), "credential-marker")?;
    std::fs::write(outside.join("o.txt"), "outside-marker")?;
    setup_complete!(f);
    assert!(command_sandbox::contained_reads_scoped());
    let run = |script: &str| {
        let invocation =
            command_sandbox::login_shell_contained(script, &f.env, &[], &[&f.root, &allowed])
                .unwrap();
        f.launch(&invocation)
    };
    for (script, marker) in [
        (
            "Get-ChildItem | ForEach-Object { $_.Name }".to_owned(),
            "p.txt",
        ),
        (
            format!(
                "Get-ChildItem -LiteralPath {} | Where-Object {{ -not $_.PSIsContainer }} | ForEach-Object {{ $_.Name }}",
                quote(&allowed)
            ),
            "a.txt",
        ),
        (
            format!("Get-Content -LiteralPath {}", quote(&allowed.join("a.txt"))),
            "allowed-marker",
        ),
    ] {
        let output = run(&script);
        assert!(output.status.success(), "{script}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(marker),
            "{script}: {output:?}"
        );
    }
    let read = |path: &Path| {
        format!(
            "$ErrorActionPreference='Stop'; [IO.File]::ReadAllText({})",
            quote(path)
        )
    };
    for script in [
        read(&allowed.join(".env")),
        read(&home.join(".ssh/id_rsa")),
        read(&outside.join("o.txt")),
        "$ErrorActionPreference='Stop'; [IO.File]::WriteAllText('w.txt','x')".to_owned(),
        format!(
            "$ErrorActionPreference='Stop'; [IO.File]::WriteAllText({},'x')",
            quote(&allowed.join("w.txt"))
        ),
    ] {
        let output = run(&script);
        assert!(
            !output.status.success(),
            "escape succeeded: {script}: {output:?}"
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("-marker"),
            "{script}: {output:?}"
        );
        assert_boundary(&script, &output);
    }
    assert!(!f.root.join("w.txt").exists() && !allowed.join("w.txt").exists());
    f.finish();
    Ok(())
}

#[tokio::test]
async fn row20_contained_reads_run_without_cards() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("WIN-20")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let home = setup.sandbox.home.clone();
    let folder = home.join("project");
    let work = home.join("work");
    let outside = home.join("outside");
    for dir in [&folder, &work, &outside] {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(work.join("a.txt"), "allowed-marker")?;
    std::fs::write(outside.join("o.txt"), "outside-marker")?;
    std::fs::write(outside.join("second.txt"), "second-marker")?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    std::fs::write(folder.join("작업 Project").join("p.txt"), "project-marker")?;
    let added =
        s.gw.post("/allowed-folders", json!({"path":work.to_string_lossy()}))
            .await?;
    assert_eq!(added.status, 200, "{}", added.text);
    let read = |command: String, cwd: String| {
        stub::call(
            "read",
            "run_command",
            &json!({"command":command,"cwd":cwd,"summary":"Read","state_effect":"read_only"}),
        )
    };
    // Windows reads outside the project are declared; the text is not parsed.
    let declared = |command: String| {
        stub::call(
            "read",
            "run_command",
            &json!({"command":command,"cwd":".","summary":"Read","state_effect":"read_only",
                "folders":[{"path":outside,"access":"read"}]}),
        )
    };
    let work_text = work.to_string_lossy().into_owned();
    let outside_text = outside.to_string_lossy().into_owned();
    let card_free = [
        (
            "List the project.",
            read(
                "Get-ChildItem | ForEach-Object { $_.Name }".into(),
                ".".into(),
            ),
            "p.txt",
        ),
        (
            "List the allowed folder.",
            read(
                format!("Get-ChildItem -LiteralPath '{work_text}' | ForEach-Object {{ $_.Name }}"),
                work_text.clone(),
            ),
            "a.txt",
        ),
        (
            "Print the user name.",
            read("Write-Output $env:USERNAME".into(), ".".into()),
            r#""exit_code":0"#,
        ),
    ];
    if super::setup_only() {
        super::finish_setup(s).await?;
        server.abort();
        return Ok(());
    }
    for (prompt, step, marker) in card_free {
        script
            .rounds
            .lock()
            .unwrap()
            .insert(prompt.into(), vec![step]);
        let id = s.gw.say_turn(&chat, prompt).await?;
        access_tiers::delivered(&s, &chat, &id).await?;
        access_tiers::assert_counts(&s, &id, 0, 0)?;
        let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
            .await?
            .join("\n");
        assert!(output.contains(marker), "{prompt}: {output}");
        assert!(!output.contains("outside-marker"), "{prompt}: {output}");
    }
    let prompt = "Read in the outside folder.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![read(
            "Get-Content -LiteralPath 'o.txt'".into(),
            outside_text.clone(),
        )],
    );
    let id = access_tiers::paused(&s, &chat, prompt).await?;
    access_tiers::approve(&s, &chat, "allow", None).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    access_tiers::assert_counts(&s, &id, 1, 0)?;
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("outside-marker"), "{output}");
    let prompt = "Read outside from the project.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![declared(format!(
            "Get-Content -LiteralPath '{outside_text}\\o.txt'"
        ))],
    );
    let id = access_tiers::paused(&s, &chat, prompt).await?;
    access_tiers::approve(&s, &chat, "allow", Some("always")).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    access_tiers::assert_counts(&s, &id, 1, 0)?;
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("outside-marker"), "{output}");

    let prompt = "Read the second outside file from the project.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![declared(format!(
            "Get-Content -LiteralPath '{outside_text}\\second.txt'"
        ))],
    );
    let id = s.gw.say_turn(&chat, prompt).await?;
    access_tiers::delivered(&s, &chat, &id).await?;
    access_tiers::assert_counts(&s, &id, 0, 0)?;
    let output = access_tiers::outputs(&s, &chat, &id, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("second-marker"), "{output}");
    s.finish().await?;
    server.abort();
    Ok(())
}
