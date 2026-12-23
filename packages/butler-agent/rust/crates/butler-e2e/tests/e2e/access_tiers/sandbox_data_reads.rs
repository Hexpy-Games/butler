//! Exercise the shared guided caller on every enforced sandbox host, including
//! data aliases and the App gateway credentials kept in the data folder.
use super::*;
use butler_platform::data_paths::{
    FOLDER_SECRET, GATEWAY_CREDENTIAL_DIRS, LOCAL_ADMIN, LOCAL_AUTH,
};
use butler_turn::workspace::{Commands, GuidedAccess, GuidedCommandInput};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

async fn command(
    owner: &Commands,
    setup: &Setup,
    data: &Path,
    command: String,
) -> Result<(Option<i32>, Vec<u8>), HarnessError> {
    // The harness agent's environment shape: host system variables (PATH, ComSpec,
    // SystemRoot, ...) plus the fixture profile. Windows MXC needs both.
    let mut host_environment: HashMap<String, String> =
        butler_platform::process_control::SYSTEM_ENVIRONMENT
            .iter()
            .filter_map(|name| {
                std::env::var(name)
                    .ok()
                    .map(|value| ((*name).to_owned(), value))
            })
            .collect();
    if !host_environment.contains_key("PATH") {
        host_environment.insert("PATH".into(), std::env::var("PATH").unwrap());
    }
    host_environment.insert("HOME".into(), setup.sandbox.home.display().to_string());
    host_environment.extend(
        butler_platform::process_control::fixture_profile_environment(&setup.sandbox.home)
            .into_iter()
            .map(|(key, path)| (key.to_owned(), path.display().to_string())),
    );
    let output = owner
        .submit_guided(GuidedCommandInput {
            attachments: Vec::new(),
            computer_environment: Default::default(),
            allowed_folders: Vec::new(),
            extra_write_roots: Vec::new(),
            extra_roots_only: false,
            protected_roots: Vec::new(),
            installation_root: None,
            command,
            cwd: None,
            workspace_root: setup.sandbox.workspace.clone(),
            butler_data: data.to_path_buf(),
            timeout_ms: Some(10_000.0),
            access: GuidedAccess::ContainedObservation,
            host_environment,
            background: false,
            abort: CancellationToken::new(),
        })
        .unwrap()
        .await
        .unwrap()
        .unwrap();
    let payload = std::fs::read(&output.payload_source.path)?;
    let start = usize::try_from(output.payload_source.stdout_start).unwrap();
    let len = usize::try_from(output.payload_source.stdout_len).unwrap();
    let stdout = payload[start..start + len].to_vec();
    std::fs::remove_file(output.payload_source.path)?;
    Ok((output.summary.exit_code, stdout))
}

/// Writes each gateway credential under `data` with its change lock
/// (`<name>.lock`) and a rotation temporary named like
/// `secure_fs::unique_temporary` names them, plus an ordinary file one level
/// above each credential folder. Returns both sets, `data`-relative.
fn gateway_fixtures(data: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), HarnessError> {
    let mut private = Vec::new();
    for credential in [LOCAL_AUTH, LOCAL_ADMIN, FOLDER_SECRET] {
        let credential = PathBuf::from(credential);
        let name = credential.file_name().unwrap().to_string_lossy();
        let lock = credential.with_file_name(format!("{name}.lock"));
        let rotation = credential.with_file_name(format!(".{name}.1.0.0.tmp"));
        for path in [credential, lock, rotation] {
            std::fs::create_dir_all(data.join(&path).parent().unwrap())?;
            std::fs::write(data.join(&path), "private-gateway-fixture")?;
            private.push(path);
        }
    }
    let mut neighbours = Vec::new();
    for folder in GATEWAY_CREDENTIAL_DIRS {
        let neighbour = Path::new(folder)
            .parent()
            .unwrap()
            .join("ordinary-neighbour.txt");
        std::fs::write(data.join(&neighbour), "complete-data-fixture")?;
        neighbours.push(neighbour);
    }
    Ok((private, neighbours))
}

#[tokio::test]
async fn contained_commands_allow_data_reads_and_keep_writes_and_credentials_denied()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::approval_free_reads(),
        "Requires an enforced command sandbox"
    );
    let mut setup = Setup::new("SANDBOX-DATA-READS")?;
    let default_data = setup.sandbox.home.join(".butler");
    std::fs::create_dir_all(&default_data)?;
    let credential = setup.sandbox.home.join(".ssh/id_test");
    std::fs::create_dir_all(credential.parent().unwrap())?;
    std::fs::write(&credential, "fixture-credential")?;
    let owner = Commands::new();
    for data in [&setup.sandbox.data, &default_data] {
        // Butler's data folder is denied except the folders commands use.
        let file = data.join("chats/ordinary.txt");
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(&file, "complete-data-fixture")?;
        let unlisted = data.join("ordinary.txt");
        std::fs::write(&unlisted, "complete-data-fixture")?;
        let auth = data.join("auth/provider.json");
        std::fs::create_dir_all(auth.parent().unwrap())?;
        std::fs::write(&auth, "private-auth-fixture")?;
        let (gateway, neighbours) = gateway_fixtures(data)?;
        let alias = setup.sandbox.workspace.join("data-alias");
        butler_platform::secure_fs::fixture_links::directory_alias(data, &alias)?;
        let readable = [file, alias.join("chats/ordinary.txt")];
        // Windows scopes contained reads to granted roots; data is never one.
        let scoped = butler_platform::command_sandbox::contained_reads_scoped();
        if !scoped {
            for path in &readable {
                let (status, stdout) =
                    command(&owner, &setup, data, format!("cat '{}'", path.display())).await?;
                assert_eq!(status, Some(0), "{}", path.display());
                assert_eq!(stdout, b"complete-data-fixture", "{}", path.display());
            }
        }
        // Positive control: a granted-root read must run, so a launch failure never passes as a denial.
        let granted = setup.sandbox.workspace.join("ordinary.txt");
        std::fs::write(&granted, "complete-data-fixture")?;
        let (status, stdout) =
            command(&owner, &setup, data, format!("cat '{}'", granted.display())).await?;
        assert_eq!(status, Some(0), "{}", granted.display());
        // PowerShell's cat ends its output with a line break.
        assert_eq!(
            stdout.trim_ascii_end(),
            b"complete-data-fixture",
            "{}",
            granted.display()
        );
        let target = data.join("denied-write.txt");
        let (status, _) = command(
            &owner,
            &setup,
            data,
            format!("echo mutation > '{}'", target.display()),
        )
        .await?;
        assert_ne!(status, Some(0));
        assert!(!target.exists());
        let mut denied = vec![
            credential.clone(),
            auth,
            alias.join("auth/provider.json"),
            unlisted,
            alias.join("ordinary.txt"),
        ];
        if scoped {
            denied.extend(readable.iter().cloned());
        }
        for neighbour in neighbours {
            denied.push(alias.join(&neighbour));
            denied.push(data.join(neighbour));
        }
        for relative in gateway {
            denied.push(alias.join(&relative));
            denied.push(data.join(relative));
        }
        for private in &denied {
            let (status, stdout) =
                command(&owner, &setup, data, format!("cat '{}'", private.display())).await?;
            assert_ne!(status, Some(0), "{}", private.display());
            assert!(stdout.is_empty(), "credential output must remain empty");
        }
        // A Windows directory junction is removed as a directory; a Unix symlink as a file.
        std::fs::remove_dir(&alias).or_else(|_| std::fs::remove_file(&alias))?;
    }
    owner.close().await;
    setup.sandbox.mark_success();
    Ok(())
}
