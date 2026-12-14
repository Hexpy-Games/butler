// test-category: security
//! The lexical ledger guard names the ledger tool for commands run without a sandbox.
use super::unsandboxed_scope::{Form, SECRET, command_body, setup, submit};
use super::{approve, delivered, outputs};
use butler_e2e::e2e::{HarnessError, scenario::Access};

#[tokio::test]
async fn ledger_refusals_name_the_next_step() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, script, server) = setup(Access::FullAccess, true).await?;
    let project = s.sandbox.home.join("proj/작업 Project");
    let records = project.join(".project-ledger/records.json");
    std::fs::create_dir_all(records.parent().unwrap())?;
    std::fs::write(&records, SECRET)?;
    let python = if butler_platform::command_sandbox::POSIX_SHELL {
        "python3"
    } else {
        "python"
    };
    let mut cases = vec![
        (
            "ledger-read",
            "cat .project-ledger/records.json".into(),
            "read_only",
            Some("project_ledger_show"),
        ),
        (
            "ledger-write",
            "echo changed > .project-ledger/records.json".into(),
            "mutation",
            Some("project-ledger record update"),
        ),
        (
            "subprocess-word",
            format!("{python} -B -c \"import subprocess; print('bg-ok')\""),
            "read_only",
            None,
        ),
    ];
    if butler_platform::command_sandbox::POSIX_SHELL {
        cases.push((
            "background",
            format!("{python} -B -c \"print('bg-ok')\" & wait"),
            "read_only",
            None,
        ));
    }
    for (name, command, effect, expectation) in cases {
        let form = Form {
            command,
            cwd: ".".into(),
        };
        let (turn, state) = submit(&s, &chat, &script, name, &form, effect).await?;
        if state["state"] == "waiting_for_form" {
            approve(&s, &chat, "allow", None).await?;
        }
        delivered(&s, &chat, &turn).await?;
        let values = outputs(&s, &chat, &turn, &script, name).await?;
        assert_eq!(values.len(), 1, "{name}");
        let output = values.join("\n");
        let value = serde_json::from_str(&values[0])?;
        let body = command_body(&value);
        if let Some(expectation) = expectation {
            assert_eq!(body["ok"], false, "{name}: {body}");
            assert_eq!(body["error"]["code"], "protected_path", "{name}: {body}");
            assert!(
                body["error"]["next_action"]
                    .as_str()
                    .is_some_and(|next| next.contains(expectation)),
                "{name}: {body}"
            );
            assert!(body.get("exit_code").is_none(), "{name}: {body}");
            assert!(!output.contains(SECRET), "{name}");
        } else {
            assert_eq!(body["exit_code"], 0, "{name}: {body}");
            assert!(
                body["stdout"].as_str().unwrap().contains("bg-ok"),
                "{name}: {body}"
            );
            assert!(!output.contains("protected_path"), "{name}: {output}");
        }
    }
    assert_eq!(std::fs::read_to_string(records)?, SECRET);
    s.finish().await?;
    server.abort();
    Ok(())
}
