//! `aiwc account` 控制面 Agent 账号资产的服务门面（#420）。
//!
//! 与 [`super::provider`] 同构：In-Process 直连 [`ProviderService`]，不碰 Engine RPC、不手写
//! SQLite。本层只负责三件事：解析用户给的 id、把「缓存读」与「显式上游读」严格分开、
//! 把 [`ProviderServiceError`] 映射成稳定的 CLI 错误码。
//!
//! ## 两条不可越界的红线
//!
//! 1. **列表与详情永远是缓存读**：走 `list_status_snapshots` + `usage_sources`，不触发任何
//!    探活子进程，也不触发任何上游配额请求。
//! 2. **`quota --refresh` 是唯一允许读上游配额的路径**，且固定使用
//!    [`UsageRefreshTrigger::Manual`]。#419 的 `ManualOnly` 护栏因此原样保留：Antigravity
//!    账号只在这条显式命令下才会被读取，自动路径一条都没有。

use std::path::PathBuf;
use std::sync::Arc;

use crate::args::account::AccountStateArg;
use crate::error::CliError;
use crate::view_models::{
    AccountImportItemView, AccountImportPreviewViewModel, AccountImportProbeView,
    AccountImportReportViewModel, AccountImportUnreadableView, AgentAccountDetailViewModel,
    AgentAccountListViewModel, AgentAccountProbeViewModel, AgentAccountQuotaViewModel,
    AgentAccountRow, AgentQuotaSummary,
};
use agent_contracts::{DriverKind, ProviderInstanceId, StorageLayout, UsageRefreshTrigger};
use agent_providers::{
    AccountImportItemStatus, ProviderInstanceRecord, ProviderService, ProviderServiceError,
    UsageRefreshOutcome, UsageSource,
};

/// The import source `aiwc account import` reads.
///
/// The CLI command surface is unchanged: `--source` still names a data directory, and that
/// directory belongs to the built-in adapter. Adding a second source must not change what an
/// existing `--source` invocation reads.
const IMPORT_ADAPTER_ID: &str = "cockpit_tools";

/// `aiwc account` 的控制面账号资产操作集合。
pub struct AgentAccountOperations<'a> {
    service: &'a Arc<ProviderService>,
}

impl<'a> AgentAccountOperations<'a> {
    pub fn new(service: &'a Arc<ProviderService>) -> Self {
        Self { service }
    }

    // ---- read paths ----------------------------------------------------

    /// Lists every control-plane account asset from cache only.
    pub async fn list(
        &self,
        engine: Option<&str>,
        state: Option<AccountStateArg>,
    ) -> Result<AgentAccountListViewModel, CliError> {
        let driver = match engine {
            Some(raw) => Some(DriverKind::parse(raw).map_err(|error| {
                CliError::new_with_hint(
                    "INVALID_PARAMETER",
                    format!("unknown engine '{raw}': {error}"),
                    "use one of codex / claude / antigravity / opencode / codebuddy / generic_acp, or a custom ACP agent id",
                )
            })?),
            None => None,
        };

        let records = self.service.list_instances().await.map_err(map_error)?;
        let statuses = self
            .service
            .list_status_snapshots()
            .await
            .map_err(map_error)?;
        let quotas = self.service.usage_sources().await.map_err(map_error)?;

        let mut rows = records
            .iter()
            .filter(|record| {
                driver
                    .as_ref()
                    .map(|driver| &record.config.driver == driver)
                    .unwrap_or(true)
                    && state
                        .map(|state| state.matches(record.config.enabled))
                        .unwrap_or(true)
            })
            .map(|record| {
                AgentAccountRow::from_parts(
                    record,
                    statuses
                        .iter()
                        .find(|snapshot| snapshot.instance_id == record.config.instance_id),
                    quotas
                        .iter()
                        .find(|source| source.instance_id == record.config.instance_id),
                )
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| left.instance_id.cmp(&right.instance_id));
        Ok(AgentAccountListViewModel { rows })
    }

    /// One account asset, cache only.
    pub async fn show(&self, id: &str) -> Result<AgentAccountDetailViewModel, CliError> {
        let record = self.require_instance(id).await?;
        let snapshot = self
            .service
            .cached_status(record.instance_id())
            .await
            .map_err(map_error)?;
        let quota = self.cached_quota(record.instance_id().as_str()).await?;
        Ok(AgentAccountDetailViewModel {
            row: AgentAccountRow::from_parts(&record, snapshot.as_ref(), quota.as_ref()),
        })
    }

    // ---- explicit upstream paths ---------------------------------------

    /// Zero-session `initialize` handshake for exactly one account.
    ///
    /// This is the only probe `aiwc account` ever runs, and it creates no session: the engine
    /// never starts a thread, so no session residue can appear in the vendor's own store.
    pub async fn probe(&self, id: &str) -> Result<AgentAccountProbeViewModel, CliError> {
        let record = self.require_instance(id).await?;
        let snapshot = self
            .service
            .handshake_capabilities(record.instance_id())
            .await
            .map_err(map_error)?;
        Ok(AgentAccountProbeViewModel::from_snapshot(&snapshot))
    }

    /// Reads one account's quota: cached by default, upstream only with `--refresh`.
    pub async fn quota(
        &self,
        id: &str,
        refresh: bool,
    ) -> Result<AgentAccountQuotaViewModel, CliError> {
        let record = self.require_instance(id).await?;
        let instance_id = record.instance_id().as_str().to_string();
        if !refresh {
            let quota = self.cached_quota(&instance_id).await?;
            return Ok(AgentAccountQuotaViewModel {
                instance_id,
                source: "cache".to_string(),
                outcome: "cache".to_string(),
                quota: AgentQuotaSummary::from_source(quota.as_ref()),
            });
        }

        // `Manual` is hard-coded: it is the single trigger that may read Antigravity, and it is
        // only reachable from this explicit `--refresh` invocation.
        let outcome = self
            .service
            .refresh_usage_source(record.instance_id(), UsageRefreshTrigger::Manual)
            .await
            .map_err(map_error)?;
        let (label, source) = match outcome {
            UsageRefreshOutcome::Refreshed(ref source) => ("refreshed", Some(source.clone())),
            UsageRefreshOutcome::SkippedManualOnly => ("skipped_manual_only", None),
            UsageRefreshOutcome::SkippedCooldown => ("skipped_cooldown", None),
        };
        let quota = match source {
            Some(source) => Some(source),
            None => self.cached_quota(&instance_id).await?,
        };
        Ok(AgentAccountQuotaViewModel {
            instance_id,
            source: "manual_refresh".to_string(),
            outcome: label.to_string(),
            quota: AgentQuotaSummary::from_source(quota.as_ref()),
        })
    }

    // ---- external account import ---------------------------------------

    /// Read-only classification of every external account candidate.
    pub async fn import_preview(
        &self,
        source: Option<&str>,
    ) -> Result<AccountImportPreviewViewModel, CliError> {
        let path = resolve_source_path(source).map_err(|error| *error)?;
        // The preview returns the root it actually discovered through; probing again here
        // would let the reported root and the discovered accounts disagree.
        let (root, preview) = self
            .service
            .preview_account_import(IMPORT_ADAPTER_ID, path.as_deref())
            .await
            .map_err(map_error)?;
        Ok(AccountImportPreviewViewModel {
            root: root.root.as_ref().map(|path| path.display().to_string()),
            root_origin: root.origin,
            items: preview
                .items
                .iter()
                .map(|item| AccountImportItemView {
                    instance_id: item.instance_id.as_str().to_string(),
                    engine: item.driver.as_str().to_string(),
                    source_kind: item.source_kind.as_str().to_string(),
                    display_name: item.display_name.clone(),
                    account_identifier: item.account_identifier.clone(),
                    region: item.region.clone(),
                    plan_label: item.plan_label.clone(),
                    source: item.source.clone(),
                    status: item_status(item.status).to_string(),
                    message: item.message.clone(),
                })
                .collect(),
            unreadable: preview
                .unreadable
                .iter()
                .map(|entry| AccountImportUnreadableView {
                    source_kind: entry.source_kind.as_str().to_string(),
                    account_identifier: entry.account_identifier.clone(),
                    source: entry.source.clone(),
                    reason: entry.reason.clone(),
                })
                .collect(),
            new_count: preview.new_count,
            refreshable_count: preview.refreshable_count,
            already_up_to_date_count: preview.already_up_to_date_count,
            conflict_count: preview.conflict_count,
        })
    }

    /// Applies an import, then chains the lightweight handshake probe for every instance whose
    /// native `AuthOverlay` credential was just materialized.
    ///
    /// The OpenCode internal conversation-stream registration is **not** re-implemented here:
    /// `ProviderService::create_instance` / `update_instance` already run
    /// `sync_managed_stream` inside the same write, so an `IsolatedData` account registers its
    /// stream in the same SQLite transaction that advances the `conversations` state revision
    /// (ADR-0025). Nothing new is emitted and no 7th `StateDomain` is introduced.
    pub async fn import_apply(
        &self,
        source: Option<&str>,
    ) -> Result<AccountImportReportViewModel, CliError> {
        let path = resolve_source_path(source).map_err(|error| *error)?;
        // The CLI keeps its existing contract: it chains the lightweight handshake probe for
        // every instance whose native `AuthOverlay` credential was just materialized, so it
        // asks for the probe list explicitly rather than inheriting the desktop default.
        let report = self
            .service
            .apply_account_import_with_progress(
                IMPORT_ADAPTER_ID,
                path.as_deref(),
                None,
                true,
                None,
            )
            .await
            .map_err(map_error)?;

        let mut probes = Vec::with_capacity(report.probed.len());
        for instance_id in &report.probed {
            let outcome = match self.service.handshake_capabilities(instance_id).await {
                Ok(snapshot) => AccountImportProbeView {
                    instance_id: instance_id.as_str().to_string(),
                    status: "probed".to_string(),
                    message: snapshot.probed_version,
                },
                Err(error) => AccountImportProbeView {
                    instance_id: instance_id.as_str().to_string(),
                    status: "probe_failed".to_string(),
                    message: Some(error.user_message()),
                },
            };
            probes.push(outcome);
        }

        // Report which applied accounts own an internal managed conversation stream. The
        // registration itself already happened inside `create_instance` / `update_instance`;
        // this only makes the chain observable instead of assumed.
        let mut managed_streams = Vec::new();
        for instance_id in report.imported.iter().chain(report.refreshed.iter()) {
            if let Ok(record) = self.service.get_instance(instance_id).await {
                if Self::registers_managed_stream(&record) {
                    managed_streams.push(instance_id.as_str().to_string());
                }
            }
        }

        let root = self
            .service
            .probe_import_root(IMPORT_ADAPTER_ID, path.as_deref())
            .map_err(map_error)?;

        Ok(AccountImportReportViewModel {
            root: root.root.as_ref().map(|path| path.display().to_string()),
            root_origin: root.origin,
            imported: report
                .imported
                .iter()
                .map(|id| id.as_str().to_string())
                .collect(),
            refreshed: report
                .refreshed
                .iter()
                .map(|id| id.as_str().to_string())
                .collect(),
            skipped: report.skipped,
            failed: report
                .failed
                .iter()
                .map(|failure| {
                    (
                        failure.instance_id.as_str().to_string(),
                        failure.message.clone(),
                    )
                })
                .collect(),
            probes,
            managed_streams,
            managed_stream_port_injected: self.service.has_managed_stream_port(),
        })
    }

    /// True when an applied account's layout owns a managed internal conversation stream.
    pub fn registers_managed_stream(record: &ProviderInstanceRecord) -> bool {
        record.config.storage_layout == StorageLayout::IsolatedData
    }

    // ---- helpers -------------------------------------------------------

    async fn cached_quota(&self, instance_id: &str) -> Result<Option<UsageSource>, CliError> {
        let sources = self.service.usage_sources().await.map_err(map_error)?;
        Ok(sources
            .into_iter()
            .find(|source| source.instance_id.as_str() == instance_id))
    }

    async fn require_instance(&self, id: &str) -> Result<ProviderInstanceRecord, CliError> {
        let instance_id = ProviderInstanceId::parse(id).map_err(|error| {
            CliError::new_with_hint(
                "INVALID_PARAMETER",
                format!("'{id}' is not a valid Agent account instance id: {error}"),
                "run 'aiwc account list --scope agent' to see the instance ids",
            )
        })?;
        self.service
            .get_instance(&instance_id)
            .await
            .map_err(|error| match error {
                ProviderServiceError::NotFound { .. } => CliError::new_with_hint(
                    "ACCOUNT_NOT_FOUND",
                    format!("Agent account not found: {id}"),
                    "run 'aiwc account list --scope agent'",
                ),
                other => map_error(other),
            })
    }
}

fn item_status(status: AccountImportItemStatus) -> &'static str {
    match status {
        AccountImportItemStatus::New => "new",
        AccountImportItemStatus::Refreshable => "refreshable",
        AccountImportItemStatus::AlreadyUpToDate => "already_up_to_date",
        AccountImportItemStatus::Conflict => "conflict",
    }
}

/// Resolves the external account data directory for this invocation.
///
/// An explicit `--source` must exist: silently falling back to the environment probe would
/// make a preview read a directory the user did not name. `None` means "run the adapter's
/// full probe", which is the historical behaviour of omitting the flag.
fn resolve_source_path(source: Option<&str>) -> Result<Option<PathBuf>, Box<CliError>> {
    match source {
        Some(raw) => {
            let path = PathBuf::from(raw);
            if !path.is_dir() {
                return Err(Box::new(CliError::new_with_hint(
                    "INVALID_PARAMETER",
                    format!("--source '{raw}' is not an existing directory"),
                    "pass an existing external account data directory",
                )));
            }
            Ok(Some(path))
        }
        None => Ok(None),
    }
}

fn map_error(error: ProviderServiceError) -> CliError {
    let (code, hint) = match error.code() {
        "not_found" => (
            "ACCOUNT_NOT_FOUND",
            "run 'aiwc account list --scope agent' to see the account assets",
        ),
        "already_exists" => (
            "ACCOUNT_ALREADY_EXISTS",
            "run 'aiwc account show <id>' to inspect the existing account asset",
        ),
        "native_primary_already_exists" | "native_primary_protected" => (
            "NATIVE_PRIMARY_PROTECTED",
            "the machine's own engine slot may be disabled but never replaced; add a managed auth_overlay account instead",
        ),
        "maintenance_busy" => (
            "MAINTENANCE_BUSY",
            "another operation is already running for this account; retry when it finishes",
        ),
        "invalid_request" | "contract_error" => (
            "INVALID_PARAMETER",
            "run 'aiwc account show <id>' and retry with a supported value",
        ),
        "adapter_unavailable" => (
            "ADAPTER_UNAVAILABLE",
            "no adapter is registered for this engine in this build",
        ),
        _ => (
            "ACCOUNT_FAILED",
            "run 'aiwc account list --scope agent' and retry",
        ),
    };
    CliError::new_with_hint(code, error.user_message(), hint)
        .with_details(serde_json::json!({ "providerCode": error.code() }))
}
