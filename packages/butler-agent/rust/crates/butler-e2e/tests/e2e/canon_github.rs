//! GitHub state and pull requests of a local project, against a fake `gh`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use butler_e2e::e2e::binary::fixture_binary;
use butler_e2e::e2e::git::{git, init_repository, project};
use butler_e2e::e2e::scenario::{Scenario, Setup};
use butler_e2e::e2e::{HarnessError, executable};
use serde_json::{Value, json};

use crate::canon_git::{branch_with_commit, card, create, edit, epic, link, merge, rev};

mod calls;
mod links;
mod load;
mod privacy;
mod problems;
mod states;

const SETTING: &str = "github_status_enabled";

/// The world folder of the fake `gh`: what it answers and what it was asked.
pub(crate) struct Fake {
    dir: PathBuf,
}

impl Fake {
    /// Where the fake of the sandbox `root` keeps its files (`FAKE_GH_DIR`).
    pub(crate) fn folder(root: &Path) -> PathBuf {
        root.join("gh-world")
    }

    /// Puts the fake into `bin` as `gh`, with an empty world.
    pub(crate) fn install(root: &Path, bin: &Path) -> Result<Self, HarnessError> {
        let fake = Self {
            dir: Self::folder(root),
        };
        std::fs::create_dir_all(&fake.dir)?;
        std::fs::create_dir_all(bin)?;
        let program = bin.join(format!("gh{}", std::env::consts::EXE_SUFFIX));
        executable::copy(&fixture_binary("fake_gh")?, &program)?;
        fake.serve("ok", &json!({}))?;
        Ok(fake)
    }

    /// From the next run on, answers in `mode` over `repositories`.
    pub(crate) fn serve(
        &self,
        mode: impl Into<Value>,
        repositories: &Value,
    ) -> Result<(), HarnessError> {
        let next = self.dir.join("world.next");
        let world = json!({"mode": mode.into(), "repositories": repositories});
        std::fs::write(&next, world.to_string())?;
        std::fs::rename(next, self.dir.join("world.json"))?;
        Ok(())
    }

    /// Adds `value` under `key` to the world being served.
    pub(crate) fn amend(&self, key: &str, value: Value) -> Result<(), HarnessError> {
        let mut world: Value =
            serde_json::from_slice(&std::fs::read(self.dir.join("world.json"))?)?;
        world[key] = value;
        let next = self.dir.join("world.next");
        std::fs::write(&next, world.to_string())?;
        std::fs::rename(next, self.dir.join("world.json"))?;
        Ok(())
    }

    /// How long hanging runs have lived, in all.
    pub(crate) fn beats(&self) -> u64 {
        std::fs::metadata(self.dir.join("beats")).map_or(0, |file| file.len())
    }

    /// Waits for the run that makes `count` of them.
    pub(crate) async fn started(&self, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.runs().len() < count {
            assert!(Instant::now() < deadline, "gh run {count} never started");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// One entry per run so far.
    pub(crate) fn runs(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("log.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

/// A scenario whose `gh` is the fake, first in the agent's PATH.
fn setup(id: &str) -> Result<(Setup, Fake), HarnessError> {
    let setup = Setup::new(id)?;
    let root = setup.sandbox.root.clone();
    let bin = root.join("gh-bin");
    let fake = Fake::install(&root, &bin)?;
    let host = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&host)))
        .expect("PATH entries join");
    let setup = setup
        .env("PATH", path.to_string_lossy())
        .env("FAKE_GH_DIR", Fake::folder(&root).to_string_lossy());
    Ok((setup, fake))
}

pub(crate) async fn enable(s: &Scenario, on: bool) -> Result<(), HarnessError> {
    s.patch_settings(json!({ SETTING: on }), SETTING).await?;
    Ok(())
}

/// A scratch project whose repository has `origin` at `url`.
async fn hosted(s: &Scenario, name: &str, url: &str) -> Result<(String, PathBuf), HarnessError> {
    let (id, repo) = project(s, name).await?;
    init_repository(&repo)?;
    git(&repo, &["remote", "add", "origin", url]);
    Ok((id, repo))
}

const SHOP: &str = "https://github.com/acme/shop.git";

/// The origin ref of `name`, as a push or fetch leaves it.
fn publish(repo: &Path, name: &str) {
    let remote = format!("refs/remotes/origin/{name}");
    git(
        repo,
        &["update-ref", &remote, &format!("refs/heads/{name}")],
    );
}

/// The answer of the project's Git route; `remote` asks GitHub first.
pub(crate) async fn answer(
    s: &Scenario,
    project: &str,
    remote: bool,
) -> Result<Value, HarnessError> {
    let query = if remote { "?remote=1" } else { "" };
    let reply =
        s.gw.get(&format!("/projects/{project}/canon/git{query}"))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data().clone())
}

/// ref => state of an answer's links; `null` for no state.
pub(crate) fn states_of(answer: &Value) -> BTreeMap<String, String> {
    answer["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| {
            let state = link["state"].as_str().unwrap_or("null");
            (link["ref"].as_str().unwrap().to_owned(), state.to_owned())
        })
        .collect()
}

pub(crate) fn expected(states: &[(&str, &str)]) -> BTreeMap<String, String> {
    states
        .iter()
        .map(|(name, state)| ((*name).to_owned(), (*state).to_owned()))
        .collect()
}

fn entry<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|link| link["ref"] == name)
        .unwrap_or_else(|| panic!("no link {name}: {answer}"))
}

fn hosting(enabled: bool, ask: bool, problem: Option<&str>) -> Value {
    json!({"enabled": enabled, "ask": ask, "problem": problem})
}

fn pr_link(repo: &str, number: u64) -> Value {
    json!({"kind": "pr", "repo": format!("github.com/{repo}"), "ref": number.to_string()})
}

/// A repository of the fake's world with `main` as its default branch.
fn repository(branches: Value, pulls: Value) -> Value {
    let mut repository = json!({"default": "main", "visible": true});
    repository["branches"] = branches;
    repository["pulls"] = pulls;
    repository
}

/// An open pull request of `head` at `oid` into `main`.
fn pull(number: u64, title: &str, head: &str, oid: &str) -> Value {
    json!({
        "number": number, "title": title, "state": "OPEN", "isDraft": false,
        "headRefName": head, "headRefOid": oid, "baseRefName": "main",
        "closedAt": null, "updatedAt": "2026-01-01T00:00:00Z",
    })
}

/// `pull` closed far after any link was made, as `state`.
fn closed(mut pull: Value, state: &str) -> Value {
    pull["state"] = state.into();
    pull["closedAt"] = "2099-01-01T00:00:00Z".into();
    pull
}
