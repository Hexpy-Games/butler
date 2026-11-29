//! Reading memory files: counts and ages, JSONL and SQLite row counts, and the memory-model switch.

use super::*;
use butler_platform::sqlite;

pub(super) fn scan_files(
    directory: &Path,
    suffix: &str,
    excluded_name: Option<&str>,
) -> CognitionResult<FileStats> {
    let rows = match fs::read_dir(directory) {
        Ok(rows) => rows,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(FileStats::default());
        }
        Err(_) => return Err(error(CognitionCode::MemoryHealthReadFailed)),
    };
    let mut stats = FileStats::default();
    for row in rows {
        let row =
            row.map_err(|source| error(CognitionCode::MemoryHealthReadFailed).with_source(source))?;
        let name = row.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(suffix) || excluded_name == Some(name.as_ref()) {
            continue;
        }
        stats.count += 1;
        if let Ok(metadata) = fs::metadata(row.path())
            && let Some(mtime) = system_time_millis(metadata.modified().ok())
            && mtime > 0
            && stats.newest_mtime_ms.is_none_or(|newest| mtime > newest)
        {
            stats.newest_mtime_ms = Some(mtime);
        }
    }
    Ok(stats)
}

pub(super) fn system_time_millis(time: Option<std::time::SystemTime>) -> Option<i64> {
    let time = time?;
    match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => {
            Some(i64::try_from(duration.as_millis().min(i64::MAX as u128)).unwrap_or(i64::MAX))
        }
        Err(error) => Some(
            -i64::try_from(error.duration().as_millis().min(i64::MAX as u128)).unwrap_or(i64::MAX),
        ),
    }
}

pub(super) fn count_jsonl(path: &Path) -> usize {
    let Ok(file) = File::open(path) else {
        return 0;
    };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut count = 0;
    let mut seen_content = false;
    let mut pending_blank = 0;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            if seen_content && !line.is_empty() {
                pending_blank += 1;
            }
            continue;
        }
        if seen_content {
            count += pending_blank;
        }
        pending_blank = 0;
        seen_content = true;
        count += 1;
    }
    count
}

pub(super) fn count_sqlite_rows(path: &Path, table: &'static str) -> i64 {
    if !path.exists() {
        return 0;
    }
    let Ok(database) = sqlite::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    ) else {
        return 0;
    };
    database
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap_or(0)
}

/// The user switched the memory model off (`memory.embeddings` is `"off"`).
pub(super) fn memory_model_off(path: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|config| serde_json::from_slice::<serde_json::Value>(&config).ok())
        .is_some_and(|config| {
            config
                .pointer("/memory/embeddings")
                .and_then(|v| v.as_str())
                == Some("off")
        })
}
