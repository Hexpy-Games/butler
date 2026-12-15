//! The `butler-agent` executable. Runtime and argument handling live in the host.

use butler_platform::remote_ssh;

fn main() -> std::process::ExitCode {
    // Must stay first: the relaunch briefly holds inheritable std handles, so no other thread may spawn yet.
    match butler_platform::package_host::relaunch_outside_package() {
        Ok(Some(code)) => std::process::exit(code.cast_signed()),
        Ok(None) => {}
        Err(error) => {
            eprintln!("package_relaunch_failed: {error}");
            return std::process::ExitCode::FAILURE;
        }
    }
    if let Some(channel) = std::env::var_os(remote_ssh::ASKPASS_VARIABLE) {
        return butler_agent::ssh_askpass(channel);
    }
    if let Err(error) = butler_platform::process_names::name_current() {
        eprintln!("process_name_unavailable: {error}");
        return std::process::ExitCode::FAILURE;
    }
    // Probe before the Tokio runtime: the one-time Linux helper launch is
    // blocking I/O, while admission on runtime workers uses only cached facts.
    let _ = butler_platform::command_sandbox::capabilities();
    butler_agent::run(
        std::env::args_os().skip(1).collect(),
        butler_agent::BuildInfo {
            version: env!("BUTLER_RELEASE_VERSION"),
            build_id: env!("BUTLER_BUILD_ID"),
            profile: env!("BUTLER_BUILD_PROFILE"),
        },
    )
}
