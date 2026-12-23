#!/bin/sh
set -eu

ROOT=$(mktemp -d "${TMPDIR:-/tmp}/assetiweave-boundaries.XXXXXX")
trap 'rm -rf "$ROOT"' EXIT HUP INT TERM
export BOUNDARY_ALLOW_MISSING_ALLOWLIST=1
export BOUNDARY_ALLOW_MISSING_PATHS=1

write_kernel_layout() {
  rm -rf "$ROOT/backend" "$ROOT/desktop"
  SRC="$ROOT/backend/asset_core/src"
  for dir in contracts db events extensions host maintenance runtime tasks; do
    mkdir -p "$SRC/$dir"
  done
  cat >"$SRC/lib.rs" <<'LIBSRC'
pub mod contracts;
pub mod db;
pub mod events;
pub mod extensions;
pub mod host;
pub mod maintenance;
pub mod runtime;
pub mod tasks;
LIBSRC
  mkdir -p "$ROOT/desktop/src/adapters/tauri"
  printf '%s\n' 'pub fn placeholder() {}' >"$ROOT/desktop/src/lib.rs"
}

run_boundaries() {
  BOUNDARY_ROOT="$ROOT" sh scripts/check-module-boundaries.sh >"$ROOT/boundaries.out" 2>&1
}

expect_rejected() {
  name=$1
  if run_boundaries; then
    cat "$ROOT/boundaries.out"
    printf '%s\n' "self-test failed: invalid fixture accepted: $name"
    exit 1
  fi
}

write_kernel_layout
if ! run_boundaries; then
  cat "$ROOT/boundaries.out"
  printf '%s\n' 'self-test failed: valid kernel layout rejected'
  exit 1
fi

# --- root layout guard fixtures ---
write_kernel_layout
mkdir -p "$ROOT/backend/asset_core/src/application"
printf '%s\n' 'pub mod application;' >>"$ROOT/backend/asset_core/src/lib.rs"
expect_rejected legacy-four-layer-module

write_kernel_layout
mkdir -p "$ROOT/backend/asset_core/src/legacy"
expect_rejected stray-root-directory

write_kernel_layout
printf '%s\n' 'pub mod legacy;' >>"$ROOT/backend/asset_core/src/lib.rs"
expect_rejected unexpected-root-module

write_kernel_layout
printf '%s\n' 'pub use self as backend;' >>"$ROOT/backend/asset_core/src/lib.rs"
expect_rejected backend-self-alias

write_kernel_layout
printf '%s\n' 'pub use asset_core as backend;' >>"$ROOT/backend/asset_core/src/lib.rs"
expect_rejected backend-alias-reexport

write_kernel_layout
printf '%s\n' '#[cfg(test)]' 'pub mod db;' >"$ROOT/backend/asset_core/src/lib.rs"
expect_rejected cfg-gated-kernel-module

# --- boundary rule fixtures ---
write_kernel_layout
mkdir -p "$ROOT/backend/asset_core/src/host"
printf '%s\n' 'use std::process::Command;' >"$ROOT/backend/asset_core/src/host/host_process.rs"
expect_rejected host-process-sync-command

write_kernel_layout
mkdir -p "$ROOT/backend/asset_core/src/host"
printf '%s\n' 'pub fn spawn() {}' >"$ROOT/backend/asset_core/src/host/host_process.rs"
if ! run_boundaries; then
  cat "$ROOT/boundaries.out"
  printf '%s\n' 'self-test failed: clean host_process rejected'
  exit 1
fi

write_kernel_layout
mkdir -p "$ROOT/desktop/src/adapters"
printf '%s\n' 'fn bad() { state.lock(); }' >"$ROOT/desktop/src/adapters/bad.rs"
expect_rejected desktop-state-lock

write_kernel_layout
mkdir -p "$ROOT/desktop/src/adapters/tauri/commands"
printf '%s\n' 'fn bad() { asset_core::host::logs::logs_get_snapshot(); }' >"$ROOT/desktop/src/adapters/tauri/commands/bad.rs"
expect_rejected tauri-direct-kernel-log-call

write_kernel_layout
mkdir -p "$ROOT/backend/skills/src"
printf '%s\n' 'fn bad(rt: &Handle) { rt.block_on(async {}); }' >"$ROOT/backend/skills/src/bad.rs"
expect_rejected slice-runtime-bridge

write_kernel_layout
mkdir -p "$ROOT/backend/future_slice/src"
printf '%s\n' 'fn bad(rt: &Handle) { rt.block_on(async {}); }' >"$ROOT/backend/future_slice/src/bad.rs"
expect_rejected dynamically-discovered-future-crate-runtime-bridge

# --- boundary script no longer depends on retired four-layer guards/env ---
if grep -q "BOUNDARY_REQUIRE_FOUR_BACKEND_ROOTS\|check-backend-layer-dependencies\|report-backend-legacy-modules" scripts/check-module-boundaries.sh; then
  printf '%s\n' 'self-test failed: retired four-layer guard references remain in check-module-boundaries.sh'
  exit 1
fi

printf '%s\n' 'module boundary self-tests passed'
