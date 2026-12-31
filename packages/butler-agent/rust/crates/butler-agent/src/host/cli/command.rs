//! Command-line entry: classify argv into one [`Command`] and run it.
//!
//! Classification order is significant: the first family that claims the
//! arguments runs, exactly as the executable has always dispatched them.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::host::ResolvedInstallation;

/// Returns true when a command family claims the arguments.
type Recognizer = fn(&[OsString]) -> bool;

/// Every command family the `butler-agent` executable accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    AppUpdate,
    Public,
    ServiceControl,
    Doctor,
    Mcp,
    Settings,
    Observability,
    Schedule,
    Remote,
    Update,
    Status,
    Open,
    Skills,
    RunService,
    Unexpected,
}

impl Command {
    /// Classifies command arguments (installation options already removed).
    pub fn classify(args: &[OsString]) -> Self {
        use crate::host::cli;
        if args.first().is_some_and(|arg| arg == "app-update-install") {
            return Self::AppUpdate;
        }
        let families: [(Recognizer, Self); 11] = [
            (cli::public::recognizes, Self::Public),
            (cli::service::recognizes, Self::ServiceControl),
            (cli::doctor::recognizes, Self::Doctor),
            (cli::settings::recognizes, Self::Settings),
            (cli::observability::recognizes, Self::Observability),
            (cli::schedule::recognizes, Self::Schedule),
            (cli::remote::recognizes, Self::Remote),
            (cli::update::recognizes, Self::Update),
            (cli::status::recognizes, Self::Status),
            (cli::open::recognizes, Self::Open),
            (crate::host::mcp::recognizes, Self::Mcp),
        ];
        if let Some((_, command)) = families.iter().find(|(recognizes, _)| recognizes(args)) {
            return *command;
        }
        if is_skills_command(args) {
            return Self::Skills;
        }
        if args.is_empty() {
            Self::RunService
        } else {
            Self::Unexpected
        }
    }

    /// Runs the command and returns the process exit code.
    pub(crate) async fn run(
        self,
        installation: ResolvedInstallation,
        args: Vec<OsString>,
    ) -> ExitCode {
        use crate::host::cli;
        match self {
            Self::AppUpdate => cli::app_update::run(&args),
            Self::Public => cli::public::run(&installation, &args),
            Self::ServiceControl => cli::service::run_native_service_cli(installation, args).await,
            Self::Doctor => {
                tokio::task::spawn_blocking(move || cli::doctor::run(&installation, &args))
                    .await
                    .unwrap_or_else(|_| {
                        butler_core::diagnostic!(
                            "[native-doctor] code=doctor_worker_failed Diagnostic worker failed."
                        );
                        ExitCode::FAILURE
                    })
            }
            Self::Mcp => Box::pin(crate::host::mcp::run(installation, args)).await,
            Self::Settings => cli::settings::run(installation, args).await,
            Self::Observability => cli::observability::run(installation, args).await,
            Self::Schedule => cli::schedule::run(&installation, &args).await,
            Self::Remote => cli::remote::run(&installation, &args).await,
            Self::Update => Box::pin(cli::update::run(installation, args)).await,
            Self::Status => cli::status::run_native_status_cli(installation, args).await,
            Self::Open => cli::open::run(&installation, &args).await,

            Self::Skills => {
                let result = cli::skills::run_native_skills_cli(installation, args).await;
                printed(&result.stdout, &result.stderr, result.exit_code)
            }

            Self::RunService => {
                match crate::host::service::entrypoint::run_native_service(installation).await {
                    Ok(session) => {
                        if let Some(session) = session {
                            butler_core::diagnostic!(
                                "[native-butler] stopped session_id={session}"
                            );
                        }
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        butler_core::diagnostic!("[native-service] failed: {error}");
                        ExitCode::FAILURE
                    }
                }
            }
            Self::Unexpected => {
                eprintln!("Unknown command. Use butler --help.");
                ExitCode::from(2)
            }
        }
    }
}

/// Starts the bounded async runtime and enters the host. This synchronous,
/// non-generic boundary keeps host futures out of the executable's codegen.
pub fn run(args: Vec<OsString>, build_info: crate::BuildInfo) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(butler_platform::cpu::performance_cores().min(8))
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("async_runtime_unavailable: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    // The host is polled by `block_on` on its own thread, not on the process's main
    // thread, which Windows limits to 1 MiB (8 MiB on macOS and Linux). Startup
    // recovery replays a decided question through the whole message-admission path,
    // and a debug build of that chain needs 1.0 to 1.25 MiB of stack: the agent
    // exited 0xc00000fd before it was ready. The runtime's workers stay free for
    // the blocking calls the host makes while it runs.
    let host = std::thread::Builder::new()
        .name("butler-host".into())
        .stack_size(HOST_STACK_BYTES)
        .spawn(move || {
            runtime.block_on(async move {
                let recovery = tokio::task::spawn_blocking(|| {
                    let executable =
                        butler_platform::process_names::current_exe().map_err(|e| e.to_string())?;
                    butler_platform::app_update::recover(&executable)
                })
                .await;
                if !matches!(recovery, Ok(Ok(()))) {
                    eprintln!("app_update_recovery_failed: {recovery:?}");
                    return std::process::ExitCode::FAILURE;
                }
                main(args, build_info).await
            })
        });
    match host.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        Err(error) => {
            eprintln!("host_thread_unavailable: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Stack of the host thread: what the main thread has on macOS and Linux.
const HOST_STACK_BYTES: usize = 8 * 1024 * 1024;
/// The executable entry: the private embedding worker, or installation
/// resolution followed by one classified command.
pub async fn main(args: Vec<OsString>, build_info: crate::BuildInfo) -> ExitCode {
    crate::host::build_info::initialize(build_info);
    if args.len() == 1 && args[0] == "--prepare-process-links" {
        let result = butler_platform::process_names::current_exe()
            .and_then(|binary| butler_platform::process_names::prepare(&binary));
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("process_links_unavailable: {error}");
                ExitCode::FAILURE
            }
        };
    }
    // Internal child mode. It must not resolve installation resources or start
    // the service before the first private embedding request.
    if args.len() == 1 && args[0] == "--private-embedding-worker" {
        return crate::host::embedding::worker::run().await;
    }
    // Internal child mode: transcribe one PCM stream with a local voice model.
    if args.len() == 2 && args[0] == crate::host::voice::worker::ARGUMENT {
        return crate::host::voice::worker::run(&args[1]);
    }
    // Internal child mode: the bundled mail plugin runs `${BUTLER_AGENT} --mail-connector`.
    // Exit at once, as the standalone connector did: dropping the runtime would wait on
    // its blocking stdin reader until the host closes stdin.
    if args.len() == 1 && args[0] == "--mail-connector" {
        std::process::exit(butler_mail_connector::run_process().await);
    }
    // Fixture builds answer this probe so the E2E harness can refuse a binary
    // whose test hooks, the pinned App clock among them, are compiled out.
    #[cfg(feature = "e2e-fixtures")]
    if args.len() == 1 && args[0] == "--e2e-fixtures" {
        return ExitCode::SUCCESS;
    }
    if matches!(args.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        return print_version();
    }
    if args
        .first()
        .is_some_and(|arg| arg == "--package-startup-task")
    {
        return super::startup_task::run(&args[1..]).await;
    }
    if args.first().is_some_and(|a| a == "--remote-request") {
        return super::remote_relay::request(&args[1..]).await;
    }
    if args.first().is_some_and(|a| a == "--remote-loopback") {
        return super::remote_relay::loopback(&args[1..]).await;
    }
    if args.first().is_some_and(|a| a == "--remote-callback") {
        return super::remote_relay::callback(&args[1..]).await;
    }
    if args.first().is_some_and(|a| a == "--remote-stream") {
        return super::remote_stream::stream(&args[1..]).await;
    }
    let (installation, command_args) = match installation(&args) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let result = Command::classify(&command_args)
        .run(installation, command_args)
        .await;
    if let Err(error) = butler_log::http::shutdown().await {
        eprintln!("http_logging_close_failed: {error}");
    }
    result
}

fn print_version() -> ExitCode {
    let Ok(executable) = std::env::current_exe().and_then(butler_platform::secure_fs::canonicalize)
    else {
        eprintln!("Could not read Butler build ID.");
        return ExitCode::FAILURE;
    };
    let Ok(digest) = butler_runtime::operations::sha256_file(&executable) else {
        eprintln!("Could not read Butler build ID.");
        return ExitCode::FAILURE;
    };
    let Some(build_id) = digest.get(..8) else {
        eprintln!("Could not read Butler build ID.");
        return ExitCode::FAILURE;
    };
    println!(
        "butler {} ({build_id})",
        crate::host::build_info::current().version
    );
    ExitCode::SUCCESS
}

fn printed(stdout: &str, stderr: &str, exit_code: u8) -> ExitCode {
    print!("{stdout}");
    eprint!("{stderr}");
    ExitCode::from(exit_code)
}

fn installation(
    args: &[OsString],
) -> Result<(ResolvedInstallation, Vec<OsString>), crate::host::HostError> {
    let mut root = None;
    let mut resources = None;
    let mut command = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let name = args[index].to_string_lossy();
        match name.as_ref() {
            "--installation-root" | "--resource-root" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("{name} requires a path"))?;
                if name == "--installation-root" {
                    root = Some(PathBuf::from(value));
                } else {
                    resources = Some(PathBuf::from(value));
                }
                index += 2;
            }
            _ => {
                command.push(args[index].clone());
                index += 1;
            }
        }
    }
    let installation = match (root, resources) {
        (None, None) => ResolvedInstallation::standalone()?,
        (Some(root), Some(resources)) => ResolvedInstallation::desktop(
            butler_platform::process_names::current_exe()
                .map_err(crate::host::HostError::from_error)?,
            root,
            resources,
        )?,
        (None, Some(_)) => return Err("--installation-root is required".to_owned().into()),
        (Some(_), None) => return Err("--resource-root is required".to_owned().into()),
    };
    Ok((installation, command))
}

fn is_skills_command(args: &[OsString]) -> bool {
    let mut index = 0;
    while index < args.len() {
        match args[index].to_string_lossy().as_ref() {
            "--data" | "--home" => index += 2,
            "--json" | "--quiet" | "--silent" | "--verbose" | "--yes" | "--non-interactive" => {
                index += 1;
            }
            command => return command == "skills",
        }
    }
    false
}
