use super::*;

#[test]
fn allowed_folder_writes_and_carveouts() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(command_sandbox::linux_test_host(), "Linux project sandbox");
    butler_e2e::skip_unless!(
        command_sandbox::folder_write_available(),
        "Linux mount tier"
    );
    let mut setup = Setup::new("LINUX-ALLOWED-FOLDERS")?;
    let root = &setup.sandbox.workspace;
    let home = &setup.sandbox.home;
    let extra = home.join("work");
    let outside = home.join("outside");
    let scratch = setup.sandbox.data.join("tmp/project-write");
    for directory in [&extra.join(".git"), &outside, &scratch] {
        std::fs::create_dir_all(directory)?;
    }
    let env_file = extra.join(".env");
    let git_config = extra.join(".git/config");
    for path in [&env_file, &git_config] {
        std::fs::write(path, "protected-marker")?;
    }
    let mut secrets = command_sandbox::discover_project_secrets(root)?;
    secrets.extend(command_sandbox::discover_project_secrets(&extra)?);
    let mut denied: Vec<_> = secrets.iter().map(PathBuf::as_path).collect();
    denied.push(&setup.sandbox.data);
    let environment = HashMap::from([("HOME".into(), home.display().to_string())]);
    let new_file = extra.join("new.txt");
    let outside_file = outside.join("x");
    for (command, succeeds) in [
        (format!("touch '{}'", new_file.display()), true),
        (
            format!(r#"sh -c 'echo x > "$1"' sh '{}'"#, env_file.display()),
            false,
        ),
        (
            format!(r#"sh -c 'echo x > "$1"' sh '{}'"#, git_config.display()),
            true,
        ),
        (format!("touch '{}'", outside_file.display()), false),
    ] {
        let invocation = command_sandbox::project_write_shell(
            &command,
            &environment,
            root,
            &[&extra],
            &[&scratch],
            &denied,
            None,
        )
        .unwrap();
        let output = run(invocation, root, home);
        assert_eq!(output.status.success(), succeeds, "{command}: {output:?}");
    }
    assert!(new_file.is_file());
    assert_eq!(std::fs::read_to_string(env_file)?, "protected-marker");
    assert_eq!(std::fs::read_to_string(git_config)?, "x\n");
    assert!(!outside_file.exists());
    setup.sandbox.mark_success();
    Ok(())
}

#[test]
fn granted_home_protects_missing_stores_and_butler_data() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(command_sandbox::linux_test_host(), "Linux project sandbox");
    butler_e2e::skip_unless!(
        command_sandbox::folder_write_available(),
        "Linux mount tier"
    );
    let mut setup = Setup::new("LINUX-GRANTED-HOME")?;
    setup.sandbox.data = setup.sandbox.home.join(".butler");
    let home = &setup.sandbox.home;
    let data = &setup.sandbox.data;
    let scratch = data.join("tmp/project-write");
    for directory in [
        &home.join(".ssh"),
        &home.join("Downloads"),
        &home.join(".config/app"),
        &home.join(".config/Butler"),
        &scratch,
    ] {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::write(home.join(".ssh/id_test"), "private-marker")?;
    let profile_state = home.join(".config/Butler/state");
    std::fs::write(&profile_state, "private-marker")?;
    let state = data.join("state.txt");
    std::fs::write(&state, "data-marker")?;
    let mode = butler_platform::secure_fs::file_mode(&std::fs::metadata(&state)?);
    let secrets = command_sandbox::discover_project_secrets(home)?;
    let mut denied: Vec<_> = secrets.iter().map(PathBuf::as_path).collect();
    denied.push(data);
    let environment = HashMap::from([
        ("HOME".into(), home.display().to_string()),
        ("BUTLER_DATA".into(), data.display().to_string()),
    ]);
    let run = |command| {
        let invocation = command_sandbox::project_write_shell(
            command,
            &environment,
            home,
            &[home],
            &[&scratch],
            &denied,
            None,
        )
        .unwrap();
        Command::new(invocation.program)
            .args(invocation.arguments)
            .current_dir(home)
            .envs(&environment)
            .output()
            .unwrap()
    };
    for (command, succeeds) in [
        ("echo x > Downloads/new.txt", true),
        ("echo x > .config/app/new.txt", true),
        ("echo x > .butler/tmp/project-write/new.txt", true),
        ("mkdir .aws", false),
        ("echo x > .bash_profile", false),
        ("mkdir .config/gh", false),
        ("mv .config moved", false),
        ("cat .ssh/id_test", false),
        ("cat .config/Butler/state", false),
        ("echo x > .config/Butler/state", false),
        ("echo x > .butler/state.txt", false),
        ("chmod 777 .butler/state.txt", false),
        ("mkdir .butler/new", false),
    ] {
        let output = run(command);
        assert_eq!(output.status.success(), succeeds, "{command}: {output:?}");
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains("private-marker"));
        }
    }
    for path in [".aws", ".bash_profile", ".config/gh"] {
        assert!(!home.join(path).exists());
    }
    assert!(home.join(".config").is_dir());
    assert_eq!(std::fs::read_to_string(profile_state)?, "private-marker");
    assert_eq!(std::fs::read_to_string(&state)?, "data-marker");
    assert_eq!(
        butler_platform::secure_fs::file_mode(&std::fs::metadata(&state)?),
        mode
    );

    let assert_refused = || {
        let output = run("echo x > Downloads/another.txt");
        assert!(!output.status.success(), "{output:?}");
        assert!(!home.join("Downloads/another.txt").exists());
    };
    std::fs::create_dir_all(home.join("store/keyrings"))?;
    std::fs::create_dir(home.join(".local"))?;
    let share = home.join(".local/share");
    butler_platform::secure_fs::symlink(Path::new("../store"), &share)?;
    assert_refused();
    std::fs::remove_file(share)?;

    butler_platform::secure_fs::symlink(Path::new("missing"), &home.join(".aws"))?;
    assert_refused();
    setup.sandbox.mark_success();
    Ok(())
}
