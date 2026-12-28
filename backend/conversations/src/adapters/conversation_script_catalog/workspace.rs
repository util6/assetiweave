use crate::params::{
    ConversationAdapterLocalRegisterParams, ConversationAdapterPackageChangeParams,
    ConversationAdapterPackageInspectParams, ConversationAdapterWorkspaceUpgradeParams,
};
use asset_core::contracts::{AppError, AppResult};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs};

use super::*;
use crate::model::{
    ConversationAdapterPackageChangeAction, ConversationAdapterPackageChangeRisk,
    ConversationAdapterPackageOrigin,
};
use crate::service::ConversationsService;

fn sync_referenced_sibling_wrappers(
    package_dir: &Path,
    manifest: &crate::adapters::runner::types::ConversationAdapterManifest,
    managed_root: &Path,
) -> AppResult<()> {
    let Some(parent) = package_dir.parent() else {
        return Ok(());
    };
    if parent.file_name().and_then(|n| n.to_str()) != Some("drivers") {
        return Ok(());
    }
    let Some(adapter_root) = parent.parent() else {
        return Ok(());
    };
    let wrappers_dir = adapter_root.join("wrappers");
    if !wrappers_dir.is_dir() {
        return Ok(());
    }
    let Some(runtime) = manifest.runtime.as_ref() else {
        return Ok(());
    };
    let entry_path = package_dir.join(&runtime.entry);
    let Ok(entry_source) = fs::read_to_string(&entry_path) else {
        return Ok(());
    };
    for entry in fs::read_dir(&wrappers_dir).map_err(AppError::external)? {
        let entry = entry.map_err(AppError::external)?;
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(wrapper_name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !entry_source.contains(&format!("../../wrappers/{wrapper_name}/")) {
            continue;
        }
        let Ok(raw_manifest) = fs::read_to_string(dir.join("conversation-adapter.json")) else {
            continue;
        };
        let Ok(wrapper_manifest) = serde_json::from_str::<
            crate::adapters::runner::types::ConversationAdapterManifest,
        >(&raw_manifest) else {
            continue;
        };
        if wrapper_manifest.kind
            == Some(crate::adapters::runner::types::ConversationAdapterPluginKind::Wrapper)
            && wrapper_manifest.wraps.iter().any(|w| w == &manifest.id)
        {
            sync_tree_if_changed(&dir, &managed_root.join("wrappers").join(wrapper_name))?;
        }
    }
    Ok(())
}

impl ConversationsService {
    pub async fn upgrade_conversation_adapter_workspace(
        &self,
        params: ConversationAdapterWorkspaceUpgradeParams,
    ) -> AppResult<Value> {
        let managed_root = self.kernel.config().conversation_adapter_dir();
        // #337：显式本地源目录只在开发态有意义，因此它隐含开发模式；
        // 设置后优先级高于 current_dir 的 ancestors 探测。
        let developer = params.developer || params.source_dir.is_some();
        let (source_root, package_dirs) = if developer {
            resolve_developer_workspace_dirs(
                params.source_dir.as_deref(),
                params.package_dir.as_deref(),
            )?
        } else if let Some(package_dir) = params.package_dir {
            let package_dir = resolve_workspace_target(&package_dir, &managed_root)?;
            (package_dir.clone(), vec![package_dir])
        } else {
            let package_dirs = discover_conversation_adapter_workspace_dirs(&managed_root)?;
            (managed_root.clone(), package_dirs)
        };
        if package_dirs.is_empty() {
            return Err(AppError::Validation(format!(
                "no conversation adapter package directories found under {}",
                source_root.display()
            )));
        }

        if developer {
            let cleaning_dir = source_root.join(crate::adapters::runner::CLEANING_RUNTIME_DIR_NAME);
            if !cleaning_dir.is_dir() {
                return Err(AppError::Validation(format!(
                    "repository cleaning directory was not found: {}",
                    cleaning_dir.display()
                )));
            }
        }

        // #322 门禁 3（新适配器导入）：用户模式下全新适配器必须显式确认，
        // `--dry-run` 只做预览，开发模式放行。该判定发生在任何写盘之前。
        require_confirmation_for_new_adapters(
            self,
            &package_dirs,
            developer,
            params.dry_run,
            params.yes,
        )
        .await?;

        // 开发模式的仓库目录必须与 adapter id 同名；用户模式传入外部路径时放开
        // 目录名限制，按清单 `id` 自动归位到受管目录。
        // 阶段 A 先在临时区完成全部校验、版本 Diff 与（非 dry-run）快照 probe，
        // 全部通过后阶段 B 才原子同步 cleaning/、wrappers/ 与受管 <adapter_id>/ 并提交激活。
        let promotion_options = WorkspacePromotionOptions {
            enforce_directory_name: developer,
            // 升级是「让受管工作区跟上源」的动作，源不在受管目录时需原子归位。
            sync_managed_workspace: true,
            probe_shared_runtime_root: developer.then(|| source_root.clone()),
            ..WorkspacePromotionOptions::default()
        };
        let mut prepared = Vec::with_capacity(package_dirs.len());
        for package_dir in &package_dirs {
            prepared.push(
                prepare_workspace_promotion(
                    self,
                    package_dir,
                    &managed_root,
                    params.dry_run,
                    &promotion_options,
                )
                .await?,
            );
        }

        if developer && !params.dry_run {
            sync_shared_runtime_layers(&source_root, &managed_root)?;
        }

        let mut upgraded = Vec::with_capacity(prepared.len());
        for item in prepared {
            let value = match item {
                PreparedWorkspacePromotion::Immediate(value) => value,
                PreparedWorkspacePromotion::Ready(staged) => {
                    commit_workspace_promotion(self, *staged, &promotion_options).await?
                }
            };
            upgraded.push(value);
        }
        Ok(json!({
            "dry_run": params.dry_run,
            "developer": developer,
            "developer_synced": developer && !params.dry_run,
            "source_root": source_root,
            "managed_root": managed_root,
            "upgraded": upgraded,
            "summary": summarize_workspace_items(&upgraded),
        }))
    }

    pub async fn inspect_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInspectParams,
    ) -> AppResult<ConversationAdapterPackageInspection> {
        let package_id = params
            .package_id
            .as_deref()
            .and_then(clean_non_empty_string);
        let adapter_id = params
            .adapter_id
            .as_deref()
            .and_then(clean_non_empty_string);
        if package_id.is_none() && adapter_id.is_none() {
            return Err(AppError::Validation(
                "conversation adapter package inspection requires package_id or adapter_id"
                    .to_string(),
            ));
        }

        let mut package = match package_id.as_deref() {
            Some(package_id) => self.load_conversation_adapter_package(package_id).await?,
            None => {
                self.load_conversation_adapter_package_by_adapter(
                    adapter_id.as_deref().expect("adapter id checked above"),
                )
                .await?
            }
        };
        let resolved_adapter_id = package
            .as_ref()
            .map(|package| package.adapter_id.clone())
            .or_else(|| adapter_id.clone());
        let adapter = match resolved_adapter_id.as_deref() {
            Some(adapter_id) => self
                .list_conversation_adapters()
                .await?
                .into_iter()
                .find(|adapter| adapter.id == adapter_id),
            None => None,
        };
        if let Some(package) = package.as_mut() {
            self.refresh_conversation_adapter_package_runtime(package, adapter.as_ref())
                .await?;
        }
        if package.is_none() && adapter.is_none() {
            let id = package_id.or(adapter_id).unwrap_or_default();
            return Err(AppError::NotFound(format!(
                "conversation adapter package not found: {id}"
            )));
        }

        let origin = package
            .as_ref()
            .map(|package| package.origin)
            .unwrap_or_else(|| infer_unmanaged_adapter_origin(adapter.as_ref()));
        let affected_sources = if let Some(adapter_id) = resolved_adapter_id.as_deref() {
            self.list_conversation_streams()
                .await?
                .into_iter()
                .filter(|source| source.adapter_id == adapter_id)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        Ok(ConversationAdapterPackageInspection {
            origin,
            package,
            adapter,
            affected_sources,
        })
    }

    pub async fn register_conversation_adapter_local(
        &self,
        params: ConversationAdapterLocalRegisterParams,
    ) -> AppResult<Value> {
        if !matches!(
            params.origin,
            ConversationAdapterPackageOrigin::LocalDirectory
                | ConversationAdapterPackageOrigin::GitRef
        ) {
            return Err(AppError::Validation(
                "local conversation adapter registration requires local_directory or git_ref origin"
                    .to_string(),
            ));
        }
        if !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "conversation adapter local registration requires confirmation".to_string(),
            ));
        }
        if params.origin == ConversationAdapterPackageOrigin::GitRef
            && params
                .git_ref
                .as_deref()
                .and_then(clean_non_empty_string)
                .is_none()
        {
            return Err(AppError::Validation(
                "git_ref conversation adapter registration requires git_ref".to_string(),
            ));
        }

        let package_dir = asset_core::host::path_utils::expand_path(&params.package_dir)?;
        let validation =
            crate::adapters::runner::validate_conversation_adapter_package_dir(&package_dir)
                .map_err(AppError::external)?;
        if let Some(existing) = self
            .load_conversation_adapter_package(&validation.manifest.package_id)
            .await?
        {
            if existing.origin == ConversationAdapterPackageOrigin::ManagedRelease {
                return Err(AppError::Validation(format!(
                    "managed conversation adapter package is already installed: {}",
                    existing.package_id
                )));
            }
        }

        // #199: local registration no longer stores the source tree as `install_dir`.
        // It promotes an immutable snapshot and only then trusts its content hash.
        let managed_root = self.kernel.config().conversation_adapter_dir();
        let options = WorkspacePromotionOptions {
            enforce_directory_name: false,
            origin: params.origin,
            source_url: params
                .source_url
                .as_deref()
                .and_then(clean_non_empty_string),
            git_ref: params.git_ref.as_deref().and_then(clean_non_empty_string),
            git_commit: params
                .git_commit
                .as_deref()
                .and_then(clean_non_empty_string),
            strict_version_gate: true,
            sync_managed_workspace: false,
            probe_shared_runtime_root: None,
        };
        if !params.dry_run {
            sync_referenced_sibling_wrappers(
                &package_dir,
                &validation.adapter_validation.manifest,
                &managed_root,
            )?;
        }
        let mut promoted = promote_conversation_adapter_workspace_package_with_options(
            self,
            &package_dir,
            &managed_root,
            params.dry_run,
            &options,
        )
        .await?;
        if let Some(object) = promoted.as_object_mut() {
            let skipped = object
                .get("skipped")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            object.insert("origin".to_string(), json!(params.origin));
            object.insert("registered".to_string(), json!(!params.dry_run && !skipped));
        }
        if !params.dry_run {
            if let Some(adapter_id) = promoted.get("adapter_id").and_then(Value::as_str) {
                self.declare_adapter_plugin_enabled(adapter_id).await?;
            }
        }
        Ok(promoted)
    }

    /// Register one or more local package directories through workspace promotion.
    ///
    /// This entry point used to create `DevOverride` packages that pointed straight
    /// at the source tree and skipped the hash gate (#199). Registration now always
    /// produces an immutable managed snapshot under
    /// `packages/<package_id>/versions/<version>-<hash12>`, so the trust boundary is
    /// identical for every local source.
    pub async fn register_conversation_adapter_dev(
        &self,
        package_dir: Option<String>,
        developer: bool,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<Value> {
        if !dry_run && !yes {
            return Err(AppError::Validation(
                "conversation adapter local registration requires confirmation".to_string(),
            ));
        }
        let (source_root, package_dirs) = if developer {
            resolve_developer_workspace_dirs(None, package_dir.as_deref())?
        } else {
            let raw = package_dir.ok_or_else(|| {
                AppError::Validation(
                    "dev conversation adapter registration requires target directory or --developer"
                        .to_string(),
                )
            })?;
            let expanded = asset_core::host::path_utils::expand_path(&raw)?;
            let resolved_dir = if expanded.is_file() {
                expanded
                    .parent()
                    .ok_or_else(|| {
                        AppError::Validation("adapter manifest has no parent directory".to_string())
                    })?
                    .to_path_buf()
            } else {
                expanded
            };
            (resolved_dir.clone(), vec![resolved_dir])
        };

        if package_dirs.is_empty() {
            return Err(AppError::Validation(format!(
                "no conversation adapter package directories found under {}",
                source_root.display()
            )));
        }

        let managed_root = self.kernel.config().conversation_adapter_dir();
        // #202: `register --developer` and `upgrade --developer` share the same
        // sync-then-promote path. A user-named package directory is promoted
        // as-is; only repository mode copies editable sources into the managed
        // user directory first.
        let promotion_dirs = if developer && !dry_run {
            sync_developer_workspaces(&source_root, &managed_root, &package_dirs)?
        } else {
            package_dirs
        };
        let mut registered = Vec::with_capacity(promotion_dirs.len());
        for dir in promotion_dirs {
            registered.push(
                promote_conversation_adapter_workspace_package_with_options(
                    self,
                    &dir,
                    &managed_root,
                    dry_run,
                    &WorkspacePromotionOptions {
                        enforce_directory_name: false,
                        ..WorkspacePromotionOptions::default()
                    },
                )
                .await?,
            );
        }
        Ok(json!({
            "dry_run": dry_run,
            "developer": developer,
            "developer_synced": developer && !dry_run,
            "origin": "local_directory",
            "source_root": source_root,
            "managed_root": managed_root,
            "registered": registered,
        }))
    }

    pub async fn prepare_conversation_adapter_package_change(
        &self,
        params: ConversationAdapterPackageChangeParams,
    ) -> AppResult<ConversationAdapterPackageChangePreflight> {
        let package_id = params
            .package_id
            .as_deref()
            .and_then(clean_non_empty_string);
        let adapter_id = params
            .adapter_id
            .as_deref()
            .and_then(clean_non_empty_string);
        let inspection = match params.action {
            ConversationAdapterPackageChangeAction::Install if package_id.is_some() => None,
            ConversationAdapterPackageChangeAction::Register if adapter_id.is_some() => None,
            _ => Some(
                self.inspect_conversation_adapter_package(
                    ConversationAdapterPackageInspectParams {
                        package_id: package_id.clone(),
                        adapter_id: adapter_id.clone(),
                    },
                )
                .await?,
            ),
        };
        let origin = inspection
            .as_ref()
            .map(|inspection| inspection.origin)
            .unwrap_or(match params.action {
                ConversationAdapterPackageChangeAction::Register => {
                    ConversationAdapterPackageOrigin::LocalDirectory
                }
                _ => ConversationAdapterPackageOrigin::ManagedRelease,
            });

        if origin == ConversationAdapterPackageOrigin::BuiltIn
            && params.action == ConversationAdapterPackageChangeAction::Uninstall
        {
            return Err(AppError::Validation(
                "built-in conversation adapters use disable, not package uninstall".to_string(),
            ));
        }
        if params.action == ConversationAdapterPackageChangeAction::Unregister
            && origin == ConversationAdapterPackageOrigin::ManagedRelease
        {
            return Err(AppError::Validation(
                "managed conversation adapter packages must be uninstalled, not unregistered"
                    .to_string(),
            ));
        }
        if params.action == ConversationAdapterPackageChangeAction::Uninstall
            && origin != ConversationAdapterPackageOrigin::ManagedRelease
        {
            return Err(AppError::Validation(
                "only managed conversation adapter packages can be uninstalled".to_string(),
            ));
        }

        let mut managed_paths = BTreeSet::new();
        if origin == ConversationAdapterPackageOrigin::ManagedRelease {
            if let Some(package) = inspection
                .as_ref()
                .and_then(|inspection| inspection.package.as_ref())
            {
                let managed_root = self.kernel.config().conversation_adapter_dir();
                let mut install_dirs = vec![package.install_dir.clone()];
                install_dirs.extend(
                    self.load_conversation_adapter_package_versions(&package.package_id)
                        .await?
                        .into_iter()
                        .map(|version| version.install_dir),
                );
                for install_dir in install_dirs {
                    let install_dir = asset_core::host::path_utils::expand_path(&install_dir)?;
                    if !install_dir.exists() {
                        continue;
                    }
                    let package_root = validate_managed_package_delete_target(
                        &managed_root,
                        &package.package_id,
                        &install_dir,
                    )?;
                    managed_paths.insert(package_root.to_string_lossy().to_string());
                }
            }
        }

        let resolved_adapter_id = inspection
            .as_ref()
            .and_then(|inspection| inspection.adapter.as_ref())
            .map(|adapter| adapter.id.clone())
            .or(adapter_id);
        let mut task_conflicts = Vec::new();
        if let Some(adapter_id) = resolved_adapter_id.as_deref() {
            let running_tasks = self
                .kernel
                .task_runtime()
                .list(asset_core::tasks::TaskFilter {
                    kind: Some(asset_core::tasks::TaskKind::ConversationSync),
                    active_only: true,
                    ..Default::default()
                });
            let is_running = running_tasks.iter().any(|task| {
                task.stages.is_empty()
                    || task
                        .stages
                        .iter()
                        .any(|stage| stage.id.starts_with(&format!("adapter:{adapter_id}:")))
            });
            if is_running {
                task_conflicts.push("conversation_sync".to_string());
            }
        }

        let risk = match params.action {
            ConversationAdapterPackageChangeAction::Revalidate => {
                ConversationAdapterPackageChangeRisk::ReadOnly
            }
            ConversationAdapterPackageChangeAction::Unregister => {
                ConversationAdapterPackageChangeRisk::Write
            }
            ConversationAdapterPackageChangeAction::Register
            | ConversationAdapterPackageChangeAction::Install
            | ConversationAdapterPackageChangeAction::Update
            | ConversationAdapterPackageChangeAction::Uninstall
            | ConversationAdapterPackageChangeAction::SwitchVersion
            | ConversationAdapterPackageChangeAction::Rollback
            | ConversationAdapterPackageChangeAction::DeleteVersion => {
                ConversationAdapterPackageChangeRisk::HighRiskWrite
            }
        };
        Ok(ConversationAdapterPackageChangePreflight {
            action: params.action,
            origin,
            package_id: inspection
                .as_ref()
                .and_then(|inspection| inspection.package.as_ref())
                .map(|package| package.package_id.clone())
                .or(package_id),
            adapter_id: resolved_adapter_id,
            managed_paths: managed_paths.into_iter().collect(),
            affected_sources: inspection
                .map(|inspection| inspection.affected_sources)
                .unwrap_or_default(),
            task_conflicts,
            preserves_conversation_records: true,
            risk,
            confirmation_required: risk != ConversationAdapterPackageChangeRisk::ReadOnly,
        })
    }
}

/// Resolve developer adapter directories under an adapters root.
///
/// `source_dir` names that root explicitly (#337): a repository root, its
/// `builtin-assets` directory, or the adapters directory itself. When it is
/// supplied the `current_dir` probe is skipped entirely, which is what lets a
/// developer upgrade a checkout from any working directory.
///
/// `target` is an optional adapter id, directory, or manifest path inside the
/// root: when omitted the package containing `current_dir` is used (only
/// meaningful without `source_dir`), falling back to every adapter workspace
/// under the root.
fn resolve_developer_workspace_dirs(
    source_dir: Option<&str>,
    target: Option<&str>,
) -> AppResult<(PathBuf, Vec<PathBuf>)> {
    let explicit_source_dir = source_dir.map(str::trim).filter(|value| !value.is_empty());
    // 显式源目录直接锚定，不再读取进程工作目录（#337）。
    let adapter_root = match explicit_source_dir {
        Some(source_dir) => resolve_explicit_adapter_root(source_dir)?,
        None => {
            let current_dir = env::current_dir().map_err(AppError::external)?;
            find_developer_conversation_adapter_root(&current_dir)?
        }
    };
    if let Some(raw) = target.map(str::trim).filter(|value| !value.is_empty()) {
        let candidate = resolve_workspace_target(raw, &adapter_root)?;
        let canonical_root = fs::canonicalize(&adapter_root).map_err(AppError::external)?;
        let canonical_target = fs::canonicalize(&candidate).map_err(AppError::external)?;
        if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
            return Err(AppError::Validation(format!(
                "developer adapter target must be an adapter directory inside {}: {raw}",
                adapter_root.display()
            )));
        }
        if !canonical_target
            .join("conversation-adapter-package.json")
            .is_file()
        {
            return Err(AppError::Validation(format!(
                "developer adapter target is missing conversation-adapter-package.json: {}",
                canonical_target.display()
            )));
        }
        return Ok((adapter_root, vec![canonical_target]));
    }
    // 显式源目录表示「这个 checkout 的全部适配器」，不再用当前工作目录收窄范围。
    let package_dirs = match explicit_source_dir {
        Some(_) => discover_conversation_adapter_workspace_dirs(&adapter_root)?,
        None => {
            let current_dir = env::current_dir().map_err(AppError::external)?;
            match current_dir.ancestors().find(|candidate| {
                candidate
                    .join("conversation-adapter-package.json")
                    .is_file()
                    && (candidate.parent() == Some(adapter_root.as_path())
                        || candidate.parent() == Some(adapter_root.join("drivers").as_path()))
            }) {
                Some(package_dir) => vec![package_dir.to_path_buf()],
                None => discover_conversation_adapter_workspace_dirs(&adapter_root)?,
            }
        }
    };
    Ok((adapter_root, package_dirs))
}

/// Resolve a user-supplied upgrade target.
///
/// User-state upgrades accept an adapter id inside the managed root, a package
/// directory, or an adapter manifest file. Adapter ids only resolve against
/// the managed directory, so a checkout-relative name can never silently point
/// at unrelated files.
fn resolve_workspace_target(raw: &str, managed_root: &Path) -> AppResult<PathBuf> {
    let expanded = asset_core::host::path_utils::expand_path(raw)?;
    if expanded.is_file() {
        return expanded.parent().map(Path::to_path_buf).ok_or_else(|| {
            AppError::Validation("adapter manifest has no parent directory".to_string())
        });
    }
    if expanded.is_dir() {
        return Ok(expanded);
    }
    let by_driver_id = managed_root.join("drivers").join(raw);
    if by_driver_id.is_dir() {
        return Ok(by_driver_id);
    }
    let by_id = managed_root.join(raw);
    if by_id.is_dir() {
        return Ok(by_id);
    }
    Err(AppError::Validation(format!(
        "conversation adapter workspace was not found: {raw}"
    )))
}
