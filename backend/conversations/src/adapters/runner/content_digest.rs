//! #204 / ADR-0030：适配器「综合内容 Hash」。
//!
//! 同步水位判定的身份令牌不能只看适配器包自身（清单 + 主脚本 + 包内脚本副本）：
//! - **EmbeddedJs 适配器（ADR-0030）**：组合「驱动包整体递归 SHA-256 + `cleaning/` 整包递归 SHA-256」。
//!   修改 `cleaning/` 下任意子文件（含 `passes/07-text-budget.mjs`）或驱动内任意文件都会改变综合 Hash，
//!   驱动存量会话增量重洗。
//! - **旧 Node / shell 适配器**：保留既有分支不变，继续追踪 `common/payload-policy.mjs` 与
//!   `common/shell-projector.cjs`。

use super::embedded_js::{
    bundled_cleaning_core_content_digest, cleaning_core_content_digest, cleaning_runtime_dir,
    compute_tree_sha256_digest,
};
use super::io_utils::{hash_bytes, hash_file};
use super::official_runtime::{
    common_runtime_dir, PAYLOAD_POLICY_FILE_NAME, SHELL_PROJECTOR_FILE_NAME,
};
use super::types::{ConversationAdapterManifest, ConversationAdapterRuntimeKind};
use crate::model::ConversationAdapter;
use asset_core::contracts::infra_error::InfraResult;
use std::fs;
use std::path::{Path, PathBuf};

/// Only shared runtime libraries imported by legacy Node adapters participate in the composite
/// hash; host-owned runners (`reproject-runner.mjs`, `projector-adapter.cjs`,
/// `projector-manifest.json`) are excluded so editing them never dirties adapters.
const ADAPTER_SHARED_RUNTIME_FILES: [&str; 2] =
    [PAYLOAD_POLICY_FILE_NAME, SHELL_PROJECTOR_FILE_NAME];

/// Determine whether an adapter runs on the embedded QuickJS engine by reading its manifest.
fn is_embedded_js_adapter(adapter: &ConversationAdapter) -> bool {
    let Some(manifest_path) = adapter.manifest_path.as_deref() else {
        return false;
    };
    let Ok(expanded) = asset_core::host::path_utils::expand_path(manifest_path) else {
        return false;
    };
    let Ok(text) = fs::read_to_string(expanded) else {
        return false;
    };
    let Ok(manifest) = serde_json::from_str::<ConversationAdapterManifest>(&text) else {
        return false;
    };
    manifest
        .runtime
        .as_ref()
        .is_some_and(|rt| rt.kind == ConversationAdapterRuntimeKind::EmbeddedJs)
}

/// 计算适配器在本次同步中实际生效的综合内容 Hash。
///
/// 适配器没有可用的基座 `content_hash` 时返回 `None`，保持历史行为
/// （水位不参与 Hash 判定，只依赖会话指纹）。
pub fn adapter_runtime_content_hash(adapter: &ConversationAdapter) -> InfraResult<Option<String>> {
    let Some(base) = adapter
        .content_hash
        .as_deref()
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
    else {
        return Ok(None);
    };
    let adapter_dir = adapter_script_dir(adapter);
    if is_embedded_js_adapter(adapter) {
        let cleaning_dir = cleaning_runtime_dir().ok();
        return Ok(Some(compose_embedded_runtime_hash(
            base,
            adapter_dir.as_deref(),
            cleaning_dir.as_deref(),
        )?));
    }
    let common_dir = common_runtime_dir().ok();
    Ok(Some(compose_runtime_hash(
        base,
        adapter_dir.as_deref(),
        common_dir.as_deref(),
    )?))
}

/// 适配器包目录：优先清单所在目录，其次主脚本所在目录。
fn adapter_script_dir(adapter: &ConversationAdapter) -> Option<PathBuf> {
    for candidate in [&adapter.manifest_path, &adapter.executable_path] {
        let Some(path) = candidate.as_deref().map(Path::new) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            return Some(parent.to_path_buf());
        }
    }
    None
}

fn compose_embedded_runtime_hash(
    base: &str,
    adapter_dir: Option<&Path>,
    cleaning_dir: Option<&Path>,
) -> InfraResult<String> {
    let driver_tree_digest = match adapter_dir {
        Some(dir) if dir.is_dir() => compute_tree_sha256_digest(dir)?,
        _ => "-".to_string(),
    };
    let cleaning_digest = match cleaning_dir {
        Some(dir) if dir.is_dir() => cleaning_core_content_digest(dir)?,
        _ => bundled_cleaning_core_content_digest(),
    };
    let composite =
        format!("adapter:{base}\ndriver_tree:{driver_tree_digest}\ncleaning:{cleaning_digest}");
    Ok(hash_bytes(composite.as_bytes()))
}

fn compose_runtime_hash(
    base: &str,
    adapter_dir: Option<&Path>,
    common_dir: Option<&Path>,
) -> InfraResult<String> {
    let mut composite = format!("adapter:{base}");
    for file_name in ADAPTER_SHARED_RUNTIME_FILES {
        let digest = effective_script_digest(adapter_dir, common_dir, file_name)?;
        composite.push('\n');
        composite.push_str(file_name);
        composite.push(':');
        composite.push_str(&digest);
    }
    Ok(hash_bytes(composite.as_bytes()))
}

/// Single public-script fingerprint: `common/` real-time content is authoritative.
fn effective_script_digest(
    adapter_dir: Option<&Path>,
    common_dir: Option<&Path>,
    file_name: &str,
) -> InfraResult<String> {
    for root in [common_dir, adapter_dir].into_iter().flatten() {
        let path = root.join(file_name);
        if path.is_file() {
            return hash_file(&path);
        }
    }
    Ok("-".to_string())
}

#[cfg(test)]
#[path = "content_digest_tests.rs"]
mod tests;
