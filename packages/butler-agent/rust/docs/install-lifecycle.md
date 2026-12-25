# Agent install lifecycle

What the Rust CLI does to an Agent home, and the contract other installers
(`install.sh`, the desktop App) can rely on. The layout itself
(`AGENT_HOME`, version directories, `current`, `previous`, the launcher) is
specified in [install-layout.md](install-layout.md); this page adds the
commands that change it.

## Commands

All commands take `--json` (one envelope: `ok`, `command`, `data`, `error`,
`privacy`) and `--data PATH`. Failures print `code: message` (or the JSON
`error`) and exit non-zero; a missing confirmation exits 2.

| Command | Effect |
|---|---|
| `butler install --from ARCHIVE\|URL [--sha256 HEX] [--no-restart]` | Verify, extract into `AGENT_HOME/<version>-<sha8>`, switch `current`, write the launchers, prune, restart a running service on it. |
| `butler update [--check\|--dry-run\|--apply --yes] [--no-restart]` | Same as `install` for the artifact of the update manifest that names this host's platform. `--check` and `--dry-run` change nothing. |
| `butler versions` (also `update --list`) | Installed versions; `*` marks the active one, `previous` the rollback target. |
| `butler rollback [--to VERSION\|DIR] [--yes] [--dry-run] [--no-restart]` | Switch `current` to `previous` (or the named version) and restart a running service on it. Asks on a terminal; elsewhere needs `--yes`. |
| `butler uninstall ([--keep-data] --yes\|--purge-data (asks to confirm)) [--dry-run]` | Stop the service, remove login-start, launchers and the Agent home. Data stays unless `--purge-data`. |
| `butler service install\|uninstall\|status [--files-only]` | Login-time start (see below). |

### `install --from` (the contract for installers)

`--from` is a local path, a `file://` URL, or an `https` URL (`http` only to
this machine). A downloaded archive must come with `--sha256` (nothing else
vouches for it); it goes to a scratch directory outside DATA that is deleted
afterwards, is refused above 2 GiB (`install_archive_too_large`;
`BUTLER_INSTALL_MAX_BYTES` lowers the cap), and a redirect never leaves https (plain http only within this machine, and
only when the download began there). The scratch directory is private (0700).
A download may take as long as it needs but may not stall: 15 s to connect, 60 s
per read. A staged archive is removed from DATA whether the install worked or
not.
For a local file `--sha256` is optional, because the archive's manifest digests
are checked after extraction either way. Order of work:

1. take the Agent home lock (`.install.lock`); a second install, update,
   rollback or uninstall gets `install_busy` instead of interleaving;
2. check the archive's SHA-256 (when given) **before** anything is extracted;
3. extract into `AGENT_HOME/.staging-*`. The archive is a gzip tar or a zip,
   told apart by content. Only regular files, directories and (tar only)
   relative links that stay inside the tree are accepted; no `..`, absolute
   paths, names a host cannot keep as written (`\`, `:`, a trailing `.` or
   space, device names such as `NUL`), hard links, devices, duplicate paths
   (in a tar; the zip reader keeps only the last entry of an identical name, so
   one file is written once) or writes through links. Then
   check the manifest (`butler.native-agent-install.v1`, this platform), the
   digests it records for the executable, `resources/` and the sandbox helper,
   and the standalone launcher (the `butler` link; `butler.cmd` on Windows);
4. rename into `<version>-<sha8>` (a verified existing directory is reused;
   the active and previous versions are never modified) and prepare the new
   directory's process links, removing it if that fails;
5. point `previous` at the old `current`, then `current` at the new directory;
6. write `~/.local/bin/butler` (`butler.exe` on Windows; and repoint `DATA/bin/butler`, if it is ours);
7. prune to the three most recently installed versions, always keeping the
   active, the previous and any version a running service executes from;
8. restart the service on the new version if one is running (not with
   `--no-restart`).

`data` of the JSON result: `dir`, `version`, `path`, `alreadyInstalled`,
`previous`, `replaced`, `changed`, `pruned`, `agentHome`, `launchers`
(`command.path`, `command.state`, `command.onPath`), `service`
(`wasRunning`, `restarted`, `pid`). Exit codes: 0, 1 (failure, with an
`install_*` or `update_*` code), 2 (bad arguments or confirmation missing).

**Stable contract for other installers.** `install.sh`
should not re-implement steps 1-8: after downloading and checking the archive
they extract it to a temporary directory (or use `tar` on just
`butler-agent`, `resources/` and the manifest) and run

```sh
./butler-agent install --from <local archive> --sha256 <hex> [--no-restart] --json
```

`--from <local archive>`, `--sha256`, `--no-restart` and `--json`, the result
fields above and the exit codes are the interface and do not change without a
new major of this page. A fresh install has no service to restart, so the call
is safe on a first install; on an upgrade the running service is restarted
unless `--no-restart` is given.

### Restarting on the new version

`update`, `install` and `rollback` run the **new** binary's `restart --json`
as a child process, so the replacement service is the new version. That is the
existing stop-intent restart: the old instance gets a `restart` intent, exits
0, and the controller (this CLI) starts the replacement. A service the App
supervises is instead restarted by the App (`respawn_by: app`), which resolves
its Agent again at that moment (see "App"), and one a login job supervises is
restarted through the job (see "Login-time start"). A service that was not
running is left stopped.

The result says what runs afterwards, not what was asked for:
`service.executable` is the process now serving, `service.onNewVersion` says
whether that is the version just activated, and the human line says "not on the
new version" when the App chose its bundled Agent instead.

If the restart fails, what was running is put back: the previously active
version when there was one, otherwise the installation the service ran from
(and the version just installed stops being active, with no launcher pointing
at it). The command then fails with `update_restart_failed` (or
`install_restart_failed`, `rollback_restart_failed`) and says whether the
previous service is running again. Launchers are only rewritten after a
successful restart.

### Manifest policies

The published update manifests keep their policy strings
(`activation_policy: "user-installs-standalone-archive"`,
`rollback_policy: "not-managed-by-butler"`): the archive is the same whoever
extracts it, and `install.sh` still leaves activation to the user. The CLI
accepts those strings and the newer ones (`butler-managed`, `supported`); its
own `update` output reports `butler-managed` / `supported`, because `butler
update --apply` does activate and can roll back. No manifest needs to change for
the CLI to work. `butler update` selects the artifact whose
`platform` equals this host's (`darwin-arm64`, `linux-x64`, `linux-arm64`,
`windows-x64`); an
artifact for another platform, or one with no platform, is never selected
(`update_manifest_agent_platform_missing`).

## The `butler` launchers: one canonical, one pointer

- **Canonical:** `~/.local/bin/butler` (`BUTLER_BIN_DIR` overrides the
  directory). It runs `AGENT_HOME/current/butler-agent` with
  `--installation-root` / `--resource-root` set to `AGENT_HOME/current`, so
  switching versions never rewrites it. Written by `install`, `update` and
  `rollback`; rewritten if it carries the marker `# butler-native-launcher v1`
  on line 2, left alone otherwise (`launchers.command.state: "kept-foreign"`).
  A stale pre-native (Bun) launcher there is kept as `butler.previous`. On
  Windows it is instead `butler.exe` in the command directory, bound to the
  version's executable by `butler.exe.target` (see
  [install-layout.md](install-layout.md)).
- **Pointer:** `DATA/bin/butler` (`host/service/cli_launcher.rs`) is the older
  location. It is the same script plus a default `BUTLER_DATA`, and it is only
  ever *repointed*, never created. `install`, `update` and `rollback` point it
  at `AGENT_HOME/current` (and leave it alone when the service they restarted
  runs an Agent from elsewhere); every service start points it at the installation
  that service runs, which is what the App chose when it launches the newer of
  its bundled Agent and `current`. So it always runs the Agent that serves that
  data folder. Only a file with the marker or the exact stale Bun launcher
  (see below) is rewritten, the first
  stale one is kept as `butler.previous`, an existing `butler.previous` is never
  overwritten, and any other file is left alone.
- **The stale Bun launcher** is the program compiled from the pre-native
  `packages/butler-agent/src/interfaces/cli/launcher.ts`. It is recognized by
  content, never by name or size: a file is it only when it contains **all
  four** of `Could not launch Butler CLI with`, `butler.js`, `BUTLER_HOME` and
  `BUTLER_BUN` (scanned up to 512 MiB). Any other file at the path, such as a
  script that merely mentions `butler.js`, is the user's. An installer
  (`install.sh`) that needs to recognize the stale launcher
  must use exactly this rule, or leave the file to `butler install`.
- **Migration:** nothing to do for an existing owner. A `DATA/bin/butler` that
  pointed at the App bundle is repointed to `AGENT_HOME/current` the first time
  a CLI install is activated (it is never created, so a data folder that never
  had one still has none). `uninstall` removes a launcher only when the program
  it runs lies inside the Agent home being removed (a path comparison), so a
  launcher for another home or an App bundle stays.

## Login-time start

`butler service install` writes the definition and asks the manager to load it
(`--files-only` only writes or removes the file). It needs an installed Agent
(`butler install` first): the job runs `AGENT_HOME/current/butler-agent`, never
an App bundle or a legacy directory, and it is refused while the Butler App
supervises the service. `BUTLER_APP_SERVER_HOST`, `BUTLER_APP_SERVER_PORT` and
`BUTLER_SECRET_STORE` are recorded from the installing environment; the job's
`PATH` is fixed (`/usr/local/bin:/usr/bin:/bin` for systemd, plus
`/opt/homebrew/bin` and the sbin directories for launchd), not the shell's.
Values with line breaks are refused, and `%` and `$` are escaped in the unit.

| Host | Definition | Label |
|---|---|---|
| macOS | `~/Library/LaunchAgents/com.hexpy.butler.agent.plist` | `com.hexpy.butler.agent` |
| Linux | `${XDG_CONFIG_HOME:-~/.config}/systemd/user/butler-agent.service` | `butler-agent.service` |
| Windows | not supported yet (the platform API reports `Unsupported`) | |

The definition runs
`AGENT_HOME/current/butler-agent ... service run --data DATA --detached --if-absent`.
Crash-only restart (`KeepAlive.SuccessfulExit=false`, `Restart=on-failure`)
relies on the stop-intent contract: `butler stop` and SIGTERM make the service
exit 0, which the manager does not restart. `--if-absent` makes `service run`
exit 0 when an instance already owns DATA.

**The manager is per user, not per `HOME`.** A launchd job or a systemd user
unit of this label is the same one whatever `HOME` a process runs with, so a
sandboxed `HOME` isolates nothing. `BUTLER_SERVICE_MANAGER=off` switches every
manager request off: jobs read as not loaded, `start`/`stop`/`restart` fail as
disabled, `service install`/`uninstall` only write or remove the file. The E2E
harness sets it for every command; only INS-14 turns it on.

**A supervised instance stays supervised.** The job is *this DATA's* only when
its registered definition names this data folder (`--data`) and runs a program
from the Agent home; a registration for another data folder, an App bundle or
another home is left alone. A signal sent straight to the process (the SIGKILL
`butler stop` escalates to after its grace period) looks like a crash to the
manager. So, for this DATA's job:

- a stop that outlives its grace period goes through the manager (`launchctl
  bootout`, `systemctl --user stop`) instead of a kill; when the manager cannot
  be asked at that moment, nothing is killed and the stop fails
  (`native_service_manager_unavailable`). The systemd unit also carries
  `RestartPreventExitStatus=SIGKILL`, and `TimeoutStopSec` / `ExitTimeOut` are
  20 s, so the manager's own stop is bounded;
- `start` goes through the manager whenever the definition is registered and
  ours (it loads an unloaded job again), so the service is supervised even
  after `butler stop` unloaded it;
- `restart` writes the stop intent and makes one request to the manager
  (`systemctl --user restart --no-block`, or for launchd unload, wait for the
  old process by pid and start time, load again with one retry), so no process
  the job owns has to survive it: a restart from a shell inside the unit, from
  `update --apply`, or the service's own request (the restart handoff, which
  then spawns no helper) works. A `spawned` handoff whose helper is gone is
  marked done when the next instance becomes ready.

When no job of this DATA is registered none of this applies and the CLI starts
and stops the service itself.

The systemd unit has no `WorkingDirectory=`: a user unit starts in the home
directory and the service takes its data folder from `--data`; `ExecStart=`
words are quoted with `%` and `$` doubled, `Environment=` values with `%`
doubled (`$` is literal there). Line breaks in any value are refused.

The labels differ from the legacy `com.hexpy.butler` / `butler.service` that the
App's one-time migration removes (`app-legacy-service-migration.mjs`), so that
migration can never delete a registration made by the CLI. There is no
migration of the legacy labels in the CLI; the App owns it. `uninstall` removes
a registration only when its program lies inside the Agent home (a path-component
comparison, so `.../agent` does not own `.../agent-home`).

E2E registers with `--files-only` and never reaches the real manager
(`BUTLER_SERVICE_MANAGER=off`). INS-14 runs a real `systemd --user` job on
Linux CI (skipped where the runner has no user manager) with a data folder whose
name has a space and a non-ASCII letter, and covers stop staying stopped, a
stopped-process forced stop, start, restart, a restart from inside the unit's
cgroup, and update.

## Uninstall

Only what the installer put in place is removed: version directories,
`current`/`previous`, staging leftovers and the lock inside the Agent home (a
foreign file there stays, and keeps the directory); the launchers that carry the
marker and run the Agent home; a registration that runs a program from the Agent
home. Directories named `<version>-rust-<sha8>` by an earlier installer are
listed as versions (verified by their own manifest) and can be rolled back to,
but are never pruned or removed. Deletion never follows symlinks, and read-only
(archive-extracted) trees are made writable first. On Windows, a `butler.exe`
that is running the uninstall is kept as `butler.exe.old`, because Windows
cannot delete the last link of a running image; a later `butler install`
that writes the command deletes it.
Nothing is deleted while a run of a registered Windows logon task from the Agent
home is still queued or going: deleting the task does not end it, so uninstall
waits, stopping the service when it comes up, and after 30 seconds fails with
nothing deleted.

`--purge-data` also deletes the data folder, but refuses (`unsafe_path`) a
folder that is a symbolic link *as named* (before its links are resolved), one
that does not look like a Butler data folder (`butler.config.json`, `state`,
`agent-runtime` or `config`), the home directory or one of its parents, a system
folder, and anything that contains or lies in the Agent home. It holds the DATA
admission lock (the one `start`, `stop` and `restart` take) while it deletes, so
a start cannot race the deletion. The App bundle is never touched.
The command shows the folder path and deletes only after you type `y` on a
terminal (`--yes` alone, `--json`, and piped input never confirm deletion).

## App

INS-15 covers this end to end: Node runs the App's resolver against an Agent
home `butler install` wrote (bundled newer, installed older, installed newer,
after a rollback).

`bundled-native-agent.mjs` (`resolveNativeAgentInstallation`, packaged App)
compares the bundled Agent's version with `AGENT_HOME/current`'s manifest
(same rules and environment as the CLI, `BUTLER_AGENT_HOME`) and launches the
newer; equal versions keep the bundled one. It re-resolves at every launch, so
a restart the App carries out after `butler update` starts the new version. The
App-managed launchd bridge (legacy) still uses the bundled Agent.

## `butler version` in App layouts

`payload_provenance` looked for `native-agent-manifest.json` in the
installation root. An App does not put it there: the installation root is the
package directory (`/opt/butler/Butler-linux-x64`) or the app bundle
(`Butler.app`), while the manifest sits with the payload, in
`resources/bundled-agent/` or `Contents/Resources/bundled-agent/`. The lookup
found nothing, so `version` said "unavailable" and `doctor` warned. The payload
root is now the parent of the resource root when that lies inside the
installation root (a standalone installation: the root itself), for the
manifest, the binary and resource paths, and the launcher check. `app_version`
already read it that way. INS-03 runs both App shapes.

## Platform domain API (`butler-platform`)

- `user_dirs::agent_home()`, `command_dir()`: per-OS defaults and the
  `BUTLER_AGENT_HOME` / `BUTLER_BIN_DIR` overrides.
- `install_link::{point, read, remove}`: atomic `current`/`previous` (relative
  symlink; a pointer file on Windows).
- `command_launcher::{data_ownership, data_is_current, write_data,
  data_program, remove_data, default_path, data_file_name}`: the command, its
  ownership and safe replacement (`sh` script; a bound `butler.exe` hardlink on
  Windows).
- `service_registration::{install, uninstall, status, is_owned_by, render,
  definition_path, manager, job, start, stop, restart,
  login_start_running}` with
  `Activation::{Load, FilesOnly}`: launchd, systemd `--user`, and per-user
  Windows Task Scheduler logon tasks. Windows verifies ownership through
  `schtasks /Query /XML` before replacing or removing a task. `job()` says whether the manager has the job
  loaded and which pid it runs; `start`/`stop`/`restart` are requests to the
  manager.
- `secure_fs::remove_tree`: removal without following links, after making the
  tree writable.
