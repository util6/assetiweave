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
use super::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
};
use crate::model::ConversationAdapter;
use asset_core::contracts::infra_error::InfraResult;
use std::fs;
use std::path::{Path, PathBuf};

/// Only shared runtime libraries imported by legacy Node adapters participate in the composite
/// hash; host-owned runners (`reproject-runner.mjs`, `projector-adapter.cjs`,
/// `projector-manifest.json`) are excluded so editing them never dirties adapters.
const ADAPTER_SHARED_RUNTIME_FILES: [&str; 2] =
    [PAYLOAD_POLICY_FILE_NAME, SHELL_PROJECTOR_FILE_NAME];

/// Read an adapter's manifest when available.
fn read_adapter_manifest(adapter: &ConversationAdapter) -> Option<ConversationAdapterManifest> {
    let manifest_path = adapter.manifest_path.as_deref()?;
    let expanded = asset_core::host::path_utils::expand_path(manifest_path).ok()?;
    let text = fs::read_to_string(expanded).ok()?;
    serde_json::from_str::<ConversationAdapterManifest>(&text).ok()
}

/// Determine whether an adapter runs on the embedded QuickJS engine by reading its manifest.
fn is_embedded_js_adapter(adapter: &ConversationAdapter) -> bool {
    read_adapter_manifest(adapter).is_some_and(|manifest| {
        manifest
            .runtime
            .as_ref()
            .is_some_and(|rt| rt.kind == ConversationAdapterRuntimeKind::EmbeddedJs)
    })
}

/// Discover active wrapper directories next to a driver (`<root>/drivers/<id>` -> `<root>/wrappers/*`).
fn discover_sibling_wrapper_dirs(
    driver_id: &str,
    adapter_dir: Option<&Path>,
) -> Vec<(String, PathBuf)> {
    let Some(dir) = adapter_dir else {
        return Vec::new();
    };
    let Some(parent) = dir.parent() else {
        return Vec::new();
    };
    if parent.file_name().and_then(|n| n.to_str()) != Some("drivers") {
        return Vec::new();
    }
    let Some(root) = parent.parent() else {
        return Vec::new();
    };
    let wrappers_root = root.join("wrappers");
    if !wrappers_root.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&wrappers_root) else {
        return Vec::new();
    };
    let mut matched = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("conversation-adapter.json");
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<ConversationAdapterManifest>(&text) else {
            continue;
        };
        if manifest.kind == Some(ConversationAdapterPluginKind::Wrapper)
            && manifest.wraps.iter().any(|w| w == driver_id)
        {
            matched.push((manifest.id, path));
        }
    }
    matched.sort_by(|a, b| a.0.cmp(&b.0));
    matched
}

/// 计算适配器在本次同步中实际生效的综合内容 Hash。
///
/// 适配器没有可用的基座 `content_hash` 时返回 `None`，保持历史行为
/// （水位不参与 Hash 判定，只依赖会话指纹）。
pub fn adapter_runtime_content_hash(adapter: &ConversationAdapter) -> InfraResult<Option<String>> {
    let adapter_dir = adapter_script_dir(adapter);
    let wrapper_dirs = if is_embedded_js_adapter(adapter) {
        discover_sibling_wrapper_dirs(&adapter.id, adapter_dir.as_deref())
    } else {
        Vec::new()
    };
    let wrapper_refs: Vec<(&str, &Path)> = wrapper_dirs
        .iter()
        .map(|(id, path)| (id.as_str(), path.as_path()))
        .collect();
    adapter_runtime_content_hash_with_wrappers(adapter, &wrapper_refs)
}

/// Variant accepting explicit active wrapper directories `(wrapper_id, dir)` so callers with
/// DB-authoritative enablement/trust state control exactly which wrappers invalidate watermarks.
pub fn adapter_runtime_content_hash_with_wrappers(
    adapter: &ConversationAdapter,
    wrapper_dirs: &[(&str, &Path)],
) -> InfraResult<Option<String>> {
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
            wrapper_dirs,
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

pub(crate) fn compose_embedded_runtime_hash(
    base: &str,
    adapter_dir: Option<&Path>,
    cleaning_dir: Option<&Path>,
    wrapper_dirs: &[(&str, &Path)],
) -> InfraResult<String> {
    let driver_tree_digest = match adapter_dir {
        Some(dir) if dir.is_dir() => compute_tree_sha256_digest(dir)?,
        _ => "-".to_string(),
    };
    let cleaning_digest = match cleaning_dir {
        Some(dir) if dir.is_dir() => cleaning_core_content_digest(dir)?,
        _ => bundled_cleaning_core_content_digest(),
    };
    let mut composite =
        format!("adapter:{base}\ndriver_tree:{driver_tree_digest}\ncleaning:{cleaning_digest}");
    if !wrapper_dirs.is_empty() {
        let mut sorted: Vec<(&str, &Path)> = wrapper_dirs.to_vec();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        for (wrapper_id, dir) in sorted {
            let digest = if dir.is_dir() {
                compute_tree_sha256_digest(dir)?
            } else {
                "-".to_string()
            };
            composite.push_str(&format!("\nwrapper:{wrapper_id}:{digest}"));
        }
    }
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
