//! Many links: few requests, one refresh at a time, none when idle.
use super::*;
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LINKS: usize = 200;

/// `LINKS` pushed branches at the tip of one commit of their own.
fn branches(repo: &Path) -> Result<String, HarnessError> {
    branch_with_commit(repo, "side-work");
    let tip = rev(repo, "side-work");
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut refs = String::new();
    for n in 0..LINKS {
        for prefix in ["heads", "remotes/origin"] {
            writeln!(refs, "create refs/{prefix}/linked-{n:03} {tip}").unwrap();
        }
    }
    child.stdin.take().unwrap().write_all(refs.as_bytes())?;
    assert!(child.wait()?.success(), "update-ref failed");
    Ok(tip)
}

/// A quarter each: open and draft pull requests, merged directly, unmerged.
fn world(tip: &str) -> Value {
    let mut heads = json!({});
    let mut ahead = json!({});
    let mut pulls = Vec::new();
    for n in 0..LINKS {
        let name = format!("linked-{n:03}");
        heads[&name] = tip.into();
        ahead[&name] = u64::from(n % 4 == 3).into();
        if n % 4 < 2 {
            let mut one = pull(n as u64 + 1, &name, &name, tip);
            one["isDraft"] = (n % 4 == 1).into();
            pulls.push(one);
        }
    }
    let mut shop = repository(heads, pulls.into());
    shop["ahead"] = ahead;
    json!({"acme/shop": shop})
}

fn states() -> BTreeMap<String, String> {
    (0..LINKS)
        .map(|n| {
            let state = ["open", "draft", "merged", "working"][n % 4];
            (format!("linked-{n:03}"), state.to_owned())
        })
        .collect()
}

fn rows(s: &Scenario) -> Result<Vec<String>, HarnessError> {
    let db = rusqlite::Connection::open_with_flags(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut query = db.prepare(
        "SELECT json_array(epic_id,kind,repo,ref,title,linked_tip,tip,worked,pushed_tip,linked_at) FROM canon_epic_git ORDER BY epic_id,kind,repo,ref",
    )?;
    let rows = query
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A request never settles for a refresh that did not ask about its links.
async fn linked_while_waiting(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    world: &mut Value,
    now: &BTreeMap<String, String>,
) -> Result<(), HarnessError> {
    let pulls = world["acme/shop"]["pulls"].as_array_mut().unwrap();
    pulls.push(pull(500, "Late", "elsewhere", &"1".repeat(40)));
    fake.serve("ok", world)?;
    let board = s.gw.get(&format!("/projects/{project}/canon")).await?;
    let id = board.data()["backlog"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (first, second) = tokio::join!(answer(s, project, true), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (status, reply) = edit(s, &id, json!({"prs": ["#500"]})).await?;
        assert_eq!(status, 200, "{reply}");
        answer(s, project, true).await
    });
    let mut first = states_of(&first?);
    first.remove("500");
    assert_eq!(&first, now);
    let mut with_new = now.clone();
    with_new.insert("500".to_owned(), "open".to_owned());
    assert_eq!(states_of(&second?), with_new);
    Ok(())
}

#[tokio::test]
async fn gh_15_two_hundred_links_share_a_refresh() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-15")?;
    let s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, repo) = hosted(&s, "Many Links", SHOP).await?;
    let tip = branches(&repo)?;
    for epic_number in 0..LINKS / 20 {
        let names: Vec<String> = (0..20)
            .map(|n| format!("linked-{:03}", epic_number * 20 + n))
            .collect();
        let body = json!({"title": format!("Epic {epic_number}"), "branches": names});
        create(&s, &project_id, body).await?;
    }
    answer(&s, &project_id, false).await?;
    let mut world = world(&tip);
    fake.serve("ok", &world)?;
    // No refresh can start before it is asked for.
    let asked = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let first = answer(&s, &project_id, true).await?;
    assert_eq!(states_of(&first), states());
    let one = fake.runs();
    assert!(one.len() <= 4, "one refresh ran gh {} times", one.len());

    world["acme/shop"]["ahead"]["linked-003"] = 0.into();
    fake.serve("ok", &world)?;
    let mut now = states();
    now.insert("linked-003".to_owned(), "merged".to_owned());
    let (a, b, c) = tokio::join!(
        answer(&s, &project_id, true),
        answer(&s, &project_id, true),
        answer(&s, &project_id, true),
    );
    for reply in [a?, b?, c?] {
        assert_eq!(states_of(&reply), now);
    }
    let runs = fake.runs();
    let added = &runs[one.len()..];
    assert_eq!(added.len(), one.len(), "parallel requests asked twice");
    let gap = u128::from(added[0]["at"].as_u64().unwrap()) - asked;
    assert!(gap >= 10_000, "refreshed again after {gap} ms");

    linked_while_waiting(&s, &fake, &project_id, &mut world, &now).await?;
    let runs = fake.runs();
    let stored = rows(&s)?;
    assert_eq!(stored.len(), LINKS + 1);
    tokio::time::sleep(Duration::from_secs(15)).await;
    assert_eq!(fake.runs().len(), runs.len(), "gh ran while idle");
    assert_eq!(rows(&s)?, stored);
    s.finish().await
}
