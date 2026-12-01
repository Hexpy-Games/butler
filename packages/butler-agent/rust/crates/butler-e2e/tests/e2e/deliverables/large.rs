use super::*;
use butler_platform::{data_paths::MESSAGE_FILES, secure_fs};
use std::{fs, time::Duration};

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
        .set_len(10 * 1024 * 1024 + 1)?;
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
