use super::value_bridge::{js_err, js_to_json, js_value_to_bytes, SandboxHostState};
use crate::adapters::runner::external_sanitize::{sanitize_progress_path, sanitize_progress_text};
use crate::adapters::runner::io_utils::hash_bytes;
use crate::adapters::runner::types::ExternalAdapterProgress;
use rquickjs::{function::Func, Ctx, Object, Result as JsResult, Value as JsValue};
use std::path::{Component, Path, PathBuf};

const INTERNAL_EXECUTION_SEGMENTS: [&str; 8] = [
    "agent-executions",
    "agent-runs",
    "agent-runtimes",
    "smoke_workspace",
    ".system_generated",
    "test-scratch",
    "execution-scratch",
    "assetiweave-probe",
];

pub(super) fn is_internal_execution_path(target_path: &str) -> bool {
    if target_path.trim().is_empty() {
        return false;
    }
    let normalized = target_path.replace('\\', "/").to_ascii_lowercase();
    let padded = format!("{normalized}/");
    if INTERNAL_EXECUTION_SEGMENTS
        .iter()
        .any(|segment| padded.contains(&format!("/{segment}/")))
    {
        return true;
    }
    if let Some(index) = padded.find("/probe/") {
        return index + "/probe/".len() < padded.len();
    }
    false
}

pub(super) fn normalize_lexical_path(raw: &str) -> String {
    let unified = raw.replace('\\', "/");
    let has_leading_slash = unified.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for component in Path::new(&unified).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !parts.is_empty() && parts.last() != Some(&"..") {
                    parts.pop();
                } else if !has_leading_slash {
                    parts.push("..");
                }
            }
            Component::RootDir => {}
            Component::Prefix(prefix) => {
                if let Some(s) = prefix.as_os_str().to_str() {
                    parts.push(s);
                }
            }
            Component::Normal(seg) => {
                if let Some(s) = seg.to_str() {
                    parts.push(s);
                }
            }
        }
    }
    let joined = parts.join("/");
    if has_leading_slash {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

pub(super) fn expand_home_only(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return dirs::home_dir()
            .map(|h| h.to_string_lossy().to_string())
            .unwrap_or_else(|| trimmed.to_string());
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = dirs::home_dir() {
            let joined: PathBuf = home.join(rest);
            return joined.to_string_lossy().to_string();
        }
    }
    trimmed.to_string()
}

pub(super) fn attach_host_utils<'js>(
    ctx: &Ctx<'js>,
    host: &Object<'js>,
    state: &SandboxHostState,
) -> JsResult<()> {
    let progress_cb = state.progress.clone();
    host.set(
        "progress",
        Func::from(
            move |ctx: Ctx<'js>, payload: JsValue<'js>| -> JsResult<()> {
                let Some(listener) = progress_cb.as_ref() else {
                    return Ok(());
                };
                let json = js_to_json(&ctx, payload)?;
                let Some(obj) = json.as_object() else {
                    return Ok(());
                };
                let progress = ExternalAdapterProgress {
                    stage: obj
                        .get("stage")
                        .and_then(|v| v.as_str())
                        .map(|s| sanitize_progress_text(s, 64)),
                    operation: obj
                        .get("operation")
                        .and_then(|v| v.as_str())
                        .map(|s| sanitize_progress_text(s, 128)),
                    path: obj
                        .get("path")
                        .and_then(|v| v.as_str())
                        .map(|s| sanitize_progress_path(s, 512)),
                    current: obj.get("current").and_then(|v| v.as_u64()),
                    total: obj.get("total").and_then(|v| v.as_u64()),
                    worker: obj
                        .get("worker")
                        .and_then(|v| v.as_str())
                        .map(|s| sanitize_progress_text(s, 64)),
                };
                listener(&progress);
                Ok(())
            },
        ),
    )?;

    let warnings = state.warnings.clone();
    host.set(
        "warn",
        Func::from(move |message: String| -> JsResult<()> {
            let trimmed = message.trim();
            if !trimmed.is_empty() {
                if let Ok(mut guard) = warnings.lock() {
                    guard.push(trimmed.to_string());
                }
            }
            Ok(())
        }),
    )?;

    host.set(
        "sha256",
        Func::from(|ctx: Ctx<'js>, input: JsValue<'js>| -> JsResult<String> {
            if let Some(s) = input.as_string() {
                return Ok(hash_bytes(s.to_string()?.as_bytes()));
            }
            let bytes = js_value_to_bytes(&ctx, input)?;
            Ok(hash_bytes(&bytes))
        }),
    )?;

    let path_obj = Object::new(ctx.clone())?;
    path_obj.set(
        "normalize",
        Func::from(|raw: String| -> String { normalize_lexical_path(&raw) }),
    )?;
    path_obj.set(
        "toPortable",
        Func::from(|ctx: Ctx<'js>, raw: String| -> JsResult<String> {
            asset_core::host::path_utils::normalize_path_for_storage(&raw)
                .map_err(|err| js_err(&ctx, err.to_string()))
        }),
    )?;
    path_obj.set(
        "expandHome",
        Func::from(|raw: String| -> String { expand_home_only(&raw) }),
    )?;
    path_obj.set(
        "isInternalExecutionPath",
        Func::from(|raw: Option<String>| -> bool {
            raw.as_deref().is_some_and(is_internal_execution_path)
        }),
    )?;
    path_obj.set(
        "findGitRoot",
        Func::from(|start_dir: String| -> Option<String> { find_git_root(&start_dir) }),
    )?;
    host.set("path", path_obj)?;

    let utf8_obj = Object::new(ctx.clone())?;
    utf8_obj.set(
        "decode",
        Func::from(|ctx: Ctx<'js>, input: JsValue<'js>| -> JsResult<String> {
            let bytes = js_value_to_bytes(&ctx, input)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }),
    )?;
    host.set("utf8", utf8_obj)?;

    Ok(())
}

/// Walk upward up to 64 levels checking only whether `.git` exists (never reads file contents).
fn find_git_root(raw: &str) -> Option<String> {
    if raw.trim().is_empty() || raw.contains('\0') {
        return None;
    }
    let expanded = expand_home_only(raw);
    let mut current = PathBuf::from(&expanded);
    if !current.is_absolute() {
        return None;
    }
    for _ in 0..64 {
        if current.join(".git").exists() {
            return Some(current.to_string_lossy().replace('\\', "/"));
        }
        if !current.pop() {
            break;
        }
    }
    None
}
