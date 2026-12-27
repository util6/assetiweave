//! Unidirectional QuickJS module resolver & loader enforcing ADR-0030 sandbox isolation.
//!
//! Rules:
//! - `cleaning/` may only resolve modules inside `cleaning/`.
//! - `wrappers/<id>/` may only resolve modules inside its own wrapper directory
//!   (never `cleaning/`, never sibling wrappers, never drivers directly).
//! - `drivers/<id>/` may only resolve modules inside its own driver directory or
//!   explicitly matching `wrappers/<w>/` directories declared with `wraps: [driver_id]`.

use super::value_bridge;
use crate::adapters::runner::types::{ConversationAdapterManifest, ConversationAdapterPluginKind};
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    Ctx, Module,
};
use std::fs;
use std::path::{Component, Path, PathBuf};

fn collect_matching_wrappers_in_dir(
    wrappers_dir: &Path,
    driver_id: &str,
    seen_ids: &mut std::collections::BTreeSet<String>,
    matched: &mut Vec<(String, PathBuf)>,
) {
    if !wrappers_dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(wrappers_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(text) = fs::read_to_string(dir.join("conversation-adapter.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<ConversationAdapterManifest>(&text) else {
            continue;
        };
        if manifest.kind == Some(ConversationAdapterPluginKind::Wrapper)
            && manifest.wraps.iter().any(|w| w == driver_id)
            && seen_ids.insert(manifest.id.clone())
        {
            if let Ok(canonical) = fs::canonicalize(&dir) {
                matched.push((manifest.id, canonical));
            }
        }
    }
}

pub(in crate::adapters::runner::embedded_js) fn discover_matching_wrapper_roots(
    manifest_dir: &Path,
    driver_id: Option<&str>,
) -> Vec<PathBuf> {
    let Some(driver_id) = driver_id else {
        return Vec::new();
    };
    let mut seen_ids = std::collections::BTreeSet::new();
    let mut matched = Vec::new();

    if let Some(parent) = manifest_dir.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some("drivers") {
            if let Some(root) = parent.parent() {
                collect_matching_wrappers_in_dir(
                    &root.join("wrappers"),
                    driver_id,
                    &mut seen_ids,
                    &mut matched,
                );
            }
        }
    }

    if let Ok(managed_root) = asset_core::runtime::app_settings::conversation_adapter_dir() {
        collect_matching_wrappers_in_dir(
            &managed_root.join("wrappers"),
            driver_id,
            &mut seen_ids,
            &mut matched,
        );
    }

    matched.sort_by(|a, b| a.0.cmp(&b.0));
    matched.into_iter().map(|(_, p)| p).collect()
}

pub(in crate::adapters::runner::embedded_js) struct SandboxModuleResolver {
    pub(in crate::adapters::runner::embedded_js) adapter_root: Option<PathBuf>,
    pub(in crate::adapters::runner::embedded_js) cleaning_root: Option<PathBuf>,
    pub(in crate::adapters::runner::embedded_js) wrapper_roots: Vec<PathBuf>,
}

impl SandboxModuleResolver {
    fn active_root_for_base(&self, base: &str) -> Option<(&Path, bool)> {
        if !base.is_empty() {
            let base_path = Path::new(base);
            if let Some(cr) = self.cleaning_root.as_deref() {
                if base_path.starts_with(cr) {
                    return Some((cr, false));
                }
            }
            for wr in &self.wrapper_roots {
                if base_path.starts_with(wr) {
                    return Some((wr.as_path(), false));
                }
            }
            if let Some(ar) = self.adapter_root.as_deref() {
                if base_path.starts_with(ar) {
                    return Some((ar, true));
                }
            }
        }
        if let Some(ar) = self.adapter_root.as_deref() {
            Some((ar, true))
        } else if let Some(cr) = self.cleaning_root.as_deref() {
            Some((cr, false))
        } else {
            self.wrapper_roots.first().map(|p| (p.as_path(), false))
        }
    }
    fn resolve_managed_wrapper_import(&self, name: &str) -> Option<PathBuf> {
        let rest = name.strip_prefix("../../wrappers/")?;
        let (wrapper_id, sub_path) = rest.split_once('/')?;
        if wrapper_id.is_empty() || sub_path.is_empty() {
            return None;
        }
        for component in Path::new(sub_path).components() {
            if matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            ) {
                return None;
            }
        }
        let wrapper_root = self
            .wrapper_roots
            .iter()
            .find(|wr| wr.file_name().and_then(|n| n.to_str()) == Some(wrapper_id))?;
        let canonical = fs::canonicalize(wrapper_root.join(sub_path)).ok()?;
        canonical.starts_with(wrapper_root).then_some(canonical)
    }
}

impl Resolver for SandboxModuleResolver {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if name.starts_with("node:") || (!name.starts_with("./") && !name.starts_with("../")) {
            return Err(value_bridge::js_err(
                ctx,
                format!("module import blocked by sandbox: {name}"),
            ));
        }
        let Some((active_root, may_delegate_to_wrapper)) = self.active_root_for_base(base) else {
            return Err(value_bridge::js_err(
                ctx,
                format!("module import has no active sandbox root: {name}"),
            ));
        };
        let base_dir = if base.is_empty() {
            active_root.to_path_buf()
        } else {
            Path::new(base)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| active_root.to_path_buf())
        };
        let joined = base_dir.join(name);
        for component in Path::new(name).components() {
            if matches!(component, Component::RootDir | Component::Prefix(_)) {
                return Err(value_bridge::js_err(
                    ctx,
                    format!("absolute module import blocked by sandbox: {name}"),
                ));
            }
        }
        let canonical = match fs::canonicalize(&joined) {
            Ok(path) => path,
            Err(err) => {
                if may_delegate_to_wrapper {
                    if let Some(resolved) = self.resolve_managed_wrapper_import(name) {
                        return Ok(resolved.to_string_lossy().to_string());
                    }
                }
                return Err(value_bridge::js_err(
                    ctx,
                    format!("cannot resolve module {name}: {err}"),
                ));
            }
        };
        let in_active_root = canonical.starts_with(active_root);
        let in_allowed_wrapper = may_delegate_to_wrapper
            && self
                .wrapper_roots
                .iter()
                .any(|wr| canonical.starts_with(wr));
        if !in_active_root && !in_allowed_wrapper {
            return Err(value_bridge::js_err(
                ctx,
                format!("module import escapes adapter directory: {name}"),
            ));
        }
        Ok(canonical.to_string_lossy().to_string())
    }
}

pub(in crate::adapters::runner::embedded_js) struct SandboxModuleLoader {
    pub(in crate::adapters::runner::embedded_js) adapter_root: Option<PathBuf>,
    pub(in crate::adapters::runner::embedded_js) cleaning_root: Option<PathBuf>,
    pub(in crate::adapters::runner::embedded_js) wrapper_roots: Vec<PathBuf>,
}

impl SandboxModuleLoader {
    fn is_allowed(&self, canonical: &Path) -> bool {
        self.adapter_root
            .as_deref()
            .is_some_and(|root| canonical.starts_with(root))
            || self
                .cleaning_root
                .as_deref()
                .is_some_and(|root| canonical.starts_with(root))
            || self
                .wrapper_roots
                .iter()
                .any(|root| canonical.starts_with(root))
    }
}

impl Loader for SandboxModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let canonical = fs::canonicalize(name).map_err(|err| {
            value_bridge::js_err(ctx, format!("cannot load module {name}: {err}"))
        })?;
        if !self.is_allowed(&canonical) {
            return Err(value_bridge::js_err(
                ctx,
                format!("module load escapes adapter directory: {name}"),
            ));
        }
        let source = fs::read_to_string(&canonical).map_err(|err| {
            value_bridge::js_err(ctx, format!("failed reading module {name}: {err}"))
        })?;
        let is_json = attributes
            .and_then(|attr| attr.get_type().ok().flatten())
            .is_some_and(|t| t == "json");
        if is_json {
            let wrapped = format!("export default {source};");
            Module::declare(ctx.clone(), name, wrapped)
        } else {
            Module::declare(ctx.clone(), name, source)
        }
    }
}
