//! Host-owned conversation runtime helpers, externalized into the managed
//! user directory.
//!
//! The scripts embedded here (`payload-policy.mjs`, `reproject-runner.mjs`,
//! `shell-projector.cjs`, `projector-adapter.cjs` and their manifest) drive the
//! host's own command projection and legacy session reprojection. They are not
//! adapter plugin copies: the authoritative copy of every conversation adapter
//! lives in the managed user directory (`conversation-adapters/**`) and is only
//! ever read by [`super::official`].
//!
//! The authoritative location for these helpers is
//! `$ASSETIWEAVE_HOME/conversation-adapters/common/`. Runners resolve the
//! external file directly, so a user edit takes effect on the next sync without
//! recompiling the binary. The embedded copies are released only when the
//! target file is missing; an existing file is never overwritten, so user edits
//! stay authoritative.
//!
//! `web-plugin-sdk.cjs` is deliberately **not** part of this set (#337): it is a
//! plugin-side SDK, not host glue. Since #335 every web adapter package ships
//! its own copy and only reads `ASSETIWEAVE_WEB_PLUGIN_SDK` as an override, so
//! the binary must not carry SDK source nor silently materialize it into
//! `common/` — that would mix plugin code with host code and let a stale host
//! copy shadow the SDK a package was tested against.

use crate::model::{ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState};
use asset_core::contracts::infra_error::{InfraError, InfraResult};
use asset_core::runtime::app_settings::conversation_adapter_dir;
use chrono::Utc;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const COMMON_RUNTIME_DIR_NAME: &str = "common";
pub const PAYLOAD_POLICY_FILE_NAME: &str = "payload-policy.mjs";
pub const REPROJECT_RUNNER_FILE_NAME: &str = "reproject-runner.mjs";
pub const SHELL_PROJECTOR_FILE_NAME: &str = "shell-projector.cjs";
pub const SHELL_PROJECTOR_ADAPTER_FILE_NAME: &str = "projector-adapter.cjs";
pub const SHELL_PROJECTOR_MANIFEST_FILE_NAME: &str = "projector-manifest.json";

/// Every host-owned helper that lives in `common/`.
///
/// Plugins never appear here: a package carries its own runtime files, and the
/// only shared code the host owns is its own projection/reprojection pipeline.
pub const COMMON_RUNTIME_FILES: [&str; 5] = [
    PAYLOAD_POLICY_FILE_NAME,
    REPROJECT_RUNNER_FILE_NAME,
    SHELL_PROJECTOR_FILE_NAME,
    SHELL_PROJECTOR_ADAPTER_FILE_NAME,
    SHELL_PROJECTOR_MANIFEST_FILE_NAME,
];

const PAYLOAD_POLICY_SCRIPT: &str =
    include_str!("../../../../../builtin-assets/adapters/common/payload-policy.mjs");
const REPROJECT_RUNNER_SCRIPT: &str =
    include_str!("../../../../../builtin-assets/adapters/common/reproject-runner.mjs");
const SHELL_PROJECTOR_SCRIPT: &str =
    include_str!("../../../../../builtin-assets/adapters/common/shell-projector.cjs");
const SHELL_PROJECTOR_ADAPTER_SCRIPT: &str =
    include_str!("../../../../../builtin-assets/adapters/common/projector-adapter.cjs");
pub const PAYLOAD_POLICY_DIR_NAME: &str = "payload-policy";
const PAYLOAD_POLICY_SUBMODULES: [(&str, &str); 12] = [
    (
        "ambient-compactor.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/ambient-compactor.mjs"
        ),
    ),
    (
        "diff-and-meta.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/diff-and-meta.mjs"
        ),
    ),
    (
        "git-ambient.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/git-ambient.mjs"
        ),
    ),
    (
        "reasoning-compactor.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/reasoning-compactor.mjs"
        ),
    ),
    (
        "reprojection.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/reprojection.mjs"
        ),
    ),
    (
        "session-normalizer.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/session-normalizer.mjs"
        ),
    ),
    (
        "shell-ambient.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/shell-ambient.mjs"
        ),
    ),
    (
        "shell-pipeline.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/shell-pipeline.mjs"
        ),
    ),
    (
        "skill-mentions.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/skill-mentions.mjs"
        ),
    ),
    (
        "turn-continuation-engine.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/turn-continuation-engine.mjs"
        ),
    ),
    (
        "turn-continuation-policy.mjs",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/turn-continuation-policy.mjs"
        ),
    ),
    (
        "turn-continuation-rules.json",
        include_str!(
            "../../../../../builtin-assets/adapters/common/payload-policy/turn-continuation-rules.json"
        ),
    ),
];

const SHELL_PROJECTOR_MANIFEST: &str =
    include_str!("../../../../../builtin-assets/adapters/common/projector-manifest.json");

/// Authoritative file names inside `common/payload-policy/`, derived from [`PAYLOAD_POLICY_SUBMODULES`].
pub fn payload_policy_submodule_files() -> impl Iterator<Item = &'static str> {
    PAYLOAD_POLICY_SUBMODULES.iter().map(|(name, _)| *name)
}

static COMMON_RUNTIME_MATERIALIZE_LOCK: Mutex<()> = Mutex::new(());

fn lock_materialization() -> InfraResult<std::sync::MutexGuard<'static, ()>> {
    COMMON_RUNTIME_MATERIALIZE_LOCK
        .lock()
        .map_err(|_| InfraError::external("conversation runtime helper lock poisoned"))
}

/// Resolve the authoritative `common/` directory inside the managed root.
pub fn common_runtime_dir() -> InfraResult<PathBuf> {
    Ok(conversation_adapter_dir()?.join(COMMON_RUNTIME_DIR_NAME))
}

/// Ensure every host-owned helper exists on disk and return the `common/` dir.
pub fn ensure_common_runtime_scripts() -> InfraResult<PathBuf> {
    let root = common_runtime_dir()?;
    ensure_common_runtime_scripts_at(&root)
}

/// Same as [`ensure_common_runtime_scripts`] against an explicit root.
pub fn ensure_common_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    let _guard = lock_materialization()?;
    materialize_common_runtime_scripts_at(root)
}

/// Release missing fallback helpers into `root` without touching existing files.
///
/// The caller is responsible for serialization; public entry points go through
/// [`ensure_common_runtime_scripts_at`].
pub fn materialize_common_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    fs::create_dir_all(root)?;
    write_if_missing(
        &root.join(PAYLOAD_POLICY_FILE_NAME),
        PAYLOAD_POLICY_SCRIPT.as_bytes(),
    )?;
    let policy_dir = root.join(PAYLOAD_POLICY_DIR_NAME);
    fs::create_dir_all(&policy_dir)?;
    for (file_name, contents) in PAYLOAD_POLICY_SUBMODULES {
        write_if_missing(&policy_dir.join(file_name), contents.as_bytes())?;
    }
    let runner_created = write_if_missing(
        &root.join(REPROJECT_RUNNER_FILE_NAME),
        REPROJECT_RUNNER_SCRIPT.as_bytes(),
    )?;
    write_if_missing(
        &root.join(SHELL_PROJECTOR_FILE_NAME),
        SHELL_PROJECTOR_SCRIPT.as_bytes(),
    )?;
    let adapter_created = write_if_missing(
        &root.join(SHELL_PROJECTOR_ADAPTER_FILE_NAME),
        SHELL_PROJECTOR_ADAPTER_SCRIPT.as_bytes(),
    )?;
    write_if_missing(
        &root.join(SHELL_PROJECTOR_MANIFEST_FILE_NAME),
        SHELL_PROJECTOR_MANIFEST.as_bytes(),
    )?;
    if runner_created {
        make_executable(&root.join(REPROJECT_RUNNER_FILE_NAME))?;
    }
    if adapter_created {
        make_executable(&root.join(SHELL_PROJECTOR_ADAPTER_FILE_NAME))?;
    }
    Ok(root.to_path_buf())
}

/// Resolve the reproject runner from `common/`, releasing the fallback only
/// when the external script is missing.
pub fn ensure_reproject_runner_scripts() -> InfraResult<PathBuf> {
    let root = ensure_common_runtime_scripts()?;
    Ok(root.join(REPROJECT_RUNNER_FILE_NAME))
}

/// Resolve the core shell command projector from `common/`, releasing missing
/// helpers only when needed.
pub fn ensure_shell_command_projector() -> InfraResult<ConversationAdapter> {
    let root = ensure_common_runtime_scripts()?;
    validate_common_shell_projector(&root)
}

/// Same as [`ensure_shell_command_projector`] against an explicit `common/` directory.
pub fn ensure_shell_command_projector_at(root: &Path) -> InfraResult<ConversationAdapter> {
    let root = ensure_common_runtime_scripts_at(root)?;
    validate_common_shell_projector(&root)
}

#[allow(dead_code)]
pub async fn run_reproject_runner(
    runner_path: &Path,
    node_program: &Path,
    payload_json: &[u8],
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> InfraResult<Vec<u8>> {
    use std::process::Stdio;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut command = tokio::process::Command::new(node_program);
    command
        .arg(runner_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|err| {
        InfraError::external(format!(
            "failed to spawn reproject runner with {}: {err}",
            node_program.display()
        ))
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload_json)
            .await
            .map_err(InfraError::from)?;
        stdin.shutdown().await.map_err(InfraError::from)?;
    }
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let status = if let Some(token) = cancellation {
        tokio::select! {
            _ = token.cancelled() => {
                let _ = child.kill().await;
                return Err(InfraError::Cancelled(
                    "reproject runner cancelled".to_string(),
                ));
            }
            res = child.wait() => res.map_err(InfraError::from)?,
        }
    } else {
        child.wait().await.map_err(InfraError::from)?
    };
    let mut stdout = Vec::new();
    if let Some(ref mut pipe) = stdout_pipe {
        pipe.read_to_end(&mut stdout)
            .await
            .map_err(InfraError::from)?;
    }
    let mut stderr = Vec::new();
    if let Some(ref mut pipe) = stderr_pipe {
        pipe.read_to_end(&mut stderr)
            .await
            .map_err(InfraError::from)?;
    }
    if !status.success() {
        let stderr_text = String::from_utf8_lossy(&stderr);
        return Err(InfraError::external(format!(
            "reproject runner failed ({status}): {}",
            stderr_text.trim()
        )));
    }
    Ok(stdout)
}

fn validate_common_shell_projector(root: &Path) -> InfraResult<ConversationAdapter> {
    let manifest_path = root.join(SHELL_PROJECTOR_MANIFEST_FILE_NAME);
    let validation =
        super::external::validate_external_adapter_manifest(&manifest_path.to_string_lossy())?;
    let now = Utc::now().to_rfc3339();
    Ok(ConversationAdapter {
        id: validation.manifest.id.clone(),
        name: validation.manifest.name.clone(),
        kind: ConversationAdapterKind::External,
        version: validation.manifest.version.clone(),
        enabled: true,
        manifest_path: Some(validation.manifest_path.clone()),
        executable_path: Some(validation.executable_path.clone()),
        content_hash: Some(validation.content_hash.clone()),
        trusted_hash: Some(validation.content_hash.clone()),
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: Some(validation.manifest.protocol_version),
        capabilities: validation.manifest.capabilities.clone(),
        input_kinds: validation.manifest.input_kinds.clone(),
        card_contract_version: validation.manifest.card_contract_version,
        card_kinds: validation.manifest.card_kinds.clone(),
        projection_version: validation.manifest.projection_version,
        app_kind: validation.manifest.app_kind.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

/// Release a fallback helper file only when it is missing.
///
/// Returns whether the file was written. An existing file is never touched —
/// neither its bytes nor its permissions.
fn write_if_missing(path: &Path, bytes: &[u8]) -> InfraResult<bool> {
    if path.exists() {
        return Ok(false);
    }
    fs::write(path, bytes).map_err(InfraError::from)?;
    Ok(true)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> InfraResult<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).map_err(InfraError::from)
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> InfraResult<()> {
    Ok(())
}

#[cfg(test)]
#[path = "official_runtime_tests.rs"]
mod tests;
