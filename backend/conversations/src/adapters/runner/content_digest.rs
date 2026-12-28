//! ADR-0030：适配器综合内容 Hash（纯内嵌 JS 架构）。
//!
//! 同步水位判定的身份令牌组合「驱动包整体递归 SHA-256 + `cleaning/` 整包递归 SHA-256 + 生效 Wrapper 目录」。
//! 修改 `cleaning/` 下任意子文件（含 `passes/text-budget.mjs`）、驱动内任意文件或生效 Wrapper
//! 都会改变综合 Hash，驱动存量会话增量重洗。

use super::embedded_js::{
    bundled_cleaning_core_content_digest, cleaning_core_content_digest, cleaning_runtime_dir,
    compute_tree_sha256_digest,
};
use super::io_utils::hash_bytes;
use super::types::{ConversationAdapterManifest, ConversationAdapterPluginKind};
use crate::model::ConversationAdapter;
use asset_core::contracts::infra_error::InfraResult;
use std::fs;
use std::path::{Path, PathBuf};

/// Read an adapter's manifest when available.
fn read_adapter_manifest(adapter: &ConversationAdapter) -> Option<ConversationAdapterManifest> {
    let manifest_path = adapter.manifest_path.as_deref()?;
    let expanded = asset_core::host::path_utils::expand_path(manifest_path).ok()?;
    let text = fs::read_to_string(expanded).ok()?;
    serde_json::from_str::<ConversationAdapterManifest>(&text).ok()
}

/// Discover active wrapper directories next to a driver (`<root>/drivers/<id>` -> `<root>/wrappers/*`),
/// falling back to the managed `$ASSETIWEAVE_HOME/conversation-adapters/wrappers/*` directory.
fn discover_sibling_wrapper_dirs(
    driver_id: &str,
    adapter_dir: Option<&Path>,
) -> Vec<(String, PathBuf)> {
    let mut search_roots = Vec::new();
    if let Some(dir) = adapter_dir {
        if let Some(parent) = dir.parent() {
            if parent.file_name().and_then(|n| n.to_str()) == Some("drivers") {
                if let Some(root) = parent.parent() {
                    let sibling = root.join("wrappers");
                    if sibling.is_dir() {
                        search_roots.push(sibling);
                    }
                }
            }
        }
    }
    if search_roots.is_empty() {
        if let Ok(managed) = super::embedded_js::wrappers_runtime::wrappers_runtime_dir() {
            if managed.is_dir() {
                search_roots.push(managed);
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut matched = Vec::new();
    for wrappers_root in search_roots {
        let Ok(entries) = fs::read_dir(&wrappers_root) else {
            continue;
        };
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
                && seen.insert(manifest.id.clone())
            {
                matched.push((manifest.id, path));
            }
        }
    }
    matched.sort_by(|a, b| a.0.cmp(&b.0));
    matched
}

/// 计算适配器在本次同步中实际生效的综合内容 Hash。
///
/// 适配器没有可用的基座 `content_hash` 时返回 `None`。
pub fn adapter_runtime_content_hash(adapter: &ConversationAdapter) -> InfraResult<Option<String>> {
    let _ = read_adapter_manifest(adapter);
    let adapter_dir = adapter_script_dir(adapter);
    let wrapper_dirs = discover_sibling_wrapper_dirs(&adapter.id, adapter_dir.as_deref());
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
    let cleaning_dir = cleaning_runtime_dir().ok();
    Ok(Some(compose_embedded_runtime_hash(
        base,
        adapter_dir.as_deref(),
        cleaning_dir.as_deref(),
        wrapper_dirs,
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

#[cfg(test)]
#[path = "content_digest_tests.rs"]
mod tests;
