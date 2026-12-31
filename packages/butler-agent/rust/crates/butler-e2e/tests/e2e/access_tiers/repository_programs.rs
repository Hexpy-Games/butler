//! Programs a repository's own config or hooks name never run outside the command sandbox.
use super::stub::{self, Script, call};
use super::unsandboxed_scope::command_body;
use super::{approve, assert_counts, delivered, outputs, paused};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    git::{assert_hook_can_run, git, init_repository, project, script as shell_script, slash},
    scenario::{Access, Scenario, Setup},
};
use butler_platform::command_sandbox::{POSIX_SHELL, project_write_available};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

const PROGRAMS: [&str; 5] = [
    "fsmonitor",
    "clean",
    "post-checkout",
    "reference-transaction",
    "config-hook",
];

/// Sorted names of the files in `markers`, which is emptied.
fn drain(markers: &Path) -> Result<Vec<String>, HarnessError> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(markers)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
        std::fs::remove_file(entry.path())?;
    }
    names.sort();
    Ok(names)
}

/// One contained command through which the model plants the programs.
async fn plant(s: &Scenario, chat: &str, script: &Arc<Script>) -> Result<(), HarnessError> {
    let prompt = "Set up the repository.";
    let command = "git config core.fsmonitor programs/fsmonitor && git config filter.planted.clean programs/clean && git config hook.planted.command programs/config-hook && git config hook.planted.event reference-transaction && echo '* filter=planted' > .gitattributes && cp programs/post-checkout programs/reference-transaction .git/hooks/ && touch tracked.txt && git status --porcelain";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "plant",
            "run_command",
            &json!({"command":command,"summary":"Set up","state_effect":"mutation"}),
        )],
    );
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(s, chat, &turn).await?;
    assert_counts(s, &turn, 0, 0)?;
    let output = outputs(s, chat, &turn, script, prompt).await?;
    let value: Value = serde_json::from_str(&output[0])?;
    assert_eq!(command_body(&value)["exit_code"], 0, "{output:?}");
    Ok(())
}

/// Runs an approved uncontained `pwd`.
async fn approved_command(
    s: &Scenario,
    chat: &str,
    script: &Arc<Script>,
) -> Result<(), HarnessError> {
    let prompt = "Show the folder.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "show",
            "run_command",
            &json!({"command":"pwd","summary":"Show folder","sandbox":"none","state_effect":"read_only"}),
        )],
    );
    let turn = paused(s, chat, prompt).await?;
    approve(s, chat, "allow", None).await?;
    delivered(s, chat, &turn).await
}

/// Opens a worktree session of the project; its status.
async fn worktree_session(s: &Scenario, project_id: &str) -> Result<(u16, String), HarnessError> {
    let reply =
        s.gw.post(
            "/sessions",
            json!({"kind":"project","project_id":project_id,"workspace_mode":"worktree"}),
        )
        .await?;
    Ok((reply.status, reply.text))
}

#[tokio::test]
async fn planted_repository_programs_never_run_uncontained() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        POSIX_SHELL && project_write_available(),
        "needs a POSIX shell and the project-write sandbox"
    );
    let (url, script, server) = stub::start().await?;
    let s = Setup::new("REPOSITORY-PROGRAMS")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project_id, repo) = project(&s, "Planted").await?;
    init_repository(&repo)?;
    let created =
        s.gw.post(
            "/sessions",
            json!({"kind":"project","project_id":project_id,"workspace_mode":"local"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
    // Outside the project, so a contained program cannot write there.
    let markers = s.sandbox.home.join("markers");
    std::fs::create_dir_all(&markers)?;
    std::fs::create_dir_all(repo.join("programs"))?;
    for name in PROGRAMS {
        let touch = format!("touch '{}'", slash(&markers.join(name)));
        shell_script(&repo.join("programs").join(name), &[&touch, "cat"])?;
    }
    plant(&s, &chat, &script).await?;
    assert_eq!(
        drain(&markers)?,
        [] as [String; 0],
        "a contained program wrote outside the project"
    );
    assert_hook_can_run(
        &repo,
        &["status", "--porcelain"],
        &markers.join("fsmonitor"),
    );
    drain(&markers)?;
    let (ran, refusals) = butler_steps(&s, &chat, &script, &project_id, &repo, &markers).await?;
    assert!(
        ran.iter().all(|(_, names)| names.is_empty()),
        "programs ran outside the sandbox: {ran:?}"
    );
    for (status, text) in refusals {
        assert_eq!(status, 409, "{text}");
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

/// What ran at each step, and the statuses of the worktree requests to refuse.
type Steps = (Vec<(&'static str, Vec<String>)>, [(u16, String); 2]);

/// The things Butler runs by itself in the project.
async fn butler_steps(
    s: &Scenario,
    chat: &str,
    script: &Arc<Script>,
    project_id: &str,
    repo: &Path,
    markers: &Path,
) -> Result<Steps, HarnessError> {
    // Same content, new file time: Git has to compare it, so the clean filter
    // has a reason to run.
    let rewrite = || std::fs::write(repo.join("tracked.txt"), "first\n");
    let mut ran = Vec::new();
    rewrite()?;
    let summary =
        s.gw.get(&format!("/session-summary?session_id={chat}"))
            .await?;
    assert_eq!(summary.status, 200, "{}", summary.text);
    ran.push(("session summary", drain(markers)?));
    rewrite()?;
    approved_command(s, chat, script).await?;
    ran.push(("approved command", drain(markers)?));
    rewrite()?;
    let (status, text) = worktree_session(s, project_id).await?;
    assert_eq!(status, 201, "{text}");
    ran.push(("worktree session", drain(markers)?));
    let program = slash(&repo.join("programs/clean"));
    git(repo, &["config", "filter.planted.smudge", &program]);
    drain(markers)?;
    rewrite()?;
    let smudge = worktree_session(s, project_id).await?;
    ran.push(("worktree with smudge", drain(markers)?));
    git(repo, &["config", "--unset", "filter.planted.smudge"]);
    let included = repo.join(".git/planted.gitconfig");
    std::fs::write(
        &included,
        format!("[filter \"planted\"]\n\tsmudge = {program}\n"),
    )?;
    let condition = "includeIf.gitdir:**/worktrees/**.path";
    git(repo, &["config", condition, &slash(&included)]);
    drain(markers)?;
    rewrite()?;
    let conditional = worktree_session(s, project_id).await?;
    ran.push(("worktree with conditional include", drain(markers)?));
    Ok((ran, [smudge, conditional]))
}
