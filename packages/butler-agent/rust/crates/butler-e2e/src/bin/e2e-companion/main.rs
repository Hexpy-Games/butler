//! Cargo links every binary of a package for any test target, so the companions
//! share one binary. The first argument names the companion to run.

mod answer_blocks;
mod canon_conversation;
mod image_normalize;
mod mail_connector;
mod memory_vectors;
mod provider_stream;
mod provider_streaming;
mod resanitize;
mod round_store;
mod siwc_search;
mod storage_lane;
mod storage_rollback;

use std::process::ExitCode;

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("e2e-answer-blocks") => answer_blocks::run()?,
        Some("e2e-canon-conversation") => {
            canon_conversation::run(&args).map_err(|error| error as Box<dyn std::error::Error>)?;
        }
        Some("e2e-image-normalize") => image_normalize::run()?,
        Some("e2e-mail-connector") => mail_connector::run(),
        Some("e2e-memory-vectors") => memory_vectors::run(&args),
        Some("e2e-provider-stream") => provider_stream::run()?,
        Some("e2e-provider-streaming") => provider_streaming::run(&args)?,
        Some("e2e-resanitize") => return Ok(resanitize::run(&args)),
        Some("e2e-round-store") => round_store::run(&args)?,
        Some("e2e-storage-lane") => storage_lane::run(&args),
        Some("e2e-storage-rollback") => storage_rollback::run(&args)?,
        Some("siwc_search") => siwc_search::run(&args)?,
        Some(name) => return Err(format!("unknown companion: {name}").into()),
        None => return Err("missing companion name".into()),
    }
    Ok(ExitCode::SUCCESS)
}
