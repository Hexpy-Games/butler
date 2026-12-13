//! The command sandbox: read-only commands cannot write, and a protected
//! root cannot be written, by its path or its real path. Hosts without a
//! sandbox refuse read-only commands and report write protection as
//! unavailable.

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, ExitStatus};

use butler_platform::command_sandbox::{
    Invocation, Protection, SandboxError, ShellAccess, add_arguments, capabilities,
    contained_reads_scoped, legacy_shell, login_shell, login_shell_contained, protect_writes,
};

use super::scratch;

// Pin the Windows invocation plan on Linux too; native E2Es verify cmd parsing.
#[path = "../../src/command_sandbox/windows/cmd.rs"]
mod cmd;

fn run(invocation: &Invocation) -> ExitStatus {
    Command::new(&invocation.program)
        .args(&invocation.arguments)
        .status()
        .unwrap()
}

fn write_command(targets: &[&Path]) -> String {
    targets
        .iter()
        .map(|target| format!("printf x > '{}'", target.display()))
        .collect::<Vec<_>>()
        .join("; ")
}

// test-category: security
#[test]
fn read_only_commands_run_sandboxed_or_are_refused() {
    #[cfg(windows)]
    super::windows_language::verify();
    super::mxc_policy::verify();
    #[cfg(feature = "test-support")]
    {
        butler_platform::command_sandbox::windows_recovery_contract();
        butler_platform::command_sandbox::windows_shell_file_contract();
    }
    #[cfg(target_os = "linux")]
    butler_platform::command_sandbox::verify_mount_plan_contract().unwrap();
    timeout_markers_require_both_code_and_trailing_marker();
    super::project_secrets::verify();
    super::secret_reads::verify();
    #[cfg(target_os = "macos")]
    card_free_commands_have_network();
    #[cfg(target_os = "macos")]
    admitted_roots_do_not_reopen_butler_data();
    super::command_changes::busy_root_stays_complete();
    cmd_arguments_remain_verbatim();
    expected_host_sandbox_is_enforced();
    assert_eq!(
        butler_platform::command_sandbox::isolation_failure(
            Some(125),
            b"command_observation_isolation_unavailable: fixture",
        ),
        cfg!(any(target_os = "linux", windows))
    );
    assert!(!butler_platform::command_sandbox::isolation_failure(
        Some(125),
        b"shell error"
    ));
    assert!(!butler_platform::command_sandbox::isolation_failure_exit(
        None
    ));
    let read_only = capabilities().read_only.is_enforced();
    let directory = scratch("read-only");
    let target = directory.join("must-not-exist");
    let command = write_command(&[&target]);
    let environment = HashMap::new();
    let sandboxed = login_shell(&command, ShellAccess::ReadOnly, &environment);
    if read_only && contained_reads_scoped() {
        // Scoped hosts contain reads only to admitted roots.
        assert!(matches!(sandboxed, Err(SandboxError::ReadOnlyUnavailable)));
        let readable = directory.join("readable.txt");
        std::fs::write(&readable, "contained-read").unwrap();
        let mut environment: HashMap<String, String> = std::env::vars().collect();
        let data = scratch("read-only-data");
        environment.insert("BUTLER_DATA".into(), data.display().to_string());
        environment.insert("BUTLER_COMMAND_TIMEOUT_MS".into(), "120000".into());
        let script = format!("Get-Content -LiteralPath '{}'", readable.display());
        let contained = login_shell_contained(&script, &environment, &[], &[&directory]).unwrap();
        let mut process = Command::new(&contained.program);
        add_arguments(&mut process, &contained);
        let output = process
            .current_dir(&directory)
            .envs(&environment)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("contained-read"));
        return;
    }
    if !read_only {
        assert!(matches!(sandboxed, Err(SandboxError::ReadOnlyUnavailable)));
        return;
    }
    let sandboxed = sandboxed.unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(sandboxed.program, "/usr/bin/sandbox-exec");
    }
    assert!(!run(&sandboxed).success());
    assert!(!target.exists(), "the sandbox let the command write");

    // The same command with full access writes, so the denial above came
    // from the sandbox.
    let full = login_shell(&command, ShellAccess::Full, &environment).unwrap();
    assert!(run(&full).success());
    assert!(target.exists());
}

/// Read-only and project-write commands reach loopback; the read-only shell
/// can also listen.
#[cfg(target_os = "macos")]
fn card_free_commands_have_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connect = format!("/usr/bin/nc -z -G 2 127.0.0.1 {port}");
    let environment = HashMap::new();
    let root = scratch("network");
    let read_only = login_shell(&connect, ShellAccess::ReadOnly, &environment).unwrap();
    assert!(run(&read_only).success());
    let project = butler_platform::command_sandbox::project_write_shell(
        &connect,
        &environment,
        &root,
        &[],
        &[],
        &[],
        None,
    )
    .unwrap();
    assert!(run(&project).success());
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let listen = format!(
        "/usr/bin/nc -l 127.0.0.1 {port} & sleep 0.3; /usr/bin/nc -z -G 2 127.0.0.1 {port}"
    );
    let read_only = login_shell(&listen, ShellAccess::ReadOnly, &environment).unwrap();
    assert!(run(&read_only).success());
    // Socket paths are short (SUN_LEN); the scratch folder may be too deep.
    let home = std::env::temp_dir().join(format!("bns-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let socket = home.join("s.sock");
    let _ = std::fs::remove_file(&socket);
    let _daemon = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let local = format!("/usr/bin/nc -U -w 1 '{}' < /dev/null", socket.display());
    let outside = Command::new("/bin/sh")
        .args(["-c", &local])
        .status()
        .unwrap();
    assert!(
        outside.success(),
        "the socket was not reachable outside the sandbox"
    );
    let read_only = login_shell(&local, ShellAccess::ReadOnly, &environment).unwrap();
    assert!(!run(&read_only).success());
    // Admitting the whole home folder opens no sockets below it.
    let at_home = HashMap::from([("HOME".to_owned(), home.display().to_string())]);
    let read_only = login_shell_contained(&local, &at_home, &[], &[&home]).unwrap();
    assert!(!run(&read_only).success());
    std::fs::remove_dir_all(home).unwrap();
}

/// An admitted chat folder stays readable, but admitting the home folder
/// does not reopen the rest of Butler's data inside it.
#[cfg(target_os = "macos")]
fn admitted_roots_do_not_reopen_butler_data() {
    const KEY: &str = "fixture-private-key";
    let directory = scratch("data-reads");
    let home = directory.join("home");
    let data = home.join(".butler");
    let chat = data.join("chats/chat-x");
    let database = data.join("app-server/butler-client.sqlite");
    std::fs::create_dir_all(&chat).unwrap();
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    std::fs::write(chat.join("note.txt"), "note-ok").unwrap();
    std::fs::write(&database, KEY).unwrap();
    let environment = HashMap::from([
        ("HOME".to_owned(), home.display().to_string()),
        ("BUTLER_DATA".to_owned(), data.display().to_string()),
    ]);
    let output = |path: &Path| {
        let command = format!("cat '{}'", path.display());
        let shell = login_shell_contained(&command, &environment, &[], &[&chat, &home]).unwrap();
        Command::new(&shell.program)
            .args(&shell.arguments)
            .output()
            .unwrap()
    };
    let note = output(&chat.join("note.txt"));
    assert!(note.status.success(), "{note:?}");
    assert_eq!(String::from_utf8_lossy(&note.stdout), "note-ok");
    let denied = output(&database);
    assert!(!denied.status.success());
    assert!(!String::from_utf8_lossy(&denied.stdout).contains(KEY));
}

fn cmd_arguments_remain_verbatim() {
    let environment = HashMap::from([("ComSpec".into(), Some("cmd.exe".into()))]);
    let mut contained = cmd::shell("cmd /c echo complete", &environment);
    cmd::inside_utf8_bootstrap(&mut contained);
    assert_eq!(contained.arguments.last().unwrap(), "echo complete");
    let mut quoted = cmd::shell(r#"cmd /c "echo complete""#, &environment);
    cmd::inside_utf8_bootstrap(&mut quoted);
    assert_eq!(
        quoted.arguments.last().unwrap(),
        r#"cmd /c "echo complete""#
    );
    for text in [
        r#"cmd.exe /d /c "echo 한국어 출력""#,
        r#"cmd /c dir "%USERPROFILE%\Downloads""#,
        r#"cmd /s /c "echo 한국어 출력 & dir "%USERPROFILE%\Downloads"""#,
        r#"cmd /c echo 한국어 출력 & dir "C:\Directory with spaces""#,
        r#"cmd /s /c echo 한국어 출력 & dir "C:\Directory with spaces""#,
        r"cmd.exe /d /c echo 한국어 출력",
        r#"cmd /c ""C:\Program Files\tool.exe" "한국어 인수"""#,
        r#"cmd /s /c ""C:\Program Files\tool.exe" "%USERPROFILE%\Downloads"""#,
    ] {
        assert!(cmd::script(text).is_some(), "{text}");
        let invocation = cmd::shell(text, &environment);
        assert_eq!(invocation.program, "cmd.exe");
        assert_eq!(
            invocation.arguments,
            ["/d", "/s", "/c", &format!("chcp 65001>nul & {text}")]
        );
        assert_eq!(
            cmd::raw_argument(&invocation).as_deref(),
            Some(format!("\"chcp 65001>nul & {text}\"").as_str())
        );
    }
    let native = Invocation {
        program: "node.exe".into(),
        arguments: vec!["/d".into(), "/s".into(), "/c".into(), "quoted text".into()],
        ..Default::default()
    };
    assert_eq!(cmd::raw_argument(&native), None);
    assert_eq!(cmd::script("Write-Output '한국어 출력'"), None);
}

// test-category: security
#[test]
fn protected_roots_refuse_writes_by_path_and_real_path() {
    let write_protection = capabilities().write_protection.is_enforced();
    assert_eq!(write_protection, cfg!(target_os = "macos"));
    let directory = scratch("protect-writes");
    let root = directory.join("installation");
    let outside = directory.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    // The scratch directory may itself sit behind a link (macOS /var is
    // /private/var), so the real path is protected too.
    let real_root = butler_platform::secure_fs::canonicalize(&root).unwrap();
    let blocked = [root.join("by-path"), real_root.join("by-real-path")];
    let allowed = outside.join("allowed");
    let command = write_command(&[&blocked[0], &blocked[1], &allowed]);
    let shell = legacy_shell(&command, false, &HashMap::new());
    let protection = protect_writes(shell.clone(), &root).unwrap();
    assert_eq!(
        matches!(protection, Protection::Enforced(_)),
        write_protection
    );
    match protection {
        Protection::Unavailable(unchanged) => assert_eq!(unchanged, shell),
        Protection::Enforced(protected) => {
            assert_eq!(protected.program, "/usr/bin/sandbox-exec");
            run(&protected);
            for path in &blocked {
                assert!(!path.exists(), "{} was written", path.display());
            }
            assert!(allowed.exists(), "a write outside the root was refused");
        }
    }
}

fn expected_host_sandbox_is_enforced() {
    let Ok(expected) = std::env::var("BUTLER_EXPECT_SANDBOX") else {
        return;
    };
    let caps = capabilities();
    assert!(
        matches!(expected.as_str(), "linux" | "macos" | "unavailable"),
        "unknown BUTLER_EXPECT_SANDBOX contract: {expected}"
    );
    match expected.as_str() {
        "linux" => {
            assert!(caps.approval_free_reads(), "{caps:?}");
            assert!(!caps.write_protection.is_enforced(), "P3 is deferred");
        }
        "macos" => assert!(
            caps.approval_free_reads() && caps.write_protection.is_enforced(),
            "{caps:?}"
        ),
        _ => assert!(!caps.read_only.is_enforced(), "{caps:?}"),
    }
    eprintln!("sandbox capabilities: {caps:?}");
}

fn timeout_markers_require_both_code_and_trailing_marker() {
    use butler_platform::command_sandbox::{execution_timeout, execution_timeout_exit};
    assert_eq!(
        execution_timeout_exit(Some(124)),
        !butler_platform::command_sandbox::POSIX_SHELL
    );
    assert!(!execution_timeout_exit(Some(125)));
    assert_eq!(
        execution_timeout(
            Some(124),
            b"child stderr\nbutler_command_execution_timed_out\n"
        ),
        !butler_platform::command_sandbox::POSIX_SHELL
    );
    assert!(!execution_timeout(
        Some(0),
        b"butler_command_execution_timed_out\n"
    ));
    assert!(!execution_timeout(Some(124), b"shell error\n"));
    assert!(!execution_timeout(
        Some(124),
        b"butler_command_execution_timed_out\nchild stderr"
    ));
}
