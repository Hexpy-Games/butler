//! EXW-01 to EXW-14: a turn answered by claude or agy waits for its child work
//! and has its answer checked, as a direct model's is.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

/// One test for each program.
macro_rules! both {
    ($($body:ident: $claude:ident, $agy:ident;)*) => { $(
        #[tokio::test]
        async fn $claude() -> Result<(), butler_e2e::e2e::HarnessError> {
            butler_e2e::gate!();
            $body(Cli::Claude).await
        }
        #[tokio::test]
        async fn $agy() -> Result<(), butler_e2e::e2e::HarnessError> {
            butler_e2e::gate!();
            $body(Cli::Agy).await
        }
    )* };
}

pub(crate) use both;

mod checking;
pub(crate) mod support;
pub(crate) mod waiting;
