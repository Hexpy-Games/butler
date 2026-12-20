//! Absolute paths outside a general chat's own folder, through model tool rounds.
use super::capability_stub::{self as provider, Case};
use butler_e2e::e2e::{
    HarnessError,
    gateway::turn_state,
    scenario::{Access, Setup},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// In 모두 확인, index 2's "이 대화에서 계속 허용" saves this chat's write grant for Desktop;
/// these later writes and edits reach Desktop (directly, or through the `link` alias) and run without a card.
const COVERED: [usize; 4] = [3, 8, 11, 12];

fn cases(home: &Path, installation: &Path) -> Vec<Case> {
    let case = |tool, args| Case {
        tool,
        args,
        refused: false,
    };
    vec![
        case(
            "list_files",
            json!({"root":home.join("Downloads"),"max_depth":1,"max_results":1000}),
        ),
        case(
            "read_file",
            json!({"requests":[{"path":home.join("Documents/보고서.txt")}]}),
        ),
        case(
            "write_file",
            json!({"path":home.join("Desktop/새 파일.txt"),"content":"처음 내용\n","overwrite":false}),
        ),
        case(
            "edit_file",
            json!({"path":home.join("Desktop/새 파일.txt"),"old_text":"처음 내용","new_text":"수정 내용"}),
        ),
        case(
            "read_file",
            json!({"requests":[{"path":home.join("Desktop/새 파일.txt"),"max_bytes":5}]}),
        ),
        case(
            "list_files",
            json!({"root":home.join("Downloads"),"max_results":1}),
        ),
        case(
            "write_file",
            json!({"path":home.join(".ssh/fixture.key"),"content":"OS accessible fixture"}),
        ),
        case(
            "write_file",
            json!({"path":"../../../Downloads/relative.txt","content":"relative parent"}),
        ),
        case(
            "write_file",
            json!({"path":"link/linked.txt","content":"symlink parent"}),
        ),
        case(
            "write_file",
            json!({"path":installation.join("resources/ordinary.txt"),"content":"OS accessible installation"}),
        ),
        case(
            "grep_files",
            json!({"root":home.join("Documents"),"pattern":"문서","literal":true}),
        ),
        case(
            "write_file",
            json!({"path":home.join("Desktop/new/sub/file.txt"),"content":"nested creation","create_parents":true}),
        ),
        case(
            "edit_file",
            json!({"path":"link/linked.txt","old_text":"symlink parent","new_text":"symlink edited"}),
        ),
        case(
            "read_file",
            json!({"requests":[{"path":"link/linked.txt"}]}),
        ),
        case("list_files", json!({"root":"link","max_depth":1})),
    ]
}

/// Where a path outside the data folder really leads when its spelling (a
/// link or alias on the way) names another place: the deepest existing
/// parent resolved by the OS.
fn escaped(data: &Path, path: &str) -> Option<PathBuf> {
    let lexical = butler_platform::tool_paths::resolve(data, path).ok()?;
    let (mut existing, mut missing) = (lexical.as_path(), Vec::new());
    let real = loop {
        if let Ok(real) = butler_platform::secure_fs::canonicalize(existing) {
            break real;
        }
        missing.push(existing.file_name()?);
        existing = existing.parent()?;
    };
    let real = missing
        .into_iter()
        .rev()
        .fold(real, |path, name| path.join(name));
    let data = butler_platform::secure_fs::canonicalize(data).ok()?;
    (!butler_platform::secure_fs::path_is_within(&real, &data) && real != lexical).then_some(real)
}

pub(super) async fn approve(
    s: &butler_e2e::e2e::scenario::Scenario,
    id: &str,
    case: &Case,
    script: &provider::Script,
) -> Result<(), HarnessError> {
    let turn =
        s.gw.wait_turn(
            "general",
            id,
            &["waiting_for_form", "delivered", "failed"],
            Duration::from_secs(15),
        )
        .await?;
    assert_eq!(
        turn_state(&turn),
        "waiting_for_form",
        "Exact file operation must request approval"
    );
    assert!(
        script.result.lock().unwrap().is_none(),
        "No file result before approval"
    );
    if case.tool == "write_file" {
        let path = s
            .sandbox
            .chat_folder("general")?
            .join(case.args["path"].as_str().unwrap());
        assert!(!path.exists(), "No write before approval");
    }
    let cards = s.gw.approval_requests("general").await?;
    let card = cards
        .iter()
        .find(|c| c["source_turn_id"] == id)
        .expect("parent conversation card");
    if case.tool != "run_command" {
        assert_eq!(card["executable"], case.tool);
    }
    // A path whose link or alias leads elsewhere shows where it leads.
    let observed = |path: &str| -> Result<PathBuf, HarnessError> {
        Ok(match escaped(&s.sandbox.chat_folder("general")?, path) {
            Some(real) => real,
            None => s
                .sandbox
                .chat_folder("general")?
                .join(butler_platform::tool_paths::parse(
                    &s.sandbox.chat_folder("general")?,
                    path,
                )?),
        })
    };
    let paths = if case.tool == "run_command" {
        json!([case.args["command"]])
    } else if case.tool == "read_file" {
        json!(
            case.args["requests"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| observed(r["path"].as_str().unwrap()))
                .collect::<Result<Vec<_>, _>>()?
        )
    } else if matches!(case.tool, "list_files" | "grep_files") {
        json!([observed(case.args["root"].as_str().unwrap())?])
    } else if let Some(real) = escaped(
        &s.sandbox.chat_folder("general")?,
        case.args["path"].as_str().unwrap(),
    ) {
        json!([real])
    } else {
        // Outside targets show the real path that is checked and written:
        // `..` resolved, native separators.
        let native = |path: &Path| path.components().collect::<PathBuf>();
        let path = case.args["path"].as_str().unwrap();
        json!([match path.strip_prefix("../../../") {
            Some(rest) => native(&s.sandbox.home.join(rest)),
            None if Path::new(path).is_absolute() => native(Path::new(path)),
            None => PathBuf::from(path),
        }])
    };
    assert_eq!(
        card["approval"]["examples"], paths,
        "Exact operation path is visible"
    );
    let reply =
        s.gw.post(
            &format!(
                "/authority-requests/{}/allow?session_id=general",
                card["request_ref"].as_str().unwrap()
            ),
            json!({"scope":if case.tool == "write_file" { "conversation" } else { "once" }}),
        )
        .await?;
    assert_eq!(reply.status, 202);
    Ok(())
}

fn verify(
    home: &Path,
    installation: &Path,
    index: usize,
    output: &Value,
) -> Result<(), HarnessError> {
    assert!(
        output["ok"] == true || output["exit_code"] == 0,
        "Fixture file operation refused: {output}"
    );
    match index {
        0 => {
            let files = output["files"].as_array().unwrap();
            assert_eq!(files.len(), 2);
            assert_eq!(output["truncated"], false);
            assert_eq!(output["files_considered"], 2);
            assert!(
                files
                    .iter()
                    .all(|f| Path::new(f["path"].as_str().unwrap()).is_absolute())
            );
        }
        1 => {
            assert_eq!(output["files_read"], 1);
            assert_eq!(output["files"][0]["content"], "문서 내용");
        }
        2 => assert_eq!(
            std::fs::read_to_string(home.join("Desktop/새 파일.txt"))?,
            "처음 내용\n"
        ),
        3 => assert_eq!(
            std::fs::read_to_string(home.join("Desktop/새 파일.txt"))?,
            "수정 내용\n"
        ),
        4 | 5 => {
            assert_eq!(output["truncated"], true);
            assert!(output["next_cursor"].is_string());
        }
        6 => assert_eq!(
            std::fs::read_to_string(home.join(".ssh/fixture.key"))?,
            "OS accessible fixture"
        ),
        7 => assert_eq!(
            std::fs::read_to_string(home.join("Downloads/relative.txt"))?,
            "relative parent"
        ),
        8 => assert_eq!(
            std::fs::read_to_string(home.join("Desktop/linked.txt"))?,
            "symlink parent"
        ),
        9 => assert_eq!(
            std::fs::read_to_string(installation.join("resources/ordinary.txt"))?,
            "OS accessible installation"
        ),
        10 => {
            assert_eq!(output["matches"].as_array().unwrap().len(), 1);
            assert_eq!(output["truncated"], false);
            assert!(Path::new(output["matches"][0]["path"].as_str().unwrap()).is_absolute());
        }
        11 => {
            assert_eq!(
                std::fs::read_to_string(home.join("Desktop/new/sub/file.txt"))?,
                "nested creation"
            );
        }
        12 => assert_eq!(
            std::fs::read_to_string(home.join("Desktop/linked.txt"))?,
            "symlink edited"
        ),
        13 => assert_eq!(output["files"][0]["content"], "symlink edited"),
        14 => assert!(
            output["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|file| file["path"].as_str().unwrap().ends_with("linked.txt")),
            "{output}"
        ),
        15 => {
            assert!(!home.join("Downloads/보고서.txt").exists());
            assert_eq!(
                std::fs::read_to_string(home.join("Downloads/moved.txt"))?,
                "download"
            );
            assert_eq!(output["output_presentation"]["truncated"], false);
        }
        _ => panic!("unknown case"),
    }
    Ok(())
}

async fn run(access: Access) -> Result<(), HarnessError> {
    let mut setup = Setup::mutates_installation("ABSOLUTE-FILE-TOOLS")?;
    setup.sandbox.data = setup.sandbox.home.join(".butler");
    for directory in [
        ".butler",
        "Downloads",
        "Documents",
        "Desktop",
        ".ssh",
        "AppData/Local",
        "AppData/Roaming",
    ] {
        std::fs::create_dir_all(setup.sandbox.home.join(directory))?;
    }
    std::fs::write(setup.sandbox.home.join("Downloads/보고서.txt"), "download")?;
    std::fs::write(setup.sandbox.home.join("Downloads/사진.png"), "image")?;
    std::fs::write(setup.sandbox.home.join("Documents/보고서.txt"), "문서 내용")?;
    let home = setup.sandbox.home.clone();
    let installation = setup.sandbox.install.clone();
    butler_platform::secure_fs::fixture_links::directory_alias(
        &home.join("Desktop"),
        &setup.sandbox.chat_folder("general")?.join("link"),
    )?;
    let (url, script, server) = provider::start(cases(&home, &installation)[0].clone()).await?;
    let s = setup
        .stub_cassette(super::observation_stub::cassette()?)
        .access(access)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        // Use the installed App's module environment, not the CI console's.
        .env("PSModulePath", "")
        .env("BUTLER_DEBUG_COMMAND_TIMINGS", "1")
        .env("USERPROFILE", home.display().to_string())
        .env(
            "LOCALAPPDATA",
            home.join("AppData/Local").display().to_string(),
        )
        .env(
            "APPDATA",
            home.join("AppData/Roaming").display().to_string(),
        )
        .env("BUTLER_SECRET_STORE", "file")
        .env("BUTLER_PLATFORM_SYSTEM_SECRETS", "0")
        .env("BUTLER_APP_DISABLE_SHELL_REGISTRATION", "1")
        .start()
        .await?;
    let mut items = cases(&home, &installation);
    let src = home.join("Downloads/보고서.txt");
    let dst = home.join("Downloads/moved.txt");
    let command = if butler_platform::command_sandbox::POSIX_SHELL {
        format!("mv '{}' '{}'", src.display(), dst.display())
    } else {
        format!(
            "powershell.exe -NoProfile -NonInteractive -Command \"Move-Item -LiteralPath '{}' -Destination '{}'\"",
            src.display(),
            dst.display()
        )
    };
    // Full Access runs the move uncontained everywhere. Ask Always needs the declared
    // write folder granted, which Linux without mount namespaces never does.
    if access == Access::FullAccess || butler_platform::command_sandbox::folder_write_available() {
        items.push(Case {
            tool: "run_command",
            refused: false,
            args: json!({
                "command": command,
                "folders": [{"path": home.join("Downloads"), "access": "write"}],
                "state_effect": "mutation", "summary": "파일 이동", "output_mode": "full"
            }),
        });
    }
    for (index, case) in items.iter().enumerate() {
        script.select(case.clone());
        let accepted = s.gw.say("general", provider::PROMPT).await?;
        let id = s.gw.accepted_turn(&accepted).await?;
        if access == Access::AskAlways && !COVERED.contains(&index) {
            approve(&s, &id, case, &script).await?;
        }
        let terminal =
            s.gw.wait_terminal("general", &id, Duration::from_secs(15))
                .await;
        if terminal.is_err() {
            super::log_approval_timeout_diagnostics(&s, "general", &id).await?;
        }
        let turn = terminal?;
        assert_eq!(turn_state(&turn), "delivered");
        let (output, elapsed) = script
            .result
            .lock()
            .unwrap()
            .clone()
            .expect("model receives tool result");
        verify(&home, &installation, index, &output)?;
        let view = s.gw.get("/session-view?session_id=general").await?;
        let rows = view.data()["latest_turn"]["progress"]["safe_progress_rows"]
            .as_array()
            .unwrap()
            .clone();
        let row = rows
            .iter()
            .find(|row| row["safe_tool_name"] == case.tool)
            .unwrap();
        let target = if case.tool == "read_file" {
            &case.args["requests"][0]["path"]
        } else if matches!(case.tool, "list_files" | "grep_files") {
            &case.args["root"]
        } else if case.tool == "run_command" {
            &case.args["command"]
        } else {
            &case.args["path"]
        };
        assert_eq!(
            row["safe_input_label"], *target,
            "Exact tool target survives projection"
        );
        if matches!(case.tool, "write_file" | "edit_file") {
            let messages = s.gw.messages("general").await?;
            let answer = messages
                .iter()
                .rev()
                .find(|m| m["role"] == "assistant")
                .unwrap();
            let changed = answer["changed_files"].as_array().unwrap();
            assert_eq!(changed.len(), 1, "Committed file must surface: {answer}");
            // Credential-named files are never offered for download; withheld
            // by policy, they are not reported as unavailable attachments.
            let credential = Path::new(target.as_str().unwrap())
                .components()
                .any(|part| {
                    butler_platform::secure_fs::secret_name(&part.as_os_str().to_string_lossy())
                });
            if credential {
                assert!(answer.get("artifacts").is_none(), "{answer}");
                assert!(
                    !answer["limitation_codes"]
                        .as_array()
                        .is_some_and(|codes| codes.contains(&json!("message_file_unavailable"))),
                    "A withheld file is not an unavailable attachment: {answer}"
                );
            } else {
                let attachments = answer["attachments"].as_array().unwrap();
                assert_eq!(
                    attachments.len(),
                    1,
                    "Committed file must be downloadable: {answer}"
                );
                assert!(attachments[0]["file_id"].is_string());
                assert!(attachments[0]["url"].is_string());
                assert!(answer.get("artifacts").is_none(), "{answer}");
            }
        }
        butler_e2e::assert_wall_clock_budget!(elapsed, Duration::from_secs(5), case.tool);
        eprintln!(
            "ABSOLUTE-FILES {access:?} {} {:.1}ms",
            case.tool,
            elapsed.as_secs_f64() * 1000.
        );
        if let Some(cursor) = output["next_cursor"].as_str() {
            let mut continued = case.clone();
            continued.args["cursor"] = json!(cursor);
            script.select(continued.clone());
            let accepted = s.gw.say("general", provider::PROMPT).await?;
            let id = s.gw.accepted_turn(&accepted).await?;
            if access == Access::AskAlways {
                approve(&s, &id, &continued, &script).await?;
            }
            let terminal =
                s.gw.wait_terminal("general", &id, Duration::from_secs(15))
                    .await;
            if terminal.is_err() {
                super::log_approval_timeout_diagnostics(&s, "general", &id).await?;
            }
            terminal?;
            let (next, elapsed) = script.result.lock().unwrap().clone().unwrap();
            assert_eq!(next["ok"], true);
            assert_ne!(next["error"], "invalid_cursor");
            if index == 5 {
                assert_ne!(next["files"][0]["path"], output["files"][0]["path"]);
            }
            butler_e2e::assert_wall_clock_budget!(
                elapsed,
                Duration::from_secs(5),
                "absolute continuation"
            );
        }
    }
    if access == Access::FullAccess {
        assert_eq!(
            s.gw.approval_requests("general").await?,
            [] as [serde_json::Value; 0]
        );
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn absolute_file_tools_outside_data_workspace_in_both_access_modes()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    for access in [Access::FullAccess, Access::AskAlways] {
        run(access).await?;
    }
    Ok(())
}
