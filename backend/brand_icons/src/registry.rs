//! Configurable remote icon registry source & ADR-0017 two-stage background
//! synchronization (#393).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::service::{is_valid_hex_color, BrandIconsService};
use crate::{
    domain::{monogram_for, normalize_brand_key, BrandIconCatalogEntry, BrandIconSource},
    store::upsert_brand_icon_catalog_batch_sqlx,
    svg_sanitizer::{sanitize_svg, svg_content_hash, MAX_SVG_BYTES},
};
use asset_core::contracts::AppError;
use asset_core::contracts::AppResult;
use asset_core::runtime::app_settings::BackendSettings;
use asset_core::runtime::app_settings::IconRegistrySettings;
use asset_core::runtime::settings_persistence::get_app_settings_with_home_sqlx;
use asset_core::runtime::settings_persistence::save_app_settings_with_home_sqlx;
use asset_core::runtime::settings_persistence::save_app_settings_with_revision_and_home_sqlx;
use asset_core::runtime::KernelRuntime;
use asset_core::tasks::stages;
use asset_core::tasks::task_view::TaskView;
use asset_core::tasks::ConflictPolicy;
use asset_core::tasks::InfraError;
use asset_core::tasks::InfraResult;
use asset_core::tasks::PipelineDescriptor;
use asset_core::tasks::TaskHandle;
use asset_core::tasks::TaskKind;
use asset_core::tasks::TaskOutput;
use asset_core::tasks::TaskSpec;

/// Environment override for the remote icon registry manifest URL.
pub const ICON_REGISTRY_SOURCE_ENV: &str = "ASSETIWEAVE_ICON_REGISTRY_SOURCE";

/// Expected `schema_version` inside `icon-registry.json`.
pub const ICON_REGISTRY_MANIFEST_SCHEMA_VERSION: u32 = 1;

const MAX_SOURCE_URL_BYTES: usize = 2048;
const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
const MAX_SVG_FETCH_BYTES: usize = MAX_SVG_BYTES * 2;
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const FETCH_CONCURRENCY: usize = 8;

/// Resolved remote icon registry settings view surfaced to the desktop UI & CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IconRegistrySourceView {
    /// Effective source URL (empty string when unconfigured).
    pub source: String,
    /// `"default"` | `"database"` | `"env"`.
    pub origin: String,
    /// User-persisted source URL in `settings.iconRegistry.source`, if any.
    pub stored_source: Option<String>,
    pub etag: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_synced_count: Option<u64>,
    pub last_error: Option<String>,
}

/// Request payload for `set_icon_registry_source`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetIconRegistrySourceParams {
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RemoteIconRegistryManifest {
    #[serde(alias = "schemaVersion")]
    schema_version: u32,
    #[serde(default, alias = "baseUrl")]
    base_url: Option<String>,
    #[serde(default)]
    icons: Vec<RemoteIconManifestItem>,
}

#[derive(Debug, Clone, Deserialize)]
struct RemoteIconManifestItem {
    id: String,
    #[serde(default, alias = "displayName")]
    display_name: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default, alias = "accentColor")]
    accent_color: Option<String>,
    #[serde(default, alias = "legacyIcon")]
    legacy_icon: Option<String>,
    #[serde(default)]
    svg: Option<String>,
    #[serde(default, alias = "svgUrl")]
    svg_url: Option<String>,
}

enum SyncFetchOutcome {
    SkippedEmpty,
    NotModified,
    Fetched {
        entries: Vec<BrandIconCatalogEntry>,
        etag: Option<String>,
        skipped_invalid: u64,
    },
}

impl BrandIconsService {
    /// Return effective remote icon registry configuration, origin (`default` /
    /// `database` / `env`), and last sync status without making network calls.
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub async fn get_icon_registry_settings(&self) -> AppResult<IconRegistrySourceView> {
        let env_source = std::env::var(ICON_REGISTRY_SOURCE_ENV).ok();
        self.get_icon_registry_settings_with_env(env_source.as_deref())
            .await
    }

    pub async fn get_icon_registry_settings_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        let home = self.kernel.config().home_dir.clone();
        let file = get_app_settings_with_home_sqlx(self.kernel.pool(), Some(&home)).await?;
        let typed = BackendSettings::from_value(&file.settings)?;
        Ok(build_source_view(&typed.icon_registry, env_source))
    }

    /// Persist a custom remote `icon-registry.json` URL into app settings and
    /// advance `StateDomain::Settings`.
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub async fn set_icon_registry_source(
        &self,
        source: &str,
    ) -> AppResult<IconRegistrySourceView> {
        let env_source = std::env::var(ICON_REGISTRY_SOURCE_ENV).ok();
        self.set_icon_registry_source_with_env(source, env_source.as_deref())
            .await
    }

    pub async fn set_icon_registry_source_with_env(
        &self,
        source: &str,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        let validated = validate_icon_registry_url(source)?;
        let home = self.kernel.config().home_dir.clone();
        let file = get_app_settings_with_home_sqlx(self.kernel.pool(), Some(&home)).await?;
        let mut settings_value = file.settings;
        let mut typed = BackendSettings::from_value(&settings_value)?;
        typed.icon_registry.source = Some(validated);
        typed.icon_registry.etag = None;
        typed.icon_registry.last_error = None;
        apply_icon_registry_slice(&mut settings_value, &typed.icon_registry)?;

        let saved = save_app_settings_with_revision_and_home_sqlx(
            self.kernel.pool(),
            settings_value,
            Some(&home),
        )
        .await?;
        self.kernel
            .update_app_settings_value(saved.settings.clone());
        let saved_typed = BackendSettings::from_value(&saved.settings)?;
        Ok(build_source_view(&saved_typed.icon_registry, env_source))
    }

    /// Clear persisted remote icon registry configuration, returning to silent
    /// default mode (`source = ""`, `origin = "default"` unless env overrides).
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub async fn reset_icon_registry_source(&self) -> AppResult<IconRegistrySourceView> {
        let env_source = std::env::var(ICON_REGISTRY_SOURCE_ENV).ok();
        self.reset_icon_registry_source_with_env(env_source.as_deref())
            .await
    }

    pub async fn reset_icon_registry_source_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<IconRegistrySourceView> {
        let home = self.kernel.config().home_dir.clone();
        let file = get_app_settings_with_home_sqlx(self.kernel.pool(), Some(&home)).await?;
        let mut settings_value = file.settings;
        let mut typed = BackendSettings::from_value(&settings_value)?;
        typed.icon_registry = IconRegistrySettings::default();
        apply_icon_registry_slice(&mut settings_value, &typed.icon_registry)?;

        let saved = save_app_settings_with_revision_and_home_sqlx(
            self.kernel.pool(),
            settings_value,
            Some(&home),
        )
        .await?;
        self.kernel
            .update_app_settings_value(saved.settings.clone());
        let saved_typed = BackendSettings::from_value(&saved.settings)?;
        Ok(build_source_view(&saved_typed.icon_registry, env_source))
    }

    /// Trigger an ADR-0017 two-stage background pipeline sync for the configured
    /// remote icon registry. Returns immediately with the tracked [`TaskView`].
    // Explicit host/env/process boundary (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub async fn sync_icon_registry(&self) -> AppResult<TaskView> {
        let env_source = std::env::var(ICON_REGISTRY_SOURCE_ENV).ok();
        let handle = self.spawn_sync_icon_registry_task(env_source)?;
        let snapshot = self
            .kernel
            .task_runtime()
            .get(handle.task_id())
            .ok_or_else(|| AppError::NotFound(format!("任务未找到: {}", handle.task_id())))?;
        Ok(TaskView::from_snapshot(&snapshot))
    }

    pub fn spawn_sync_icon_registry_task(
        &self,
        env_source: Option<String>,
    ) -> AppResult<TaskHandle<Value>> {
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::ICON_REGISTRY_FETCH, "拉取并校验远程图标清单")
            .stage(stages::ICON_REGISTRY_PERSIST, "差量持久化品牌图标")
            .build();
        let spec = TaskSpec::new(
            TaskKind::BrandIconSync,
            Some("icon_registry:sync".to_string()),
        )
        .with_title("同步远程图标中心")
        .with_conflict_policy(ConflictPolicy::Coalesce)
        .with_pipeline(pipeline);

        let pool = self.kernel.pool().clone();
        let kernel = Arc::clone(&self.kernel);
        let home = self.kernel.config().home_dir.clone();

        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let file = get_app_settings_with_home_sqlx(&pool, Some(&home)).await?;
                let typed = BackendSettings::from_value(&file.settings)?;
                let (effective_source, _origin, _) = resolve_icon_registry_source(
                    env_source.as_deref(),
                    typed.icon_registry.source.as_deref(),
                );

                let outcome = {
                    let mut stage = cx.enter_stage(stages::ICON_REGISTRY_FETCH);
                    if effective_source.is_empty() {
                        stage.progress(
                            1,
                            Some(1),
                            Some("未配置远程图标源，已跳过同步".to_string()),
                        );
                        SyncFetchOutcome::SkippedEmpty
                    } else {
                        stage.progress(0, Some(1), Some("正在拉取远程图标清单".to_string()));
                        match fetch_and_prepare_remote_icons(
                            &effective_source,
                            typed.icon_registry.etag.as_deref(),
                        )
                        .await
                        {
                            Ok(outcome) => {
                                if let SyncFetchOutcome::Fetched {
                                    ref entries,
                                    skipped_invalid,
                                    ..
                                } = outcome
                                {
                                    stage.record_metric(
                                        "manifest_valid_icons",
                                        entries.len() as u64,
                                    );
                                    stage
                                        .record_metric("manifest_skipped_invalid", skipped_invalid);
                                }
                                stage.progress(1, Some(1), Some("远程清单校验完成".to_string()));
                                outcome
                            }
                            Err(error) => {
                                let message = error.to_string();
                                let _ = persist_sync_metadata_no_bump(
                                    &pool,
                                    &kernel,
                                    &home,
                                    None,
                                    None,
                                    None,
                                    Some(message.clone()),
                                )
                                .await;
                                stage.record_failure(
                                    "icon_registry_fetch_failed",
                                    message.clone(),
                                    true,
                                );
                                return Err(error);
                            }
                        }
                    }
                };

                let mut stage = cx.enter_stage(stages::ICON_REGISTRY_PERSIST);
                stage.progress(0, Some(1), Some("正在比对差量并持久化图标".to_string()));
                match outcome {
                    SyncFetchOutcome::SkippedEmpty => {
                        stage.progress(1, Some(1), Some("静默完成".to_string()));
                        Ok(TaskOutput::with_summary(
                            serde_json::json!({
                                "skippedEmpty": true,
                                "notModified": false,
                                "writtenCount": 0,
                                "syncedCount": 0,
                            }),
                            "未配置远程图标源",
                        ))
                    }
                    SyncFetchOutcome::NotModified => {
                        persist_sync_metadata_no_bump(
                            &pool,
                            &kernel,
                            &home,
                            typed.icon_registry.etag.clone(),
                            Some(Utc::now().to_rfc3339()),
                            typed.icon_registry.last_synced_count,
                            None,
                        )
                        .await?;
                        stage.record_metric("not_modified", 1);
                        stage.progress(1, Some(1), Some("远程清单未变更 (ETag 304)".to_string()));
                        Ok(TaskOutput::with_summary(
                            serde_json::json!({
                                "skippedEmpty": false,
                                "notModified": true,
                                "writtenCount": 0,
                                "syncedCount": typed.icon_registry.last_synced_count.unwrap_or(0),
                            }),
                            "远程图标清单已是最新 (304)",
                        ))
                    }
                    SyncFetchOutcome::Fetched {
                        entries,
                        etag,
                        skipped_invalid,
                    } => {
                        let total_valid = entries.len() as u64;
                        let written = upsert_brand_icon_catalog_batch_sqlx(&pool, &entries, true)
                            .await
                            .map_err(|err| InfraError::External(err.to_string()))?;
                        persist_sync_metadata_no_bump(
                            &pool,
                            &kernel,
                            &home,
                            etag,
                            Some(Utc::now().to_rfc3339()),
                            Some(total_valid),
                            None,
                        )
                        .await?;
                        stage.record_metric("written_icons", written as u64);
                        stage.record_metric("total_valid_icons", total_valid);
                        stage.progress(1, Some(1), Some("远程图标同步完成".to_string()));
                        Ok(TaskOutput::with_summary(
                            serde_json::json!({
                                "skippedEmpty": false,
                                "notModified": false,
                                "writtenCount": written,
                                "syncedCount": total_valid,
                                "skippedInvalidCount": skipped_invalid,
                            }),
                            format!("已同步 {total_valid} 项远程图标（变更 {written} 项）"),
                        ))
                    }
                }
            })
            .map_err(AppError::from)
    }
}

/// Pure validation for `iconRegistry.source`.
///
/// Allows `https://`, plus `http://localhost`, `http://127.0.0.1`, and absolute
/// `file://` URIs for local development and tests.
pub fn validate_icon_registry_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "远程图标清单 URL 不能为空；如需清空请使用恢复默认".to_string(),
        ));
    }
    if trimmed.len() > MAX_SOURCE_URL_BYTES || trimmed.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "远程图标清单 URL 格式非法或过长".to_string(),
        ));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|err| AppError::Validation(format!("远程图标清单 URL 无效: {err}")))?;

    match parsed.scheme() {
        "https" => {
            if parsed.host_str().is_none_or(str::is_empty) {
                return Err(AppError::Validation("HTTPS URL 缺少主机名".to_string()));
            }
            Ok(trimmed.to_string())
        }
        "http" => {
            let host = parsed.host_str().unwrap_or_default();
            if matches!(host, "localhost" | "127.0.0.1") {
                Ok(trimmed.to_string())
            } else {
                Err(AppError::Validation(
                    "出于安全策略，HTTP 协议仅允许 localhost 或 127.0.0.1，请改用 HTTPS".to_string(),
                ))
            }
        }
        "file" => {
            let path = parsed.to_file_path().map_err(|_| {
                AppError::Validation("file:// URL 必须指向有效的绝对本地文件路径".to_string())
            })?;
            if !path.is_absolute() {
                return Err(AppError::Validation(
                    "file:// URL 必须为绝对路径".to_string(),
                ));
            }
            Ok(trimmed.to_string())
        }
        other => Err(AppError::Validation(format!(
            "不支持的远程图标源协议 `{other}://`，仅允许 https://（本地调试可用 localhost/127.0.0.1 http:// 或 file://）"
        ))),
    }
}

pub(crate) fn resolve_icon_registry_source(
    env_value: Option<&str>,
    db_value: Option<&str>,
) -> (String, &'static str, Option<String>) {
    let pick = |raw: Option<&str>| -> Option<String> {
        raw.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let stored = pick(db_value);
    if let Some(env_src) = pick(env_value) {
        return (env_src, "env", stored);
    }
    if let Some(db_src) = stored.clone() {
        return (db_src, "database", stored);
    }
    (String::new(), "default", None)
}

fn build_source_view(
    settings: &IconRegistrySettings,
    env_source: Option<&str>,
) -> IconRegistrySourceView {
    let (source, origin, stored_source) =
        resolve_icon_registry_source(env_source, settings.source.as_deref());
    IconRegistrySourceView {
        source,
        origin: origin.to_string(),
        stored_source,
        etag: settings.etag.clone(),
        last_synced_at: settings.last_synced_at.clone(),
        last_synced_count: settings.last_synced_count,
        last_error: settings.last_error.clone(),
    }
}

fn apply_icon_registry_slice(
    settings_value: &mut Value,
    slice: &IconRegistrySettings,
) -> AppResult<()> {
    let root = settings_value
        .as_object_mut()
        .ok_or_else(|| AppError::Validation("应用设置根节点必须为 JSON 对象".to_string()))?;
    if *slice == IconRegistrySettings::default() {
        root.remove("iconRegistry");
    } else {
        let encoded = serde_json::to_value(slice)
            .map_err(|err| AppError::External(format!("序列化图标源设置失败: {err}")))?;
        root.insert("iconRegistry".to_string(), encoded);
    }
    Ok(())
}

async fn persist_sync_metadata_no_bump(
    pool: &SqlitePool,
    kernel: &Arc<KernelRuntime>,
    home: &Path,
    etag: Option<String>,
    last_synced_at: Option<String>,
    last_synced_count: Option<u64>,
    last_error: Option<String>,
) -> InfraResult<()> {
    let file = get_app_settings_with_home_sqlx(pool, Some(home)).await?;
    let mut settings_value = file.settings;
    let mut typed = BackendSettings::from_value(&settings_value)?;
    if etag.is_some() {
        typed.icon_registry.etag = etag;
    }
    if last_synced_at.is_some() {
        typed.icon_registry.last_synced_at = last_synced_at;
    }
    if last_synced_count.is_some() {
        typed.icon_registry.last_synced_count = last_synced_count;
    }
    typed.icon_registry.last_error = last_error;
    apply_icon_registry_slice(&mut settings_value, &typed.icon_registry)
        .map_err(|err| InfraError::Validation(err.to_string()))?;

    let saved = save_app_settings_with_home_sqlx(pool, settings_value, Some(home)).await?;
    kernel.update_app_settings_value(saved.settings);
    Ok(())
}

async fn fetch_and_prepare_remote_icons(
    effective_source: &str,
    existing_etag: Option<&str>,
) -> InfraResult<SyncFetchOutcome> {
    let normalized = validate_icon_registry_url(effective_source)
        .map_err(|err| InfraError::Validation(err.to_string()))?;
    let manifest_url = reqwest::Url::parse(&normalized)
        .map_err(|err| InfraError::Validation(format!("无效 URL: {err}")))?;

    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(|err| InfraError::External(format!("构造 HTTP 客户端失败: {err}")))?;

    let (manifest_bytes, etag) = if manifest_url.scheme() == "file" {
        let path = manifest_url
            .to_file_path()
            .map_err(|_| InfraError::Validation("无效的 file:// 路径".to_string()))?;
        let bytes = tokio::fs::read(&path)
            .await
            .map_err(|err| InfraError::External(format!("读取本地图标清单失败: {err}")))?;
        (bytes, None)
    } else {
        let mut req = client.get(manifest_url.clone());
        if let Some(tag) = existing_etag.map(str::trim).filter(|t| !t.is_empty()) {
            req = req.header(reqwest::header::IF_NONE_MATCH, tag);
        }
        let resp = req
            .send()
            .await
            .map_err(|err| InfraError::External(format!("请求远程图标清单失败: {err}")))?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(SyncFetchOutcome::NotModified);
        }
        if !resp.status().is_success() {
            return Err(InfraError::External(format!(
                "远程图标清单返回错误状态: HTTP {}",
                resp.status().as_u16()
            )));
        }
        if let Some(len) = resp.content_length() {
            if len > MAX_MANIFEST_BYTES as u64 {
                return Err(InfraError::Validation(
                    "远程图标清单体积超出限制".to_string(),
                ));
            }
        }
        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|val| val.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| InfraError::External(format!("读取远程图标清单响应失败: {err}")))?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(InfraError::Validation(
                "远程图标清单体积超出限制".to_string(),
            ));
        }
        (bytes.to_vec(), etag)
    };

    let manifest: RemoteIconRegistryManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|err| InfraError::Validation(format!("解析 icon-registry.json 失败: {err}")))?;
    if manifest.schema_version != ICON_REGISTRY_MANIFEST_SCHEMA_VERSION {
        return Err(InfraError::Validation(format!(
            "不支持的远程图标清单 schema_version: {}（仅支持 {}）",
            manifest.schema_version, ICON_REGISTRY_MANIFEST_SCHEMA_VERSION
        )));
    }

    let anchor_url = resolve_manifest_anchor(&manifest_url, manifest.base_url.as_deref())?;
    let semaphore = Arc::new(Semaphore::new(FETCH_CONCURRENCY));
    let mut join_set = JoinSet::new();
    let now = Utc::now().to_rfc3339();
    let mut skipped_invalid = 0u64;

    for item in manifest.icons {
        let brand_key = normalize_brand_key(&item.id);
        if brand_key.is_empty() {
            skipped_invalid += 1;
            continue;
        }
        let anchor_clone = anchor_url.clone();
        let manifest_clone = manifest_url.clone();
        let client_clone = client.clone();
        let semaphore_clone = Arc::clone(&semaphore);
        let now_clone = now.clone();
        join_set.spawn(async move {
            let Ok(_permit) = semaphore_clone.acquire_owned().await else {
                return None;
            };
            prepare_manifest_item(
                item,
                brand_key,
                &manifest_clone,
                &anchor_clone,
                &client_clone,
                &now_clone,
            )
            .await
        });
    }

    let mut entries = Vec::new();
    while let Some(res) = join_set.join_next().await {
        match res {
            Ok(Some(entry)) => entries.push(entry),
            Ok(None) => skipped_invalid += 1,
            Err(_) => skipped_invalid += 1,
        }
    }
    entries.sort_by(|left, right| left.brand_key.cmp(&right.brand_key));

    Ok(SyncFetchOutcome::Fetched {
        entries,
        etag,
        skipped_invalid,
    })
}

fn resolve_manifest_anchor(
    manifest_url: &reqwest::Url,
    base_url: Option<&str>,
) -> InfraResult<reqwest::Url> {
    let Some(raw_base) = base_url.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(manifest_url.clone());
    };
    let joined = manifest_url
        .join(raw_base)
        .map_err(|err| InfraError::Validation(format!("远程清单 base_url 无效: {err}")))?;
    if !is_same_origin_or_contained(manifest_url, &joined) {
        return Err(InfraError::Validation(
            "远程清单 base_url 不允许指向跨源地址".to_string(),
        ));
    }
    Ok(joined)
}

fn is_same_origin_or_contained(manifest_url: &reqwest::Url, candidate: &reqwest::Url) -> bool {
    if manifest_url.scheme() == "file" {
        if candidate.scheme() != "file" {
            return false;
        }
        let Ok(manifest_path) = manifest_url.to_file_path() else {
            return false;
        };
        let Ok(candidate_path) = candidate.to_file_path() else {
            return false;
        };
        let Some(manifest_dir) = manifest_path.parent() else {
            return false;
        };
        let Ok(canon_dir) = manifest_dir.canonicalize() else {
            return normalize_lexical(&candidate_path).starts_with(normalize_lexical(manifest_dir));
        };
        match candidate_path.canonicalize() {
            Ok(canon_candidate) => canon_candidate.starts_with(&canon_dir),
            Err(_) => {
                normalize_lexical(&candidate_path).starts_with(normalize_lexical(manifest_dir))
            }
        }
    } else {
        candidate.scheme() == manifest_url.scheme()
            && candidate.host_str() == manifest_url.host_str()
            && candidate.port_or_known_default() == manifest_url.port_or_known_default()
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

async fn prepare_manifest_item(
    item: RemoteIconManifestItem,
    brand_key: String,
    manifest_url: &reqwest::Url,
    anchor_url: &reqwest::Url,
    client: &reqwest::Client,
    now: &str,
) -> Option<BrandIconCatalogEntry> {
    let (raw_svg, source_url) = if let Some(inline) =
        item.svg.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        (inline.to_string(), Some(manifest_url.to_string()))
    } else if let Some(svg_url_raw) = item
        .svg_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let Ok(resolved) = anchor_url.join(svg_url_raw) else {
            tracing::debug!(brand_key = %brand_key, "skipped invalid relative svg_url");
            return None;
        };
        if !is_same_origin_or_contained(manifest_url, &resolved) {
            tracing::warn!(brand_key = %brand_key, url = %resolved, "blocked cross-origin svg_url in remote icon registry");
            return None;
        }
        let svg_text = if resolved.scheme() == "file" {
            let path = resolved.to_file_path().ok()?;
            let bytes = tokio::fs::read(&path).await.ok()?;
            if bytes.len() > MAX_SVG_FETCH_BYTES {
                return None;
            }
            String::from_utf8(bytes).ok()?
        } else {
            let resp = client.get(resolved.clone()).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            if let Some(len) = resp.content_length() {
                if len > MAX_SVG_FETCH_BYTES as u64 {
                    return None;
                }
            }
            let bytes = resp.bytes().await.ok()?;
            if bytes.len() > MAX_SVG_FETCH_BYTES {
                return None;
            }
            String::from_utf8(bytes.to_vec()).ok()?
        };
        (svg_text, Some(resolved.to_string()))
    } else {
        return None;
    };

    let sanitized = match sanitize_svg(&raw_svg) {
        Ok(svg) if !svg.is_empty() => svg,
        _ => return None,
    };
    let display_name = item
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| brand_key.clone());
    let aliases = item
        .aliases
        .into_iter()
        .map(|a| normalize_brand_key(&a))
        .filter(|a| !a.is_empty() && a != &brand_key)
        .collect();
    let accent_color = item
        .accent_color
        .as_deref()
        .map(str::trim)
        .filter(|c| is_valid_hex_color(c))
        .map(str::to_string);
    let legacy_icon = item
        .legacy_icon
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.chars().take(4).collect())
        .unwrap_or_else(|| monogram_for(&display_name));
    let content_hash = svg_content_hash(&sanitized);

    Some(BrandIconCatalogEntry {
        brand_key,
        display_name,
        aliases,
        accent_color,
        legacy_icon,
        svg_content: sanitized,
        source: BrandIconSource::Remote,
        source_url,
        content_hash,
        updated_at: now.to_string(),
    })
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
