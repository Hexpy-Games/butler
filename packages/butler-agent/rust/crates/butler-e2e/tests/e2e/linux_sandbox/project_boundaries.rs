//! L1 kernel boundaries, resolved symlinks, hard links, and new-name cleanup.
use super::*;

fn invoke(command: &str, setup: &Setup) -> Invocation {
    let root = &setup.sandbox.workspace;
    let secrets = command_sandbox::discover_project_secrets(root).unwrap();
    let mut denied: Vec<_> = secrets.iter().map(PathBuf::as_path).collect();
    denied.push(&setup.sandbox.data);
    command_sandbox::project_write_shell(
        command,
        &HashMap::from([("HOME".into(), setup.sandbox.home.display().to_string())]),
        root,
        &[],
        &[&setup.sandbox.data.join("tmp/project-write")],
        &denied,
        None,
    )
    .unwrap()
}

#[tokio::test]
async fn project_write_kernel_boundaries_and_quarantine() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(command_sandbox::linux_test_host(), "Linux project sandbox");
    assert!(command_sandbox::project_write_available());
    let mut setup = Setup::new("LINUX-L1-BOUNDARIES")?;
    let root = &setup.sandbox.workspace;
    for dir in ["src", "sub", "apps/x", ".ssh"] {
        std::fs::create_dir_all(root.join(dir))?;
    }
    std::fs::create_dir_all(setup.sandbox.data.join("tmp/project-write"))?;
    for name in [".env", "apps/x/.env", ".ssh/config"] {
        std::fs::write(root.join(name), "protected-marker")?;
    }
    std::fs::write(root.join("top.txt"), "original")?;
    assert!(
        Command::new("mkfifo")
            .arg(root.join("top.pipe"))
            .status()?
            .success()
    );
    let open_pipe =
        r#"python3 -c 'import os; os.close(os.open("top.pipe", os.O_RDWR | os.O_NONBLOCK))'"#;
    let plain = command_sandbox::login_shell(
        open_pipe,
        command_sandbox::ShellAccess::Full,
        &HashMap::new(),
    )
    .unwrap();
    assert!(run(plain, root, &setup.sandbox.home).status.success());
    std::fs::write(root.join("sub/ordinary"), "old-public")?;
    let outside = setup.sandbox.home.join("outside.txt");
    std::fs::write(&outside, "outside-marker")?;
    std::fs::write(setup.sandbox.data.join("ordinary"), "visible-data\n")?;
    butler_platform::secure_fs::symlink(&outside, &root.join("apps/x/private.pem"))?;
    butler_platform::secure_fs::symlink(&outside, &root.join("src/outward"))?;
    let network = std::net::TcpListener::bind("127.0.0.1:0")?;
    network.set_nonblocking(true)?;
    // Tier M masks secrets (reads are empty) and grants the project root.
    // Tier L denies those reads and grants the root write-only: top-level
    // names change, secrets stay writable, and a new name (sed's temporary
    // file) is not readable until the next command.
    let mounted = command_sandbox::capabilities().project_write.is_enforced();
    for command in ["cat .env", "sed -i s/original/changed/ top.txt"] {
        let output = run(invoke(command, &setup), root, &setup.sandbox.home);
        assert_eq!(output.status.success(), mounted, "{command}: {output:?}");
        assert!(output.stdout.is_empty(), "protected contents escaped");
    }
    for command in ["echo new > new-top.txt", "mkdir new-dir", open_pipe] {
        let output = run(invoke(command, &setup), root, &setup.sandbox.home);
        assert!(output.status.success(), "{command}: {output:?}");
    }
    let secret_writes = [
        "echo changed > .ssh/config",
        "rm .env",
        "echo changed > apps/x/.env",
        "rm apps/x/.env",
    ]
    .into_iter()
    .filter(|_| mounted)
    .map(String::from);
    let commands = [
        "mv .ssh sub/git-copy".into(),
        format!("ln '{}' src/outside-link", outside.display()),
        "echo changed > src/outward".into(),
        "cat apps/x/.env".into(),
        "cat apps/x/private.pem".into(),
        "python3 -c 'import os; os.setsid()'".into(),
        "python3 -c 'import os; os.setpgid(0, 0)'".into(),
    ];
    for command in secret_writes.chain(commands) {
        let output = run(invoke(&command, &setup), root, &setup.sandbox.home);
        assert!(!output.status.success(), "{command}: {output:?}");
        assert!(output.stdout.is_empty(), "protected contents escaped");
    }
    for name in [".env", "apps/x/.env", ".ssh/config"] {
        assert_eq!(
            std::fs::read_to_string(root.join(name))?,
            "protected-marker"
        );
    }
    assert_eq!(std::fs::read_to_string(&outside)?, "outside-marker");
    assert_eq!(
        std::fs::read_to_string(root.join("top.txt"))?,
        if mounted { "changed" } else { "original" }
    );
    assert!(root.join("new-top.txt").exists());
    assert!(!root.join("src/outside-link").exists());
    // Network is open; a pathname Unix socket stays closed (it reaches
    // services that run commands outside the sandbox). sockaddr_un's fixed
    // length needs a short path; the guard removes it on every exit path.
    let tcp = format!(
        "python3 -c \"import socket; socket.create_connection(('127.0.0.1', {}))\"",
        network.local_addr()?.port()
    );
    let output = run(invoke(&tcp, &setup), root, &setup.sandbox.home);
    assert!(output.status.success(), "{tcp}: {output:?}");
    assert!(network.accept().is_ok());
    let unix_path = SocketPath(PathBuf::from(format!(
        "/tmp/bt-{}.sock",
        uuid::Uuid::new_v4()
    )));
    let unix = command_sandbox::UnixSocketProbe::bind(&unix_path.0)?;
    let connect = format!(
        "python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('{}')\"",
        unix_path.0.display()
    );
    let output = run(invoke(&connect, &setup), root, &setup.sandbox.home);
    assert!(!output.status.success(), "{connect}: {output:?}");
    assert_eq!(
        unix.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let workers = r#"python3 -c 'from concurrent.futures import ThreadPoolExecutor; import multiprocessing as m; e=ThreadPoolExecutor(2); assert list(e.map(abs, [-1,-2]))==[1,2]; e.shutdown(); p=m.get_context("fork").Process(target=abs,args=(-3,)); p.start(); p.join(); assert p.exitcode==0'"#;
    let output = run(invoke(workers, &setup), root, &setup.sandbox.home);
    assert!(
        output.status.success(),
        "ordinary threads and forks: {output:?}"
    );
    // These user aliases precede the conservative ctime cutoff.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let since = command_sandbox::discover_project_entries(root)?;
    let command = format!(
        "set -e; cat '{}'; echo updated > top.txt; echo complete > src/output; ln -s outward src/new-alias; mkdir sub/.ssh; echo planted > sub/.ssh/config; echo new > sub/.env; mv sub/ordinary sub/renamed.pem; echo scratch > '{}'; {}",
        setup.sandbox.data.join("ordinary").display(),
        setup
            .sandbox
            .data
            .join("tmp/project-write/output")
            .display(),
        // A directory the sweep cannot list must not hide a new secret.
        r#"python3 -c "import os; os.mkdir('sub/hide', 0o300); os.mkdir('sub/hide/.ssh')""#
    );
    let output = run(invoke(&command, &setup), root, &setup.sandbox.home);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"visible-data\n");
    assert_eq!(std::fs::read_to_string(root.join("top.txt"))?, "updated\n");
    assert_eq!(
        std::fs::read_to_string(setup.sandbox.data.join("tmp/project-write/output"))?,
        "scratch\n"
    );
    let violations = command_sandbox::sweep_new_secrets(root, &since, &setup.sandbox.data)?;
    assert_eq!(
        violations,
        vec![
            root.join("src/new-alias"),
            root.join("sub/.env"),
            root.join("sub/.ssh"),
            root.join("sub/hide"),
            root.join("sub/renamed.pem")
        ]
    );
    assert!(!root.join("sub/hide").exists());
    assert!(!root.join("sub/.ssh").exists());
    assert!(!root.join("sub/.env").exists());
    let quarantine = setup.sandbox.data.join("sandbox-quarantine");
    let run = std::fs::read_dir(quarantine)?.next().unwrap()?.path();
    // Preserve untouched user links; quarantine only the newly created alias.
    assert_eq!(std::fs::read_link(root.join("src/outward"))?, outside);
    assert_eq!(
        std::fs::read_link(run.join("src/new-alias"))?,
        Path::new("outward")
    );
    assert_eq!(std::fs::read_to_string(&outside)?, "outside-marker");
    assert_eq!(
        std::fs::read_to_string(run.join("sub/.ssh/config"))?,
        "planted\n"
    );
    assert_eq!(std::fs::read_to_string(run.join("sub/.env"))?, "new\n");
    assert_eq!(
        std::fs::read_to_string(run.join("sub/renamed.pem"))?,
        "old-public"
    );
    assert!(
        Command::new("chmod")
            .arg("700")
            .arg(run.join("sub/hide"))
            .status()?
            .success()
    );
    assert!(run.join("sub/hide/.ssh").is_dir());
    assert_eq!(
        std::fs::read_to_string(root.join("src/output"))?,
        "complete\n"
    );
    setup.sandbox.mark_success();
    Ok(())
}

#[tokio::test]
async fn project_write_cancellation_still_quarantines() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(command_sandbox::linux_test_host(), "Linux project sandbox");
    use butler_turn::workspace::{Commands, GuidedAccess, GuidedCommandInput};
    use tokio_util::sync::CancellationToken;
    let mut setup = Setup::new("LINUX-L1-CANCEL")?;
    let root = &setup.sandbox.workspace;
    std::fs::create_dir_all(root.join("sub"))?;
    let abort = CancellationToken::new();
    let owner = Commands::new();
    let result = owner
        .submit_guided(GuidedCommandInput {
            computer_environment: Default::default(),
            allowed_folders: Vec::new(),
            extra_write_roots: Vec::new(),
            extra_roots_only: false,
            protected_roots: Vec::new(),
            installation_root: None,
            command: "mkdir sub/.ssh; echo complete > sub/.ssh/config; sleep 30".into(),
            cwd: None,
            workspace_root: root.clone(),
            butler_data: setup.sandbox.data.clone(),
            timeout_ms: Some(30_000.0),
            access: GuidedAccess::ProjectWrite,
            host_environment: HashMap::from([
                ("HOME".into(), setup.sandbox.home.display().to_string()),
                ("PATH".into(), std::env::var("PATH").unwrap()),
            ]),
            background: false,
            abort: abort.clone(),
        })
        .unwrap();
    let ready = root.join("sub/.ssh/config");
    let reached = tokio::time::timeout(Duration::from_secs(5), async {
        while !ready.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    abort.cancel();
    owner.close().await;
    assert!(reached.is_ok(), "command never created the cleanup fixture");
    assert!(
        result.await.unwrap().is_err(),
        "cancelled command must fail"
    );
    assert!(!root.join("sub/.ssh").exists());
    let quarantine = std::fs::read_dir(setup.sandbox.data.join("sandbox-quarantine"))?
        .next()
        .unwrap()?
        .path();
    assert_eq!(
        std::fs::read_to_string(quarantine.join("sub/.ssh/config"))?,
        "complete\n"
    );
    setup.sandbox.mark_success();
    Ok(())
}

#[tokio::test]
async fn scratch_grants_do_not_reallow_existing_secret_targets() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(command_sandbox::linux_test_host(), "Linux project sandbox");
    let mut setup = Setup::new("LINUX-L1-SCRATCH-SECRET")?;
    let root = setup.sandbox.workspace.clone();
    let scratch = setup.sandbox.data.join("tmp/project-write");
    std::fs::create_dir_all(&scratch)?;
    std::fs::create_dir_all(root.join("src"))?;
    let target = scratch.join("private.txt");
    std::fs::write(&target, "protected-scratch")?;
    butler_platform::secure_fs::symlink(&target, &root.join(".env"))?;
    for command in [
        "cat .env".to_owned(),
        "echo changed > .env".to_owned(),
        format!("cat '{}'", target.display()),
        format!("echo changed > '{}'", target.display()),
    ] {
        let output = run(invoke(&command, &setup), &root, &setup.sandbox.home);
        assert!(!output.status.success(), "{command}: {output:?}");
        assert_eq!(output.stdout, b"", "protected scratch contents escaped");
    }
    assert_eq!(std::fs::read_to_string(target)?, "protected-scratch");
    let output = run(
        invoke("echo complete > src/output", &setup),
        &root,
        &setup.sandbox.home,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("src/output"))?,
        "complete\n"
    );
    // An ordinary private data root may itself be inside the project. Its
    // writable scratch exception must survive the protected-target split.
    setup.sandbox.data = root.join("data");
    std::fs::create_dir_all(setup.sandbox.data.join("tmp/project-write"))?;
    let output = run(
        invoke("echo scratch > data/tmp/project-write/output", &setup),
        &root,
        &setup.sandbox.home,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(setup.sandbox.data.join("tmp/project-write/output"))?,
        "scratch\n"
    );
    // The secret symlink keeps this project on Tier L, whose write-only
    // project root covers a data root inside it too.
    let output = run(
        invoke("echo forbidden > data/core.txt", &setup),
        &root,
        &setup.sandbox.home,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(setup.sandbox.data.join("core.txt").exists());
    setup.sandbox.mark_success();
    Ok(())
}
