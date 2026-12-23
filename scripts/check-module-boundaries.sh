#!/bin/sh
set -eu

ROOT=${BOUNDARY_ROOT:-.}
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CHECK_OUTPUT=${TMPDIR:-/tmp}/assetiweave-boundary-check.$$.out
trap 'rm -f "$CHECK_OUTPUT"' EXIT HUP INT TERM

fail=0
require_existing_target() {
  target=$1
  if [ "${BOUNDARY_ALLOW_MISSING_PATHS:-0}" = "1" ]; then
    return 0
  fi
  if [ ! -e "$target" ]; then
    printf '%s\n' "BOUNDARY DEAD PATH: $target does not exist"
    fail=1
    exit 1
  fi
}

check_absent() {
  pattern=$1
  scope=$2
  require_existing_target "$scope"
  if grep -R -n -E "$pattern" "$scope" >"$CHECK_OUTPUT" 2>/dev/null; then
    cat "$CHECK_OUTPUT"
    fail=1
  fi
}

check_max() {
  baseline=$1
  pattern=$2
  scope=$3
  require_existing_target "$scope"
  grep -R -n -E --include='*.rs' "$pattern" "$scope" >"$CHECK_OUTPUT" 2>/dev/null || true
  count=$(wc -l <"$CHECK_OUTPUT" | tr -d ' ')
  if [ "$count" -gt "$baseline" ]; then
    cat "$CHECK_OUTPUT"
    printf '%s\n' "BOUNDARY VIOLATION: $pattern count $count exceeds baseline $baseline"
    fail=1
  fi
}

check_absent_production() {
  pattern=$1
  scope=$2
  require_existing_target "$scope"
  if ! node "$SCRIPT_DIR/check-rust-production-pattern.mjs" "$scope" "$pattern" >"$CHECK_OUTPUT" 2>&1; then
    cat "$CHECK_OUTPUT"
    fail=1
  fi
}

require_path() {
  path=$1
  if [ "${BOUNDARY_ALLOW_MISSING_ALLOWLIST:-0}" = "1" ]; then
    return 0
  fi
  if [ ! -e "$path" ]; then
    printf '%s\n' "BOUNDARY CONFIGURATION ERROR: canonical path does not exist: $path"
    fail=1
  fi
}

BACKEND_ROOT="$ROOT/backend/asset_core/src"
DESKTOP_ROOT="$ROOT/desktop/src"

# Canonical paths for the pure-kernel layout (ADR-0029 T14). Keeping these
# checks explicit prevents a moved/deleted path from silently disabling a rule.
require_path "$BACKEND_ROOT/contracts"
require_path "$BACKEND_ROOT/db"
require_path "$BACKEND_ROOT/events"
require_path "$BACKEND_ROOT/extensions"
require_path "$BACKEND_ROOT/host"
require_path "$BACKEND_ROOT/maintenance"
require_path "$BACKEND_ROOT/runtime"
require_path "$BACKEND_ROOT/tasks"
require_path "$BACKEND_ROOT/host/host_process.rs"
require_path "$ROOT/backend/agent_engine/src/infrastructure/process/managed_process.rs"
require_path "$ROOT/backend/agent_engine/src/infrastructure/protocol/acp.rs"
require_path "$ROOT/backend/agent_engine/src/infrastructure/registry.rs"
require_path "$ROOT/backend/memory/src/domain/evidence"
require_path "$ROOT/backend/skills/src/domain/mounting/read_models.rs"

if [ -f "$BACKEND_ROOT/lib.rs" ] || [ "${BOUNDARY_ALLOW_MISSING_ALLOWLIST:-0}" != "1" ]; then
  if ! node "$SCRIPT_DIR/check-backend-root-layout.mjs" "$ROOT" >"$CHECK_OUTPUT" 2>&1; then
    cat "$CHECK_OUTPUT"
    fail=1
  fi
fi

# C-PROCESS-01 & B2-P03C: host_process must not retain sync runner primitives
check_absent 'libc::kill|process_group\(0\)|std::thread::spawn|thread::sleep|std::process::Command' \
  "$BACKEND_ROOT/host/host_process.rs"

# Tauri wrappers must reuse the process runtime and keyed locks, not reopen a
# database or serialize all commands behind the removed global mutex.
check_absent_production 'state\.lock|AppService::open_with_db_path' "$DESKTOP_ROOT/adapters"

# Tauri commands must route application-facing log operations through AppService.
check_absent_production 'asset_core::host::(logs::)?logs_(get_snapshot|open_log_directory|write_operation)' \
  "$DESKTOP_ROOT/adapters/tauri/commands"
check_absent_production 'asset_core::host::logs(\s+as\s+[A-Za-z_][A-Za-z0-9_]*|\s*[,;}])' \
  "$DESKTOP_ROOT/adapters/tauri/commands"
check_absent_production 'asset_core::host::\s*\{[^;]*logs\s*::\s*\{[^}]*logs_(get_snapshot|open_log_directory|write_operation)' \
  "$DESKTOP_ROOT/adapters/tauri/commands"
check_absent_production 'AgentExecutionRuntime|AiExecutionRequest|state\.agent_runtime|runtime\.execute\(' \
  "$DESKTOP_ROOT/adapters/tauri"
check_absent 'agent_runtime[[:space:]]*:' "$DESKTOP_ROOT/adapters/app_state.rs"

# The store boundary must not materialize official adapter files or invoke
# filesystem-backed adapter discovery during normal SQL persistence.
check_absent 'ensure_official_conversation_adapters' "$ROOT/backend/conversations/src/store"

# Generated contract metadata remains the only risk/confirmation source.
check_absent 'SurfaceMapping.*risk|SurfaceMapping.*confirmation' \
  "$DESKTOP_ROOT/adapters/engine/surface_mapping.rs"

# Catalog v2 consumes the version-neutral installer spec directly. A legacy
# catalog item may remain behind the compatibility mapper, but not in v2.
check_absent 'ConversationScriptCatalogItem|ConversationScriptCatalogSource' \
  "$ROOT/backend/conversations/src/service/conversation_adapter_catalog_v2.rs"

# Installer Core is a module-level boundary: it consumes InstallSpec directly
# and must not import legacy Script Catalog item/source types anywhere.
check_absent 'ConversationScriptCatalog(Item|Source)' \
  "$ROOT/backend/conversations/src/service/conversation_adapter_installer.rs"
check_absent 'pub\(super\) fn install_conversation_adapter_package_from_spec' \
  "$ROOT/backend/conversations/src/service/conversation_script_catalog"

# TaskRuntime is the only lifecycle authority. The extension coordinator may
# translate keys, but it must not grow a second reservation map or projection
# cleanup path.
check_absent 'collections::(HashMap|BTreeMap)|sync::.*(Mutex|RwLock)' \
  "$BACKEND_ROOT/extensions/lifecycle.rs"
check_absent 'lifecycle\.(release|finish_projection)' \
  "$DESKTOP_ROOT/adapters/tauri/background_tasks"

# The service boundary is runtime-backed in both production and test builders.
check_absent 'runtime: Option<Arc<(AppRuntime|AppHost)>>' \
  "$ROOT/backend/asset_service/src/service.rs"

# Application owns startup sequencing; Runtime accepts prepared resources and
# owns runtime state without depending back on Application.
check_absent_production 'store::open_migrated_pool|ensure_app_library_dirs|TargetCatalog::load_with_overrides|seed_defaults_with_catalog|seed_tenant_defaults_with_catalog|reconcile_tenants_with_target_catalog|ensure_official_conversation_adapters|materialize_and_seed_builtin_adapters|recover_startup|migrate_legacy_assignments|prepare_startup_health_refresh' \
  "$ROOT/backend/asset_service/src/host.rs"

check_absent 'impl From<String> for AppError|impl From<&str> for AppError' \
  "$BACKEND_ROOT/contracts/error.rs"

# Agent Market must preserve typed errors across the Application boundary.
check_absent 'AppError::Legacy|map_err\([^)]*to_string' \
  "$ROOT/backend/asset_service/src/agents"

# Managed child-process ownership lives under Infrastructure, not the legacy
# Agent definitions/protocol namespace. Check direct and grouped imports in
# the execution backend that consumes this process seam.
check_absent_production 'backend::agents::types|crate::backend::agents::types' \
  "$ROOT/backend/agent_engine/src/infrastructure/agent_execution"

# The builtin catalog is used only to recognize the previous defaults during
# the one-time migration; runtime path/default code consumes the active catalog.
check_max 0 'TargetCatalog::builtin\(' "$BACKEND_ROOT/host/host_paths.rs"

# Monotonic migration baselines from SPEC-01/SPEC-02.
check_max 23 'block_on' "$DESKTOP_ROOT"
check_max 0 'Legacy\(' "$DESKTOP_ROOT"
check_absent '(^|[^A-Za-z0-9_])LegacyResult([^A-Za-z0-9_]|$)' \
  "$DESKTOP_ROOT"
check_absent_production 'open_with_db_path' "$DESKTOP_ROOT/adapters"
check_max 0 '(^|[^A-Za-z0-9_])Result<[^<>]*, ?String>' "$BACKEND_ROOT/contracts"
check_absent '(^|[^A-Za-z0-9_])LegacyResult([^A-Za-z0-9_]|$)' \
  "$BACKEND_ROOT/contracts"

# Keep synchronous bridges monotonic per module, not only in the aggregate.
# All backend kernel modules are strictly zero.
while IFS='|' read -r scope baseline; do
  [ -z "$scope" ] && continue
  case "$scope" in '#'*) continue ;; esac
  check_max "$baseline" 'block_on' "$ROOT/$scope"
done <<'BLOCK_ON_BASELINE_EOF'
desktop/src/adapters|10
backend/asset_core/src/contracts|0
backend/asset_core/src/db|0
backend/asset_core/src/events|0
backend/asset_core/src/extensions|0
backend/asset_core/src/host|0
backend/asset_core/src/maintenance|0
backend/asset_core/src/runtime|0
backend/asset_core/src/tasks|0
backend/asset_service/src|0
backend/brand_icons/src|0
backend/skills/src|0
backend/accounts/src|0
backend/conversations/src|0
backend/memory/src|0
backend/web_bridge/src|0
BLOCK_ON_BASELINE_EOF

# Monotonic error flow guards (Issue #2 / ERR-00)
check_max 20 '(^|[^A-Za-z0-9_])Result<[^<>]*, ?String>' "$DESKTOP_ROOT"
check_max 250 'map_err\(AppError::external\)' "$BACKEND_ROOT"
check_max 25 'AppError::External\([^)]*\.to_string\(\)' "$BACKEND_ROOT"

# Runtime layer must not introduce cross-module String results
check_absent '(^|[^A-Za-z0-9_])Result<[^<>]*, ?String>' "$BACKEND_ROOT/runtime"

# Runtime layer must not expand map_err(AppError::external), and runtime core forbids it entirely
check_max 0 'map_err\(AppError::external\)' "$BACKEND_ROOT/runtime"
check_absent 'map_err\(AppError::external\)' "$ROOT/backend/asset_service/src/host.rs"
check_absent 'map_err\(AppError::external\)' "$BACKEND_ROOT/contracts/error.rs"

# Known typed errors must not be mapped to string losing source
check_absent '(sqlx::Error|io::Error|HostProcessError).*to_string\(\)' "$BACKEND_ROOT/runtime"

# ProviderAdapter::read_usage_limits_for guard must not be overridden outside agent_contracts/src/adapter.rs
USAGE_GUARD_OVERRIDES=$(grep -R -n -E --include='*.rs' 'fn[[:space:]]+read_usage_limits_for\b' "$ROOT/backend" "$ROOT/desktop" 2>/dev/null \
  | grep -v -E 'backend/agent_contracts/src/adapter\.rs:' || true)
if [ -n "$USAGE_GUARD_OVERRIDES" ]; then
  printf '%s\n' "MANUAL_ONLY USAGE GUARD VIOLATION: read_usage_limits_for must only be defined in agent_contracts/src/adapter.rs:"
  printf '%s\n' "$USAGE_GUARD_OVERRIDES"
  fail=1
fi

# Frontend architecture boundaries: enforce services-only Tauri IPC via ESLint
if [ -f "$ROOT/package.json" ]; then
  if ! (cd "$ROOT" && node scripts/lint-architecture.mjs); then
    fail=1
  fi
fi

# Runtime bridge zero-match check (Issue #24 / B2-R14)
# 1. Backend code must never contain runtime bridges (block_on/run_sync/Tokio Runtime)
BACKEND_BRIDGE_SCOPES=""
for crate in asset_core asset_service brand_icons skills accounts conversations memory web_bridge; do
  if [ -d "$ROOT/backend/$crate/src" ]; then
    BACKEND_BRIDGE_SCOPES="$BACKEND_BRIDGE_SCOPES $ROOT/backend/$crate/src"
  fi
done
# shellcheck disable=SC2086
BACKEND_BRIDGE_HITS=$(if [ -n "$BACKEND_BRIDGE_SCOPES" ]; then grep -R -n -E --include='*.rs' '\.(block_on|run_sync)\(|tokio::runtime::Runtime' $BACKEND_BRIDGE_SCOPES 2>/dev/null || true; fi)
if [ -n "$BACKEND_BRIDGE_HITS" ]; then
  printf '%s\n' "RUNTIME BRIDGE VIOLATION: backend code contains runtime bridges (zero-tolerance):"
  printf '%s\n' "$BACKEND_BRIDGE_HITS"
  fail=1
fi

# 2. Non-entry files must not construct Tokio Runtime or call block_on/run_sync
NON_ENTRY_BRIDGE_HITS=$(grep -R -n -E --include='*.rs' '\.(block_on|run_sync)\(|tokio::runtime::Runtime' "$DESKTOP_ROOT" 2>/dev/null \
  | grep -v -E "(desktop|src-tauri)/src/(lib|main)\.rs" || true)
if [ -n "$NON_ENTRY_BRIDGE_HITS" ]; then
  printf '%s\n' "RUNTIME BRIDGE VIOLATION: non-entry files contain runtime bridges:"
  printf '%s\n' "$NON_ENTRY_BRIDGE_HITS"
  fail=1
fi

# Backend line limit check: warn above 500 lines, fail above 1000 lines for production files
if [ -d "$BACKEND_ROOT" ]; then
  if ! node "$SCRIPT_DIR/check-backend-line-limits.mjs" "$ROOT"; then
    fail=1
  fi
fi

# Frontend line limit check: same 500/1000 thresholds over .ts/.tsx business
# sources, with a ratchet baseline for existing oversize modules.
if [ -d "$ROOT/frontend/src" ]; then
  if ! node "$SCRIPT_DIR/check-frontend-line-limits.mjs" "$ROOT"; then
    fail=1
  fi
fi

# ADR-0017 私有任务事件棘轮：桌面宿主里的私有 *-task-updated 通道只准收缩。
if [ -d "$DESKTOP_ROOT" ]; then
  if ! node "$SCRIPT_DIR/check-private-task-events.mjs" "$ROOT"; then
    fail=1
  fi
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
printf '%s\n' 'module boundary checks passed'
