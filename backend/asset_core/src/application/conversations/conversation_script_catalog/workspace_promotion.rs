use super::*;
use crate::backend::application::conversations::service::ConversationsService;
use crate::backend::application::prelude::*;
use crate::backend::domain::{
    ConversationAdapterPackageChangeAction, ConversationAdapterPackageOrigin,
    ConversationAdapterPackageRecordKind, ConversationAdapterRuntimeGateStatus,
    ConversationPackageUpdatePolicy,
};
use crate::backend::infrastructure::conversations::{
    snapshot_conversation_adapter_package, COMMON_RUNTIME_DIR_NAME, COMMON_RUNTIME_FILES,
};
use semver::Version;

/// 把当前生效的 `common/` 助手覆盖到待晋升的副本上。
///
/// 只替换包本身已经携带的助手，因此晋升捕获的正是快照时刻生效的外部脚本，
/// 绝不会把宿主独有的文件塞进插件包。
pub fn overlay_effective_common_scripts(package_dir: &Path, managed_root: &Path) -> AppResult<()> {
    let common_dir = managed_root.join(COMMON_RUNTIME_DIR_NAME);
    crate::backend::infrastructure::conversations::ensure_common_runtime_scripts_at(&common_dir)
        .map_err(AppError::external)?;
    overlay_common_scripts(package_dir, &common_dir)
}

/// 只覆盖**已经存在**的 `common/` 助手，绝不创建任何目录或文件。
///
/// `--dry-run` 必须严格零写盘，因此不能走会补齐公共脚本的
/// [`overlay_effective_common_scripts`]。
pub fn overlay_existing_common_scripts(package_dir: &Path, managed_root: &Path) -> AppResult<()> {
    overlay_common_scripts(package_dir, &managed_root.join(COMMON_RUNTIME_DIR_NAME))
}

fn overlay_common_scripts(package_dir: &Path, common_dir: &Path) -> AppResult<()> {
    for name in COMMON_RUNTIME_FILES {
        let target = package_dir.join(name);
        if !target.is_file() {
            continue;
        }
        let source = common_dir.join(name);
        if !source.is_file() {
            continue;
        }
        let effective = fs::read(&source).map_err(AppError::external)?;
        if fs::read(&target).map_err(AppError::external)? == effective {
            continue;
        }
        fs::copy(&source, &target).map_err(AppError::external)?;
    }
    Ok(())
}

pub fn find_developer_conversation_adapter_root(start: &Path) -> AppResult<PathBuf> {
    for ancestor in start.ancestors() {
        let candidate = ancestor.join("builtin-assets").join("adapters");
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    Err(AppError::NotFound(format!(
        "builtin-assets/adapters was not found from {} or its ancestors",
        start.display()
    )))
}

/// Resolves an explicitly supplied plugin source directory to its adapters root.
///
/// Accepts the three layouts a developer actually has on disk, so `--source-dir`
/// never requires guessing:
///
/// ```text
/// <source-dir>/builtin-assets/adapters   # repository root
/// <source-dir>/adapters                 # builtin-assets itself
/// <source-dir>                          # the adapters root
/// ```
///
/// This replaces the `ancestors()` probe whenever `--source-dir` is given, which
/// is what makes the flag usable from an arbitrary working directory.
pub fn resolve_explicit_adapter_root(source_dir: &str) -> AppResult<PathBuf> {
    let path = crate::backend::infrastructure::path_utils::expand_path(source_dir)?;
    if !path.is_dir() {
        return Err(AppError::Validation(format!(
            "conversation adapter source directory was not found: {}",
            path.display()
        )));
    }
    for candidate in [
        path.join("builtin-assets").join("adapters"),
        path.join("adapters"),
        path.clone(),
    ] {
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    Err(AppError::Validation(format!(
        "conversation adapter source directory does not contain an adapters directory: {}",
        path.display()
    )))
}

pub fn discover_conversation_adapter_workspace_dirs(root: &Path) -> AppResult<Vec<PathBuf>> {
    if !root.is_dir() {
        return Err(AppError::Validation(format!(
            "conversation adapter workspace root is not a directory: {}",
            root.display()
        )));
    }
    let mut package_dirs = fs::read_dir(root)
        .map_err(AppError::external)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_reserved_managed_entry(&name) {
                return None;
            }
            let path = entry.path();
            (entry.file_type().ok()?.is_dir()
                && path.join("conversation-adapter-package.json").is_file())
            .then_some(path)
        })
        .collect::<Vec<_>>();
    package_dirs.sort();
    Ok(package_dirs)
}

/// 包元数据中由晋升过程覆盖到快照默认值之上的部分。
///
/// 工作区升级使用 [`WorkspacePromotionOptions::default`]（目录名必须等于适配器
/// id、结果为 `LocalDirectory`、版本门禁严格）。本地注册允许任意源目录名，并
/// 可能记录 git 跟踪信息。
#[derive(Debug, Clone)]
pub struct WorkspacePromotionOptions {
    pub enforce_directory_name: bool,
    pub origin: ConversationAdapterPackageOrigin,
    pub source_url: Option<String>,
    pub git_ref: Option<String>,
    pub git_commit: Option<String>,
    /// #322 / #320：内容变了却沿用旧版本号时必须报错阻断。
    ///
    /// 全仓所有晋升入口（工作区升级、catalog 的 install/update、本地注册）都保持默认
    /// 开启，不允许任何路径静默降级成普通 Upgrade 覆盖受信任版本。
    pub strict_version_gate: bool,
    /// #322：源目录不在受管 `<adapter_id>` 时，是否把它原子归位过去。
    ///
    /// 工作区升级需要受管工作区与源保持一致；本地注册只签一份不可变快照，
    /// 故意不物化受管工作区，否则注销后会留下可被重新发现的残留包。
    pub sync_managed_workspace: bool,
    /// #320：开发模式下用于阶段 A 叠加的仓库 `common/` 目录。
    ///
    /// 留空时读取受管 `managed_root/common`；设置后在阶段 A（含 `--dry-run`）
    /// 直接从仓库 `common/` 叠加，避免预检前污染受管工作区。
    pub common_source_dir: Option<PathBuf>,
}

impl Default for WorkspacePromotionOptions {
    fn default() -> Self {
        Self {
            enforce_directory_name: true,
            origin: ConversationAdapterPackageOrigin::LocalDirectory,
            source_url: None,
            git_ref: None,
            git_commit: None,
            strict_version_gate: true,
            sync_managed_workspace: false,
            common_source_dir: None,
        }
    }
}

pub enum PreparedWorkspacePromotion {
    Immediate(Value),
    Ready(Box<StagedWorkspacePromotion>),
}

pub struct StagedWorkspacePromotion {
    decision: AdapterUpgradeDecision,
    candidate: ValidatedAdapterWorkspace,
    active_version: Option<Version>,
    effective_hash: String,
    version_dir: PathBuf,
    package_root: PathBuf,
    preflight: ConversationAdapterPackageChangePreflight,
    validation:
        crate::backend::infrastructure::conversations::ConversationAdapterPackageValidationResult,
    adapter: ConversationAdapter,
    file_diff: Option<PackageFileDiff>,
    version_guard: CreatedVersionDirGuard,
}

struct CreatedVersionDirGuard {
    path: Option<PathBuf>,
}

impl CreatedVersionDirGuard {
    fn new(version_dir: PathBuf, created: bool) -> Self {
        Self {
            path: created.then_some(version_dir),
        }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for CreatedVersionDirGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_dir_all(&path);
            if let Some(versions_dir) = path.parent() {
                let _ = fs::remove_dir(versions_dir);
                if let Some(package_dir) = versions_dir.parent() {
                    let _ = fs::remove_dir(package_dir);
                }
            }
        }
    }
}

pub async fn promote_conversation_adapter_workspace_package(
    service: &ConversationsService,
    package_dir: &Path,
    managed_root: &Path,
    dry_run: bool,
) -> AppResult<Value> {
    promote_conversation_adapter_workspace_package_with_options(
        service,
        package_dir,
        managed_root,
        dry_run,
        &WorkspacePromotionOptions::default(),
    )
    .await
}

/// 阶段 A（全量预检）→ 阶段 B（原子覆盖落盘）的统一流水线。
///
/// 顺序被刻意固定为「先全检、临时区冒烟、再原子覆盖」：任何校验、版本 Diff、
/// 冲突检查或 `probe` 冒烟失败，都只清理本次临时副本，受管工作区与数据库保持
/// 原样。
pub async fn promote_conversation_adapter_workspace_package_with_options(
    service: &ConversationsService,
    package_dir: &Path,
    managed_root: &Path,
    dry_run: bool,
    options: &WorkspacePromotionOptions,
) -> AppResult<Value> {
    match prepare_workspace_promotion(service, package_dir, managed_root, dry_run, options).await? {
        PreparedWorkspacePromotion::Immediate(value) => Ok(value),
        PreparedWorkspacePromotion::Ready(staged) => {
            commit_workspace_promotion(service, *staged, options).await
        }
    }
}

struct EntryBuildInput<'a> {
    decision: AdapterUpgradeDecision,
    candidate: &'a ValidatedAdapterWorkspace,
    active_version: Option<&'a Version>,
    activated_version: Option<String>,
    effective_hash: String,
    activated_hash: Option<String>,
    version_dir: PathBuf,
    cleanup_warning: Option<String>,
    file_diff: Option<PackageFileDiff>,
    dry_run: bool,
}

fn build_workspace_entry_value(
    input: EntryBuildInput<'_>,
    extras: Vec<(&'static str, Value)>,
) -> Value {
    WorkspaceEntry {
        decision: input.decision,
        package_id: input.candidate.package_id.clone(),
        adapter_id: input.candidate.adapter_id.clone(),
        version: input.candidate.version_text(),
        previous_version: input.active_version.map(ToString::to_string),
        activated_version: input.activated_version,
        content_hash: input.effective_hash,
        activated_hash: input.activated_hash,
        source_dir: input.candidate.source_dir.clone(),
        managed_dir: input.candidate.managed_dir.clone(),
        snapshot_path: Some(input.version_dir),
        cleanup_warning: input.cleanup_warning,
        file_diff: input.file_diff,
        dry_run: input.dry_run,
    }
    .into_value(extras)
}

/// 阶段 A：在临时区完成全量预检、版本 Diff 校验与非 `dry_run` 快照 `probe` 冒烟，
/// 不改写受管 `<adapter_id>`、`common/` 或 SQLite。
pub async fn prepare_workspace_promotion(
    service: &ConversationsService,
    package_dir: &Path,
    managed_root: &Path,
    dry_run: bool,
    options: &WorkspacePromotionOptions,
) -> AppResult<PreparedWorkspacePromotion> {
    // ── 门禁 1 + 2：目录/必需文件与清单交叉一致性 ──────────────────────
    let candidate = validate_adapter_workspace(
        package_dir,
        &WorkspaceValidationRequest {
            managed_root,
            enforce_directory_name: options.enforce_directory_name,
        },
    )?;
    let adapter_id = candidate.adapter_id.clone();
    let package_id = candidate.package_id.clone();
    let version_text = candidate.version_text();
    let active_package = service
        .load_conversation_adapter_package_by_adapter(&adapter_id)
        .await?;
    ensure_package_id_stable(&package_id, active_package.as_ref())?;
    let active_version = active_package
        .as_ref()
        .and_then(|package| Version::parse(package.version.trim()).ok());
    let active_snapshot_dir = active_package
        .as_ref()
        .and_then(|package| {
            crate::backend::infrastructure::path_utils::expand_path(&package.install_dir).ok()
        })
        .filter(|path| path.is_dir());

    let preflight = service
        .prepare_conversation_adapter_package_change(ConversationAdapterPackageChangeParams {
            action: ConversationAdapterPackageChangeAction::Register,
            package_id: None,
            adapter_id: Some(adapter_id.clone()),
        })
        .await?;
    reject_conversation_package_task_conflicts(&preflight)?;

    // ── 阶段 A：临时区副本（dry-run 只用系统临时目录） ──────────────────
    let dry_run_stage = if dry_run {
        Some(WorkspaceStage::system_temp("aiwc-adapter-preflight")?)
    } else {
        None
    };
    let mut staged = match dry_run_stage.as_ref() {
        Some(stage) => {
            StagedWorkspace::adopt(stage.copy_package(&candidate.source_dir, &adapter_id)?)
        }
        None => {
            let path = managed_staging_dir(managed_root, &package_id)?;
            crate::backend::infrastructure::filesystem::copy_dir(&candidate.source_dir, &path)?;
            StagedWorkspace::adopt(path)
        }
    };
    if let Some(common_dir) = options.common_source_dir.as_deref() {
        overlay_common_scripts(staged.path(), common_dir)?;
    } else if dry_run {
        overlay_existing_common_scripts(staged.path(), managed_root)?;
    } else {
        overlay_effective_common_scripts(staged.path(), managed_root)?;
    }

    let effective =
        snapshot_conversation_adapter_package(staged.path()).map_err(AppError::external)?;
    let effective_hash = effective.content_hash.clone();
    let effective_adapter_hash =
        crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
            staged.path(),
        )
        .map_err(AppError::external)?
        .adapter_validation
        .content_hash;
    let version_dir = managed_root
        .join("packages")
        .join(&package_id)
        .join("versions")
        .join(format!(
            "{version_text}-{}",
            &effective_hash[..12.min(effective_hash.len())]
        ));
    let file_diff = Some(diff_package_manifests(
        &active_snapshot_manifest(active_snapshot_dir.as_deref())?,
        &effective.manifest,
    ));

    // ── 门禁 3：版本向上迭代判定矩阵 ────────────────────────────────────
    let content_unchanged = active_package.as_ref().is_some_and(|package| {
        package.trusted_package_hash.as_deref() == Some(effective_hash.as_str())
    });
    let mut decision = decide_adapter_upgrade(
        &candidate.version,
        active_version.as_ref(),
        content_unchanged,
    );
    match decision {
        AdapterUpgradeDecision::Downgrade => {
            return Err(version_downgrade_error(
                &adapter_id,
                &package_id,
                &candidate.version,
                active_version
                    .as_ref()
                    .expect("a downgrade implies an active version"),
                file_diff.as_ref(),
            ));
        }
        AdapterUpgradeDecision::VersionNotIncremented if options.strict_version_gate => {
            return Err(version_not_incremented_error(
                &adapter_id,
                &package_id,
                &candidate.version,
                file_diff
                    .as_ref()
                    .expect("a changed package carries a diff"),
            ));
        }
        AdapterUpgradeDecision::VersionNotIncremented => {
            decision = AdapterUpgradeDecision::Upgrade;
        }
        _ => {}
    }

    if decision == AdapterUpgradeDecision::Unchanged {
        // Trust checks read the persisted adapter row, not the effective
        // `plugin_enablements` enablement: an undeclared plugin is still
        // installed and trusted, it simply does not participate in sync (#346).
        let active_adapter =
            crate::backend::application::conversations::conversation_storage::load_adapter(
                service.kernel.pool(),
                &adapter_id,
            )
            .await?;
        if active_runtime_trusts_snapshot(
            active_package.as_ref(),
            active_adapter.as_ref(),
            &effective_hash,
            &effective_adapter_hash,
            &version_dir,
        ) {
            let value = build_workspace_entry_value(
                EntryBuildInput {
                    decision,
                    candidate: &candidate,
                    active_version: active_version.as_ref(),
                    activated_version: active_package
                        .as_ref()
                        .map(|package| package.version.clone()),
                    effective_hash,
                    activated_hash: active_package
                        .as_ref()
                        .and_then(|package| package.trusted_package_hash.clone()),
                    version_dir,
                    cleanup_warning: None,
                    file_diff,
                    dry_run,
                },
                vec![
                    ("preflight", json!(preflight)),
                    ("package", json!(active_package)),
                    ("adapter", json!(active_adapter)),
                ],
            );
            return Ok(PreparedWorkspacePromotion::Immediate(value));
        }
        // 内容没变但运行时信任已失效：重放一次激活即可修复，无需递增版本号。
        decision = AdapterUpgradeDecision::Upgrade;
    }

    if dry_run {
        let value = build_workspace_entry_value(
            EntryBuildInput {
                decision,
                candidate: &candidate,
                active_version: active_version.as_ref(),
                activated_version: active_package
                    .as_ref()
                    .map(|package| package.version.clone()),
                effective_hash,
                activated_hash: active_package
                    .as_ref()
                    .and_then(|package| package.trusted_package_hash.clone()),
                version_dir,
                cleanup_warning: None,
                file_diff,
                dry_run: true,
            },
            vec![("preflight", json!(preflight))],
        );
        return Ok(PreparedWorkspacePromotion::Immediate(value));
    }

    // ── 阶段 A（续）：不可变快照落位 + probe 冒烟 ───────────────────────
    let package_root = managed_root.join("packages").join(&package_id);
    let staged_path = staged.path().to_path_buf();
    let created_version_dir = if version_dir.exists() {
        let existing =
            crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
                &version_dir,
            )
            .map_err(AppError::external)?;
        if existing.content_hash != effective_hash {
            return Err(AppError::Validation(format!(
                "conversation adapter runtime revision is immutable: {}",
                version_dir.display()
            )));
        }
        staged.disarm();
        let _ = fs::remove_dir_all(&staged_path);
        if let Some(prepared_parent) = staged_path.parent() {
            let _ = fs::remove_dir(prepared_parent);
        }
        false
    } else {
        let parent = version_dir
            .parent()
            .ok_or_else(|| "conversation adapter runtime has no versions directory".to_string())
            .map_err(AppError::external)?;
        fs::create_dir_all(parent).map_err(AppError::external)?;
        fs::rename(&staged_path, &version_dir).map_err(AppError::external)?;
        staged.disarm();
        if let Some(prepared_parent) = staged_path.parent() {
            let _ = fs::remove_dir(prepared_parent);
        }
        true
    };
    let version_guard = CreatedVersionDirGuard::new(version_dir.clone(), created_version_dir);

    let settings = service.kernel.app_settings_value();
    let validation =
        crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
            &version_dir,
        )
        .map_err(AppError::external)?;
    // 注册是显式的信任动作：先对不可变快照做 probe 冒烟，通过后才为其内容哈希签名。
    let preview =
        crate::backend::infrastructure::conversations::register_external_adapter_with_settings(
            crate::backend::infrastructure::conversations::ExternalAdapterRegisterParams {
                manifest_path: validation.adapter_manifest_path.clone(),
                dry_run: false,
                yes: true,
            },
            &settings,
        )
        .await
        .map_err(AppError::external)?;
    let adapter =
        crate::backend::infrastructure::conversations::adapter_from_registration_preview(preview)
            .map_err(AppError::external)?;

    Ok(PreparedWorkspacePromotion::Ready(Box::new(
        StagedWorkspacePromotion {
            decision,
            candidate,
            active_version,
            effective_hash,
            version_dir,
            package_root,
            preflight,
            validation,
            adapter,
            file_diff,
            version_guard,
        },
    )))
}

/// 阶段 B：原子归位受管工作区、提交激活事务并清理旧版本快照。
pub async fn commit_workspace_promotion(
    service: &ConversationsService,
    mut staged: StagedWorkspacePromotion,
    options: &WorkspacePromotionOptions,
) -> AppResult<Value> {
    if options.sync_managed_workspace {
        sync_managed_workspace(&staged.candidate.source_dir, &staged.candidate.managed_dir)?;
    }

    let previous_package = service
        .load_conversation_adapter_package(&staged.candidate.package_id)
        .await?;
    let now = Utc::now().to_rfc3339();
    let package = ConversationAdapterPackage {
        package_id: staged.validation.manifest.package_id.clone(),
        adapter_id: staged.adapter.id.clone(),
        name: staged.validation.manifest.name.clone(),
        version: staged.validation.manifest.version.clone(),
        record_kind: staged.validation.manifest.record_kind,
        install_dir: staged.version_dir.to_string_lossy().to_string(),
        manifest_path: staged.validation.manifest_path.clone(),
        adapter_manifest_path: staged.validation.adapter_manifest_path.clone(),
        runtime_protocol: staged
            .validation
            .manifest
            .runtime
            .protocol
            .as_str()
            .to_string(),
        runtime_ready: true,
        origin: options.origin,
        source_url: options
            .source_url
            .clone()
            .or_else(|| Some(staged.candidate.source_dir.to_string_lossy().to_string())),
        git_ref: options.git_ref.clone(),
        git_commit: options.git_commit.clone(),
        catalog_url: None,
        update_policy: ConversationPackageUpdatePolicy::PinExact,
        latest_version: Some(staged.validation.manifest.version.clone()),
        last_checked_at: Some(now.clone()),
        runtime_gate_status: ConversationAdapterRuntimeGateStatus::Ready,
        runtime_validated_at: Some(now.clone()),
        installed_content_hash: Some(staged.validation.content_hash.clone()),
        trusted_package_hash: Some(staged.validation.content_hash.clone()),
        error_message: None,
        created_at: previous_package
            .as_ref()
            .map(|package| package.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    super::super::conversation_storage::activate_workspace(
        service.kernel.pool(),
        &staged.adapter,
        &package,
    )
    .await?;
    staged.version_guard.disarm();
    let cleanup_warning =
        retain_only_active_workspace_runtime(&staged.package_root, &staged.version_dir)
            .err()
            .map(|error| error.to_string());
    Ok(build_workspace_entry_value(
        EntryBuildInput {
            decision: staged.decision,
            candidate: &staged.candidate,
            active_version: staged.active_version.as_ref(),
            activated_version: Some(package.version.clone()),
            effective_hash: staged.effective_hash.clone(),
            activated_hash: Some(staged.effective_hash),
            version_dir: staged.version_dir,
            cleanup_warning,
            file_diff: staged.file_diff,
            dry_run: false,
        },
        vec![
            ("preflight", json!(staged.preflight)),
            ("package", json!(package)),
            ("adapter", json!(staged.adapter)),
            ("validation", json!(staged.validation)),
        ],
    ))
}

pub fn retain_only_active_workspace_runtime(
    package_root: &Path,
    active_dir: &Path,
) -> AppResult<()> {
    let versions_dir = package_root.join("versions");
    if !versions_dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&versions_dir).map_err(AppError::external)? {
        let entry = entry.map_err(AppError::external)?;
        let path = entry.path();
        if path == active_dir {
            continue;
        }
        let file_type = entry.file_type().map_err(AppError::external)?;
        if file_type.is_dir() {
            fs::remove_dir_all(path).map_err(AppError::external)?;
        }
    }
    Ok(())
}

pub fn discover_local_conversation_adapter_packages(
    adapter_root: &Path,
) -> AppResult<Vec<ConversationScriptCatalogItem>> {
    if !adapter_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut package_dirs = fs::read_dir(adapter_root)
        .map_err(AppError::external)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if is_reserved_managed_entry(&file_name) {
                return None;
            }
            entry.file_type().ok()?.is_dir().then(|| entry.path())
        })
        .collect::<Vec<_>>();
    package_dirs.sort();

    Ok(package_dirs
        .into_iter()
        .filter_map(|package_dir| {
            let validation =
                crate::backend::infrastructure::conversations::validate_conversation_adapter_package_dir(
                    &package_dir,
                )
                .ok()?;
            let record_kind = match validation.manifest.record_kind {
                ConversationAdapterPackageRecordKind::Session => {
                    ConversationScriptRecordKind::Session
                }
                ConversationAdapterPackageRecordKind::Web => ConversationScriptRecordKind::Web,
            };
            let manifest_file = Path::new(&validation.adapter_manifest_path)
                .file_name()
                .and_then(|value| value.to_str())
                .map(str::to_string);
            Some(ConversationScriptCatalogItem {
                id: validation.manifest.package_id,
                name: validation.manifest.name,
                version: validation.manifest.version,
                record_kind,
                provider: Some("local_directory".to_string()),
                adapter_id: Some(validation.adapter_validation.manifest.id),
                description: None,
                homepage_url: None,
                repository_url: None,
                tags: Vec::new(),
                manifest_file,
                package_manifest_file: Some("conversation-adapter-package.json".to_string()),
                expected_content_hash: Some(validation.adapter_validation.content_hash),
                expected_package_hash: Some(validation.content_hash),
                expected_artifact_hash: None,
                artifact_size: None,
                source: ConversationScriptCatalogSource {
                    kind: ConversationScriptCatalogSourceKind::LocalDirectory,
                    url: package_dir.to_string_lossy().to_string(),
                    branch: None,
                    path: None,
                },
            })
        })
        .collect())
}

pub fn infer_unmanaged_adapter_origin(
    adapter: Option<&ConversationAdapter>,
) -> ConversationAdapterPackageOrigin {
    match adapter.map(|adapter| adapter.trust_state) {
        Some(crate::backend::domain::ConversationAdapterTrustState::BuiltIn) => {
            ConversationAdapterPackageOrigin::BuiltIn
        }
        _ => ConversationAdapterPackageOrigin::LegacyExternal,
    }
}

pub fn reject_conversation_package_task_conflicts(
    preflight: &ConversationAdapterPackageChangePreflight,
) -> AppResult<()> {
    if preflight.task_conflicts.is_empty() {
        Ok(())
    } else {
        Err(AppError::Conflict(format!(
            "conversation adapter package change conflicts with running tasks: {}",
            preflight.task_conflicts.join(", ")
        )))
    }
}

pub fn select_rollback_version<'a>(
    versions: &'a [crate::backend::domain::ConversationAdapterPackageVersion],
    active_version: &str,
) -> Option<&'a crate::backend::domain::ConversationAdapterPackageVersion> {
    versions
        .iter()
        .filter(|version| version.version != active_version)
        .max_by(|left, right| {
            left.installed_at
                .cmp(&right.installed_at)
                .then_with(|| left.version.cmp(&right.version))
        })
}
