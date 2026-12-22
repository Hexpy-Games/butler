#!/usr/bin/env bash
# Isolate a test/check command without leaking its HOME or BUTLER_DATA.
set -euo pipefail
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
run_root=$(mktemp -d "${TMPDIR:-/tmp}/butler-e2e-run.XXXXXX")
cleanup() {
  # Entries of a write-protected directory (install snapshots, plugin stores) cannot be removed.
  find "$run_root" -type d ! -perm -700 -exec chmod u+rwx {} \; || true
  rm -rf "$run_root"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export HOME="$run_root/home" BUTLER_DATA="$run_root/data" TMPDIR="$run_root/tmp"
mkdir -p "$HOME" "$BUTLER_DATA" "$TMPDIR"
"$@"
