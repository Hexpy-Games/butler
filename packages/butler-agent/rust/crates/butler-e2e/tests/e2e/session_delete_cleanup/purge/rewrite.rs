//! Verifies when stores are rewritten after a permanent deletion.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use butler_e2e::e2e::{HarnessError, provider::is_title_request, scenario::Scenario};
use butler_platform::sqlite;
use rusqlite::OpenFlags;

use super::{
    chat, delete,
    script::{remembering, say},
    support::{APP, BTCC, CONVERSATIONS, needle},
    waiting::purged_receipts,
};
use crate::{
    memory_fixture::settle, memory_stubs::graph_path, purged::purged, rule_support as rules,
};

const REWRITTEN: i32 = 0x4275_5257;

fn stores(s: &Scenario) -> Result<[PathBuf; 4], HarnessError> {
    let data = &s.sandbox.data;
    Ok([
        data.join(APP),
        data.join(BTCC),
        data.join(CONVERSATIONS),
        graph_path(data)?,
    ])
}

fn state(path: &Path) -> Result<(i32, i32), HarnessError> {
    let db = sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let id = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version = db.pragma_query_value(None, "schema_version", |row| row.get(0))?;
    Ok((id, version))
}

fn contains(path: &Path, needle: &str) -> Result<bool, HarnessError> {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let needle = &needle.as_bytes()[8..];
    let wal = match fs::read(wal) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    Ok(fs::read(path)?
        .windows(needle.len())
        .any(|bytes| bytes == needle)
        || wal.windows(needle.len()).any(|bytes| bytes == needle))
}

async fn interrupt(
    s: &mut Scenario,
    a: &str,
    k: &str,
    paths: &[PathBuf; 4],
    held: &Path,
) -> Result<(), HarnessError> {
    // A running reply holds the rewrite back.
    let (_, app_version) = state(&paths[0])?;
    delete(s, a).await?;
    rules::until(|| purged_receipts(s) == 1).await;
    let prompt = "Wait here.";
    let reply = s.provider()?.hold_turn_reply(prompt);
    let turn = s.gw.say_turn(k, prompt).await?;
    rules::until(|| {
        s.provider().is_ok_and(|provider| {
            provider
                .requests()
                .iter()
                .any(|request| !is_title_request(request) && request.to_string().contains(prompt))
        })
    })
    .await;
    purged(s, a).await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!held.exists());
    for path in paths {
        assert_eq!(state(path)?.0, 0, "{}", path.display());
    }

    // Stopping during the rewrite leaves the file as it was.
    reply.release();
    s.gw.wait_turn(k, &turn, &["delivered"], Duration::from_secs(60))
        .await?;
    rules::until(|| held.exists()).await;
    s.agent.terminate().await?;
    for path in paths {
        assert_eq!(state(path)?.0, 0, "{}", path.display());
    }
    assert_eq!(state(&paths[0])?.1, app_version);
    let db = sqlite::open_with_flags(&paths[0], OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = db.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
    assert_eq!(integrity, "ok");
    Ok(())
}

async fn rewrite(
    s: &Scenario,
    b: &str,
    n: &str,
    release: &Path,
    paths: &[PathBuf; 4],
) -> Result<Vec<(i32, i32)>, HarnessError> {
    // A message sent during the rewrite waits and is answered.
    delete(s, b).await?;
    purged(s, b).await?;
    rules::until(|| release.with_extension("held").exists()).await;
    let (gw, chat) = (s.gw.clone(), n.to_owned());
    let sending = tokio::spawn(async move { gw.say_turn(&chat, "Send during the rewrite.").await });
    // Longer than a store's five-second busy timeout.
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(!sending.is_finished());
    fs::write(release, b"continue")?;
    let turn = sending
        .await
        .map_err(|error| HarnessError(error.to_string()))??;
    s.gw.wait_turn(n, &turn, &["delivered"], Duration::from_secs(60))
        .await?;
    rewritten(s).await?;
    paths.iter().map(|path| state(path)).collect()
}

/// Waits until the rewrite after a purge has marked every store; the memory graph is the last.
pub(crate) async fn rewritten(s: &Scenario) -> Result<(), HarnessError> {
    let paths = stores(s)?;
    rules::until(|| {
        paths
            .iter()
            .all(|path| state(path).is_ok_and(|(id, _)| id == REWRITTEN))
    })
    .await;
    Ok(())
}

/// Waits for the rewrite's last write, the emptying of the memory graph's log.
/// Only for a caller with no other memory work. The log wait opens no database: a reader holds the log back.
pub(in crate::session_delete_cleanup) async fn rewrite_ended(
    s: &Scenario,
) -> Result<(), HarnessError> {
    rewritten(s).await?;
    let mut wal = graph_path(&s.sandbox.data)?.into_os_string();
    wal.push("-wal");
    rules::until(|| match fs::metadata(&wal) {
        Ok(metadata) => metadata.len() == 0,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    })
    .await;
    Ok(())
}

#[tokio::test]
async fn the_first_deletion_rewrites_each_store_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-REWRITE").await?;
    s.agent.terminate().await?;
    let release = s.sandbox.data.join("rewrite-release");
    let held = release.with_extension("held");
    s.agent
        .launch
        .set_env("BUTLER_E2E_HOLD_POINT", "storage_rewrite");
    s.agent
        .launch
        .set_env("BUTLER_E2E_HOLD_RELEASE", release.to_string_lossy());
    s.gw = s.agent.start_again().await?;
    let first = chat(&s, "A").await?;
    let second = chat(&s, "B").await?;
    let waiting = chat(&s, "K").await?;
    let later = chat(&s, "N").await?;
    say(&s, &first, "The kettle is blue.").await?;
    say(&s, &second, "The lamp is green.").await?;
    settle(&s.sandbox.data).await?;
    let paths = stores(&s)?;

    interrupt(&mut s, &first, &waiting, &paths, &held).await?;
    // Starting alone does not rewrite the stores.
    fs::remove_file(&held)?;
    s.gw = s.agent.start_again().await?;
    say(&s, &later, "Send after the restart.").await?;
    assert!(!held.exists());
    for path in &paths {
        assert_eq!(state(path)?.0, 0, "{}", path.display());
    }

    let rewritten = rewrite(&s, &second, &later, &release, &paths).await?;
    // A later deletion leaves no deleted bytes and rewrites nothing.
    let final_chat = chat(&s, "C").await?;
    let gone = needle();
    say(&s, &final_chat, &format!("The clock serial is {gone}.")).await?;
    settle(&s.sandbox.data).await?;
    for path in &paths {
        assert!(contains(path, &gone)?, "{}", path.display());
    }
    delete(&s, &final_chat).await?;
    purged(&s, &final_chat).await?;
    for (path, before) in paths.iter().zip(rewritten) {
        assert!(!contains(path, &gone)?, "{}", path.display());
        assert_eq!(state(path)?, before, "{}", path.display());
    }
    s.finish().await
}
