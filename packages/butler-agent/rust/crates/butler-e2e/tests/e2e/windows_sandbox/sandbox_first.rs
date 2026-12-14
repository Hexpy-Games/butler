//! Spec §6.1 rows 1–3 and 9 on the Windows desktop (MXC): the shared bodies
//! of `access_tiers::sandbox_first`.
use super::desktop;
use crate::access_tiers::sandbox_first;
use butler_e2e::e2e::{HarnessError, scenario::Setup};

/// The bundle self-check builds each row without running it.
async fn setup_only() -> Result<bool, HarnessError> {
    if !super::setup_only() {
        return Ok(false);
    }
    let agent = Setup::new("WIN-SANDBOX-FIRST")?
        .cassette("TOOL-01")
        .start()
        .await?;
    super::finish_setup(agent).await?;
    Ok(true)
}

#[tokio::test]
async fn auto_runs_scripts_in_the_project_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    if setup_only().await? {
        return Ok(());
    }
    sandbox_first::scripts_in_project().await
}

#[tokio::test]
async fn outside_write_fails_contained_with_the_hint() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    if setup_only().await? {
        return Ok(());
    }
    sandbox_first::outside_write().await
}

#[tokio::test]
async fn declared_folder_asks_once_then_the_grant_covers_it_in_every_mode()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    if setup_only().await? {
        return Ok(());
    }
    sandbox_first::declared_folder().await
}

#[tokio::test]
async fn git_works_contained() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(desktop(), "interactive Windows desktop required");
    if setup_only().await? {
        return Ok(());
    }
    sandbox_first::git_contained().await
}
