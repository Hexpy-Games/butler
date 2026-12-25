//! `butler uninstall`: stop the service,
//! unregister login-start, remove the launchers and the Agent home.
//!
//! Only what the CLI installer put in place goes: the Agent home's versions,
//! a login registration that runs a program from the Agent home, and
//! launchers that carry Butler's marker. The App bundle is never touched, nor
//! is a registration or launcher that belongs to it. The data folder stays
//! unless `--purge-data` is confirmed on a terminal.

use butler_platform::secure_fs::Canonical;
use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use butler_platform::command_launcher::Removal;
use butler_platform::service_registration::{self, Activation};
use serde_json::{Value, json};

use super::context::Context;
use super::report::{Output, confirmed, install_error};
use super::{Options, ResolvedInstallation};
use crate::host::cli::error::CliError;
use crate::host::cli::service;
use crate::host::service::cli_launcher;

/// How long a run started at login gets to bring its service up and end: well
/// past a cold start of the shell and the service on a slow machine.
const LOGIN_START_WAIT: Duration = Duration::from_secs(30);

pub(super) async fn run(installation: ResolvedInstallation, options: &Options) -> ExitCode {
    let store_build = installation.store_build();
    let out = Output {
        command: "butler uninstall",
        json: options.json,
        quiet: options.quiet,
    };
    match uninstall(installation, options).await {
        Ok((data, human)) if options.purge_data && !options.dry_run => {
            let deleted = "데이터 폴더를 지웠습니다. / Deleted the data folder.";
            if store_build {
                out.ok(&data, deleted)
            } else {
                out.ok(&data, &format!("{deleted}\n{human}"))
            }
        }
        Ok((data, human)) => out.ok(&data, &human),
        Err(error) => out.fail(&error),
    }
}

async fn uninstall(
    installation: ResolvedInstallation,
    options: &Options,
) -> Result<(Value, String), CliError> {
    if options.keep_data && options.purge_data {
        return Err(CliError::invalid("--keep-data and --purge-data conflict"));
    }
    if !options.purge_data && !options.yes && !options.dry_run {
        return Err(
            CliError::failed("confirmation_required", "uninstall needs --yes").with_exit(2),
        );
    }
    let context = Context::open(installation, options)?;
    if options.purge_data {
        purge_allowed(&context)?;
    }
    if options.purge_data && !options.dry_run {
        if options.json || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(CliError::failed(
                "confirmation_required",
                "확인을 받을 수 없어 지우지 않았습니다. 터미널에서 --json 없이 다시 실행하세요. / Couldn't ask for confirmation, so nothing was deleted. Run the command in a terminal without --json.",
            ).with_exit(2));
        }
        let path = context.data_root.display();
        eprintln!(
            "버틀러 데이터 폴더({path})를 지웁니다. 대화, 대화 기억, 지침, 예약 작업, 버틀러가 만든 파일, 설정, API 키, 연결한 계정의 로그인 정보가 모두 사라지며 되돌릴 수 없습니다. / This deletes Butler's data folder ({path}): conversations, memory, instructions, scheduled tasks, files Butler created, settings, API keys and connected-account sign-ins. This can't be undone."
        );
        if !confirmed("데이터를 지우고 계속할까요? / Delete the data and continue?") {
            return Err(CliError::failed(
                "cancelled",
                "취소했습니다. 아무것도 지우지 않았습니다. / Canceled. Nothing was deleted.",
            ));
        }
    }
    if options.dry_run {
        return Ok(plan(&context, options));
    }
    let stopped = stop_service(&context, options).await?;
    // Deleting the data folder must not race a start: hold the admission lock
    // from here on, and stop if an instance came up meanwhile.
    let _admission = hold_data(&context, options).await?;
    let login_start = unregister_login_start(&context, options);
    let launchers = remove_launchers(&context);
    let removal = context
        .home
        .lock()
        .and_then(butler_runtime::operations::HomeLock::remove_all)
        .map_err(|error| install_error(&error))?;
    let purged = if options.purge_data {
        purge(&context.data_root)?;
        true
    } else {
        false
    };
    let data = json!({
        "serviceStopped": stopped,
        "loginStart": login_start,
        "launchers": launchers,
        "agentHome": {
            "path": context.home.root(),
            "removedVersions": removal.removed,
            "kept": removal.kept,
            "removed": removal.home_removed,
        },
        "data": {"path": context.data_root, "purged": purged},
    });
    let human = format!(
        "Butler Agent uninstalled ({} version{} removed); data {}.",
        removal.removed.len(),
        if removal.removed.len() == 1 { "" } else { "s" },
        if purged { "purged" } else { "kept" },
    );
    Ok((data, human))
}

fn plan(context: &Context, options: &Options) -> (Value, String) {
    let versions = context.home.versions().unwrap_or_default();
    let data = json!({
        "dryRun": true,
        "agentHome": context.home.root(),
        "versions": versions.iter().map(|version| version.dir.clone()).collect::<Vec<_>>(),
        "dataFolder": context.data_root,
        "purgeData": options.purge_data,
    });
    let human = format!(
        "would remove {} version(s) from {}{}",
        versions.len(),
        context.home.root().display(),
        if options.purge_data {
            format!(" and delete {}", context.data_root.display())
        } else {
            String::new()
        }
    );
    (data, human)
}

/// Stops the service, and waits out a run started at login that would bring it
/// up again, so no process holds files being removed. Whether any was stopped.
async fn stop_service(context: &Context, options: &Options) -> Result<bool, CliError> {
    let mut stopped = stop_if_running(context).await?;
    if options.files_only {
        return Ok(stopped);
    }
    let home = context.home.root().to_path_buf();
    let owned = tokio::task::spawn_blocking(move || service_registration::is_owned_by(&home)).await;
    // Not our job, or a manager that cannot be asked: unregistering reports that.
    if !matches!(owned, Ok(Ok(true))) {
        return Ok(stopped);
    }
    let deadline = Instant::now() + LOGIN_START_WAIT;
    loop {
        let running = tokio::task::spawn_blocking(service_registration::login_start_running).await;
        // A failed query counts as running: nothing may be deleted under a run
        // that may be going.
        if matches!(running, Ok(Ok(false))) {
            return Ok(stopped);
        }
        if Instant::now() >= deadline {
            return Err(CliError::failed(
                "service_stop_failed",
                "the service started at login is still running, maybe for another data folder; stop it (butler stop --data PATH) and retry",
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        stopped |= stop_if_running(context).await?;
    }
}

/// Stops the service if one runs.
async fn stop_if_running(context: &Context) -> Result<bool, CliError> {
    match service::running_instance_async(&context.data_root).await {
        Ok(None) => Ok(false),
        Ok(Some(_)) => service::stop_running(context.installation.clone(), &context.data_root)
            .await
            .map(|_| true)
            .map_err(|error| CliError::failed("service_stop_failed", error.message().to_owned())),
        Err(error) => Err(CliError::failed(
            "service_state_unavailable",
            error.message().to_owned(),
        )),
    }
}

/// The DATA admission lock, when the data folder is about to be deleted.
async fn hold_data(
    context: &Context,
    options: &Options,
) -> Result<Option<crate::host::service::instance::AdmissionLock>, CliError> {
    if !options.purge_data || !context.data_root.is_dir() {
        return Ok(None);
    }
    let guard = service::admit(&context.installation, &context.data_root)
        .await
        .map_err(|error| CliError::failed("service_busy", error.message().to_owned()))?;
    if matches!(
        service::running_instance_async(&context.data_root).await,
        Ok(Some(_))
    ) {
        return Err(CliError::failed(
            "service_running",
            "the service started again; stop it and retry",
        ));
    }
    Ok(Some(guard))
}

/// Unregisters login-start when the registration runs the Agent home's
/// program; the App's own registration stays.
fn unregister_login_start(context: &Context, options: &Options) -> Value {
    let activation = if options.files_only {
        Activation::FilesOnly
    } else {
        Activation::Load
    };
    match service_registration::is_owned_by(context.home.root()) {
        Ok(true) => match service_registration::uninstall(activation) {
            Ok(removal) => json!({"state": "removed", "unloaded": removal.unloaded}),
            Err(error) => json!({"state": "failed", "message": error.to_string()}),
        },
        Ok(false) => json!({"state": "absent-or-not-ours"}),
        Err(error) => json!({"state": "unavailable", "message": error.to_string()}),
    }
}

/// Removes the `butler` command launchers that are Butler's and run the
/// Agent home. A data-folder launcher that runs an App bundle stays.
fn remove_launchers(context: &Context) -> Value {
    let command = match context.home.remove_command_launcher(None) {
        Ok((_, Removal::Removed)) => "removed",
        Ok((_, Removal::Absent)) => "absent",
        Ok((_, Removal::Kept)) => "kept-foreign",
        Err(_) => "failed",
    };
    let runs_home = cli_launcher::program(&context.data_root)
        .is_some_and(|program| inside(&program, context.home.root()));
    let data_launcher = if runs_home {
        match cli_launcher::remove(&context.data_root) {
            Ok(true) => "removed",
            Ok(false) => "kept-foreign",
            Err(_) => "failed",
        }
    } else {
        "not-ours"
    };
    json!({"command": command, "dataLauncher": data_launcher})
}

/// Whether `path` lies in `directory`, by path components (not by text), the
/// directory taken as written or with its links resolved.
fn inside(path: &Path, directory: &Path) -> bool {
    path.starts_with(directory)
        || directory
            .canonical()
            .is_ok_and(|resolved| path.starts_with(resolved))
}

fn purge_allowed(context: &Context) -> Result<(), CliError> {
    crate::host::service::purge_policy::allowed(
        &context.data_root,
        &context.requested_data,
        context.home.root(),
    )
    .map_err(|message| CliError::failed("unsafe_path", message))
}

fn purge(data_root: &Path) -> Result<(), CliError> {
    match std::fs::remove_dir_all(data_root) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(CliError::failed(
            "data_purge_failed",
            "the data folder could not be removed",
        )
        .with_source(error)),
    }
}
