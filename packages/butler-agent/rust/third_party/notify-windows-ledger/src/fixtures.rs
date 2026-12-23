//! Test-only drivers: every notification comes from an actual filesystem mutation.
use super::{Change, Config, NAME_CHANGES, native::Reader};
use std::{fs, io};

pub(super) fn exercise(
    reader: &mut Reader,
    kind: &str,
    pending: &mut Vec<Change>,
) -> io::Result<()> {
    let root = reader.root.clone();
    *reader = Reader::new(
        &root,
        Config {
            flags: NAME_CHANGES,
            buffer_bytes: 4096,
        },
    )?;
    pending.clear();
    match kind {
        "overflow" => {
            // No consumer rearms this reader while the kernel buffer overflows.
            for index in 0..2048 {
                fs::write(root.join(format!("overflow-{index:04}")), b"complete")?;
            }
            reader.wait_completion()?;
            reader.drain(pending)?;
        }
        "completions" => {
            reader.replenish = 64;
            fs::write(root.join("completion-start"), b"complete")?;
            reader.wait_completion()?;
            reader.drain(pending)?;
            reader.replenish = 0;
        }
        "changes" => {
            // Small batches avoid the kernel overflow, isolating the 100k cap.
            for index in 0..100_001 {
                fs::write(root.join(format!("change-{index:06}")), b"complete")?;
                reader.wait_completion()?;
                reader.drain(pending)?;
            }
        }
        _ => return Err(io::Error::other("unknown notification fixture")),
    }
    if reader.rescan_reason != Some(kind) || !pending.iter().any(|c| matches!(c, Change::Rescan)) {
        return Err(io::Error::other(format!(
            "expected {kind}, got {:?}",
            reader.rescan_reason
        )));
    }
    Ok(())
}
