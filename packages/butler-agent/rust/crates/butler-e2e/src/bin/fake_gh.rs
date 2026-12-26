//! Fake GitHub CLI: answers `gh api graphql --input -` from a world file.
//!
//! `FAKE_GH_DIR` holds `world.json` (read at each run), `log.jsonl` (one line
//! per run) and `beats` (written while a run hangs). The received query runs over the world with a general
//! GraphQL reader; nothing is matched by its text.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

#[path = "fake_gh/execute.rs"]
mod execute;
#[path = "fake_gh/query.rs"]
mod query;
#[path = "fake_gh/schema.rs"]
mod schema;

type FakeGhError = Box<dyn std::error::Error>;

/// Written to stderr by every run; nothing Butler keeps may hold it.
const STDERR_MARKER: &str = "fake-gh-stderr-7f3a9c";
/// The variables whose values the log keeps.
const LOGGED_VALUES: [&str; 3] = [
    "GH_PROMPT_DISABLED",
    "GH_NO_UPDATE_NOTIFIER",
    "GH_TELEMETRY",
];

fn main() -> Result<std::process::ExitCode, FakeGhError> {
    let folder = PathBuf::from(std::env::var_os("FAKE_GH_DIR").ok_or("FAKE_GH_DIR is not set")?);
    let world: Value = serde_json::from_slice(&std::fs::read(folder.join("world.json"))?)?;
    let mut stdin = String::new();
    // `gh` that finds no sign-in leaves before it reads its input.
    if world["mode"] != "signed_out_unread" {
        std::io::stdin().read_to_string(&mut stdin)?;
    }
    log_run(&folder, &stdin)?;
    writeln!(std::io::stderr(), "gh: {STDERR_MARKER}")?;
    let code = answer(&folder, &world, &stdin)?;
    Ok(std::process::ExitCode::from(code))
}

fn log_run(folder: &Path, stdin: &str) -> Result<(), FakeGhError> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    let values: serde_json::Map<String, Value> = LOGGED_VALUES
        .iter()
        .filter_map(|name| {
            std::env::var(name)
                .ok()
                .map(|v| ((*name).to_owned(), json!(v)))
        })
        .collect();
    let at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let mut line = json!({
        "at": u64::try_from(at)?,
        "args": args,
        "stdin": stdin,
        "cwd": std::env::current_dir()?,
        "program": std::env::current_exe()?,
        "path": std::env::var("PATH").unwrap_or_default(),
        "env": names,
        "values": values,
    })
    .to_string();
    line.push('\n');
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("log.jsonl"))?;
    log.write_all(line.as_bytes())?;
    Ok(())
}

/// Never answers; `beats` grows for as long as the process lives.
fn hang(folder: &Path) -> Result<u8, FakeGhError> {
    let mut beats = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("beats"))?;
    for _ in 0..300 {
        beats.write_all(b".")?;
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(1)
}

/// Prints the answer of the world's mode; the exit code.
fn answer(folder: &Path, world: &Value, stdin: &str) -> Result<u8, FakeGhError> {
    let mode = &world["mode"];
    let mut out = std::io::stdout().lock();
    match mode.as_str() {
        Some("ok") => {
            let body = execute::run(world, stdin);
            let failed = body.get("errors").is_some();
            respond(&mut out, "200 OK", &json!({}), &body)?;
            Ok(u8::from(failed))
        }
        Some("signed_out" | "signed_out_unread") => {
            writeln!(std::io::stderr(), "To get started, run: gh auth login")?;
            Ok(4)
        }
        Some("hang") => hang(folder),
        Some("huge") => {
            write!(out, "HTTP/2.0 200 OK\n\r\n{{\"data\":\"")?;
            let chunk = vec![b'x'; 1024 * 1024];
            for _ in 0..6 {
                out.write_all(&chunk)?;
            }
            writeln!(out, "\"}}")?;
            Ok(0)
        }
        _ => {
            let status = mode["status"].as_u64().ok_or("unknown mode")?;
            let reason = if status == 429 {
                "Too Many Requests"
            } else {
                "Error"
            };
            let body = json!({"message": reason});
            let line = format!("{status} {reason}");
            respond(&mut out, &line, &mode["headers"], &body)?;
            Ok(1)
        }
    }
}

/// As `gh api --include` prints: status line, headers, blank line, body.
fn respond(
    out: &mut impl Write,
    status: &str,
    headers: &Value,
    body: &Value,
) -> Result<(), FakeGhError> {
    writeln!(out, "HTTP/2.0 {status}")?;
    write!(out, "Content-Type: application/json; charset=utf-8\r\n")?;
    for (name, value) in headers.as_object().into_iter().flatten() {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        write!(out, "{name}: {value}\r\n")?;
    }
    write!(out, "\r\n{body}")?;
    out.flush()?;
    Ok(())
}
