use super::*;
use butler_e2e::e2e::scenario::Access;
use butler_platform::{data_paths::MESSAGE_FILES, secure_fs};
use reqwest::Method;
use std::{fs, time::Duration};

#[tokio::test]
async fn leftover_command_outputs_are_removed_at_start() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("COMMAND-OUTPUT-LEFTOVERS")?;
    let sandbox = setup.sandbox.data.join("sandbox");
    let publishing = sandbox.join("output-publish");
    let leftover = publishing.join("left");
    fs::create_dir_all(&leftover)?;
    fs::write(leftover.join("0"), b"leftover")?;
    let keep = sandbox.join("keep");
    fs::create_dir(&keep)?;
    let keep_file = keep.join("file.txt");
    fs::write(&keep_file, b"keep")?;
    let outside = setup.sandbox.root.join("outside");
    let outside_file = outside.join("file.txt");
    if secure_fs::NO_FOLLOW {
        fs::create_dir(&outside)?;
        fs::write(&outside_file, b"outside")?;
        secure_fs::symlink(&outside, &publishing.join("link"))?;
    }

    let s = setup.start().await?;
    handoff::wait_for(|| {
        fs::read_dir(&publishing).is_ok_and(|mut entries| entries.next().is_none())
    })
    .await;
    assert_eq!(fs::read(keep_file)?, b"keep");
    if secure_fs::NO_FOLLOW {
        assert_eq!(fs::read(outside_file)?, b"outside");
    }
    s.finish().await?;
    Ok(())
}

#[tokio::test]
async fn over_limit_changed_file_is_left_out_of_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("DELIVERABLE-OVER-LIMIT")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let release = setup.sandbox.root.join("attach-release");
    let setup = setup
        .env("BUTLER_E2E_HOLD_POINT", "message_attachment")
        .env("BUTLER_E2E_HOLD_RELEASE", release.to_str().unwrap());
    let prompt = "Write two files.";
    *script.prompt.lock().unwrap() = prompt.into();
    *script.steps.lock().unwrap() = [
        write("a-sibling.md", "Sibling bytes"),
        write("b-large.txt", "x"),
        done(),
    ]
    .into();
    let s = setup.start().await?;
    let accepted = s.gw.say("general", prompt).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    handoff::wait_for(|| release.with_extension("held").exists()).await;
    fs::OpenOptions::new()
        .write(true)
        .open(s.sandbox.chat_folder("general")?.join("b-large.txt"))?
        .set_len(butler_platform::secure_fs::MAX_RESULT_FILE_BYTES + 1)?;
    fs::write(&release, "release")?;
    let turn =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let message = last(&s).await?;
    assert_eq!(message["text"], "Done.", "{message}");
    let attachments = message["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1, "{message}");
    assert_eq!(
        s.gw.get(attachments[0]["url"].as_str().unwrap())
            .await?
            .text,
        "Sibling bytes"
    );
    assert!(
        !message["limitation_codes"]
            .as_array()
            .is_some_and(|codes| codes.contains(&json!("message_file_unavailable"))),
        "{message}"
    );
    assert_eq!(
        message["changed_files"].as_array().unwrap().len(),
        2,
        "{message}"
    );

    let directory = s.sandbox.data.join(MESSAGE_FILES);
    let stored = || -> std::io::Result<_> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                let metadata = entry.metadata()?;
                files.push((
                    entry.file_name(),
                    secure_fs::identity(&metadata),
                    metadata.len(),
                ));
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(files)
    };
    let before = stored()?;
    for poll in 0..5 {
        if poll > 0 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        assert_eq!(
            s.gw.get("/turns?chat_id=general&limit=200").await?.status,
            200
        );
        assert_eq!(
            s.gw.get("/messages?chat_id=general&limit=200")
                .await?
                .status,
            200
        );
        assert_eq!(stored()?, before);
    }
    for entry in fs::read_dir(&directory)? {
        assert!(
            !entry?
                .file_name()
                .to_string_lossy()
                .starts_with(".artifact-staging-")
        );
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn large_results_deliver_and_a_full_delivery_space_is_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("DELIVERABLE-LARGE-RESULTS")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let folder = setup.sandbox.chat_folder("general")?;
    let max = secure_fs::MAX_RESULT_FILE_BYTES;
    fs::File::create(folder.join("movie.mp4"))?.set_len(max)?;
    fs::File::create(folder.join("over.bin"))?.set_len(max + 1)?;
    let mut parts = Vec::new();
    for n in 0..6 {
        let path = format!("part-{n}.bin");
        fs::File::create(folder.join(&path))?.set_len(max)?;
        parts.push(json!({"path":path}));
    }
    let s = setup.start().await?;
    *script.steps.lock().unwrap() = [deliver("movie.mp4", "Movie"), done()].into();
    let (_, turn) = run_turn(&s, &script, "Deliver the movie.").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let message = last(&s).await?;
    let attachments = message["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1, "{message}");
    assert_eq!(attachments[0]["size_bytes"], max);
    let response =
        s.gw.raw(
            Method::GET,
            attachments[0]["url"].as_str().unwrap(),
            &[("range", "bytes=-1")],
        )
        .await?;
    assert_eq!(response.status(), 206);

    *script.steps.lock().unwrap() = [deliver("over.bin", "Large file"), done()].into();
    let (_, turn) = run_turn(&s, &script, "Deliver the large file.").await?;
    let outputs = stub::tool_outputs(&script);
    assert_eq!(outputs.last().unwrap()["error"], "deliver_file_unavailable");
    assert_eq!(turn["state"], "delivered", "{turn}");
    let message = last(&s).await?;
    assert!(message.get("attachments").is_none(), "{message}");

    *script.steps.lock().unwrap() = [
        call("deliver_files", json!({"files":parts})),
        deliver("part-0.bin", "Part"),
        done(),
    ]
    .into();
    let (_, turn) = run_turn(&s, &script, "Deliver the parts.").await?;
    let outputs = stub::tool_outputs(&script);
    let refused = &outputs[outputs.len() - 2];
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"], "deliver_space_full");
    assert_eq!(refused["needed_bytes"], 6 * max);
    assert!(refused["available_bytes"].as_u64().unwrap() < 6 * max);
    assert_eq!(outputs.last().unwrap()["ok"], true);
    assert_eq!(turn["state"], "delivered", "{turn}");
    let message = last(&s).await?;
    assert_eq!(
        message["attachments"].as_array().unwrap().len(),
        1,
        "{message}"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn command_outputs_over_the_total_are_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (access, state_effect) in [
        (Access::FullAccess, "read_only"),
        (Access::FullAccess, "mutation"),
    ] {
        let (url, script, server) = stub::start().await?;
        let setup = Setup::new("COMMAND-OUTPUT-TOTAL")?
            .access(access)
            .stub_cassette(Cassette::load("TOOL-01")?)
            .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
        let folder = setup.sandbox.chat_folder("general")?;
        let paths: Vec<_> = (0..12).map(|n| format!("out-{n}.bin")).collect();
        for path in &paths {
            fs::File::create(folder.join(path))?.set_len(22 * 1024 * 1024)?;
        }
        let s = setup.start().await?;
        let published = s.sandbox.data.join("artifacts/generated/published");
        let staging = s.sandbox.data.join("sandbox/output-publish");
        *script.steps.lock().unwrap() = [
            call(
                "run_command",
                json!({"command":"echo finished", "summary":"List command outputs",
                    "state_effect":state_effect, "output_paths":paths}),
            ),
            done(),
        ]
        .into();
        run_turn(&s, &script, "List all twelve outputs.").await?;
        let outputs = stub::tool_outputs(&script);
        let result = outputs.last().unwrap();
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(result["exit_code"], 0, "{result}");
        assert!(result["stdout"].as_str().unwrap().contains("finished"));
        assert_eq!(
            result["artifact_publication"]["error"]["code"], "deliver_space_full",
            "{result}"
        );
        let message = last(&s).await?;
        assert!(message.get("attachments").is_none(), "{message}");
        assert!(!published.exists() || fs::read_dir(&published)?.next().is_none());
        assert!(!staging.exists() || fs::read_dir(&staging)?.next().is_none());

        *script.steps.lock().unwrap() = [
            call(
                "run_command",
                json!({"command":"echo finished", "summary":"List command outputs",
                    "state_effect":state_effect, "output_paths":paths[..11]}),
            ),
            done(),
        ]
        .into();
        run_turn(&s, &script, "List the first eleven outputs.").await?;
        let outputs = stub::tool_outputs(&script);
        let result = outputs.last().unwrap();
        assert_eq!(result["artifact_publication"]["ok"], true, "{result}");
        assert_eq!(result["artifact_publication"]["published"], 11, "{result}");
        assert!(!staging.exists() || fs::read_dir(&staging)?.next().is_none());
        s.finish().await?;
        server.abort();
    }
    Ok(())
}
