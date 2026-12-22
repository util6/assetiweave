//! `/v1/ext/ingest` 入库编排（#410）。
//!
//! 流程（全部经 `WebBridgeService` 收口）：
//!   1. 按 `(site_id, 规范化小写 account_identifier)` 幂等匹配或自动建号；
//!   2. 账号 `Disabled` → 拒绝写入，绝不越权改回 `Active`；
//!   3. 在会话导入互斥门禁内，把增量会话按 `external_id` 幂等合并进该账号工作区的
//!      标准化快照（`<location>/sessions.json`）；
//!   4. 调用对应对话适配器包（如 `gemini-web`）完成声明式卡片投影；
//!   5. 在**同一个** `BEGIN IMMEDIATE` 事务内完成会话入库、游标回写，并同时推进
//!      `accounts` 与 `conversations` 的 `state_revisions`（ADR-0025）。

use super::accounts::resolve_or_create_companion_account;
use super::protocol::{IngestRequest, IngestResponse};
use super::service::WebBridgeService;
use crate::accounts::AccountStatus;
use crate::conversations::{ConversationStream, NormalizedConversationSession};
use asset_core::application::{AppError, AppResult};
use asset_core::domain::StateDomain;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 标准化快照文件名（与 `gemini-web` 等适配器的 `resolveSessionsPath` 首选项一致）。
const SNAPSHOT_FILE_NAME: &str = "sessions.json";

impl WebBridgeService {
    /// 伴侣扩展回传增量会话的入库入口。
    pub async fn ingest_web_companion_sessions(
        &self,
        request: &IngestRequest,
    ) -> AppResult<IngestResponse> {
        let site_id = request.site_id.trim();
        if site_id.is_empty() {
            return Err(AppError::Validation(
                "site_id must not be empty".to_string(),
            ));
        }
        // 先校验插件启用态，避免停用插件通过 ingest 越权自动建号。
        if !self
            .conversations
            .load_plugin_enablement()
            .await?
            .is_adapter_enabled(site_id)
        {
            return Err(AppError::Conflict(format!(
                "plugin_disabled: conversation plugin is not enabled for site {site_id}"
            )));
        }
        let account = resolve_or_create_companion_account(
            self,
            site_id,
            &request.account.account_identifier,
            request.account.display_name.as_deref(),
            request.account.avatar_url.as_deref(),
        )
        .await?;
        if account.status == AccountStatus::Disabled {
            return Err(AppError::Conflict(format!(
                "account_disabled: companion account {} is disabled by the user",
                account.id
            )));
        }
        let web_sync =
            crate::accounts::store::load_web_sync_config_sqlx(self.kernel.pool(), &account.id)
                .await
                .map_err(AppError::Store)?
                .ok_or_else(|| {
                    AppError::NotFound(format!(
                        "web sync binding not found for account {}",
                        account.id
                    ))
                })?;
        let source = crate::conversations::load_source(self.kernel.pool(), &web_sync.source_id)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation stream not found: {}",
                    web_sync.source_id
                ))
            })?;

        let _import_guard = self.conversations.import_gate().lock().await;

        let work_dir = self.resolve_snapshot_dir(&source)?;
        let sessions_for_snapshot = request.sessions.clone();
        tokio::task::spawn_blocking(move || merge_snapshot(&work_dir, &sessions_for_snapshot))
            .await
            .map_err(|error| AppError::external(format!("snapshot merge panicked: {error}")))??;
        let incoming_ids: HashSet<&str> = request
            .sessions
            .iter()
            .map(|session| session.external_id.as_str())
            .collect();
        let projected: Vec<NormalizedConversationSession> = self
            .project_snapshot_through_adapter(&source)
            .await?
            .into_iter()
            .filter(|session| incoming_ids.contains(session.external_id.as_str()))
            .collect();

        let result = self
            .persist_companion_ingest(&account.id, &source, &projected, request.cursor.as_ref())
            .await?;
        self.kernel.notify_domain_events();

        Ok(IngestResponse {
            account_id: account.id,
            imported_sessions: result.session_count,
            changed_sessions: result.changed_session_count,
            skipped_sessions: result.skipped_session_count,
        })
    }

    fn resolve_snapshot_dir(&self, source: &ConversationStream) -> AppResult<PathBuf> {
        let expanded = asset_core::infrastructure::path_utils::expand_path(&source.location)
            .map_err(AppError::Infra)?;
        Ok(expanded)
    }

    /// 调用对应对话适配器包做声明式卡片投影。
    async fn project_snapshot_through_adapter(
        &self,
        source: &ConversationStream,
    ) -> AppResult<Vec<NormalizedConversationSession>> {
        let adapter = crate::conversations::load_adapter(self.kernel.pool(), &source.adapter_id)
            .await
            .map_err(crate::conversations::conversation_storage_error)?;
        let settings = self.kernel.app_settings_value();
        crate::conversations::read_source_sessions_with_adapter_with_settings(
            adapter.as_ref(),
            source,
            &settings,
        )
        .await
        .map_err(AppError::Infra)
    }

    /// 单事务落库：会话入库 + 游标回写 + `accounts` / `conversations` 双域修订推进。
    async fn persist_companion_ingest(
        &self,
        account_id: &str,
        source: &ConversationStream,
        sessions: &[NormalizedConversationSession],
        cursor: Option<&Value>,
    ) -> AppResult<crate::conversations::ConversationImportResult> {
        let pool = self.kernel.pool();
        let _tenant_id = "default";
        let mut tx = asset_core::store::begin_immediate(pool)
            .await
            .map_err(AppError::Store)?;
        let result = crate::conversations::import_web_record_sessions_tx(&mut tx, source, sessions)
            .await
            .map_err(AppError::Store)?;
        if result.changed_session_count > 0 {
            asset_core::store::bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
                .await
                .map_err(AppError::Store)?;
        }

        if let Some(cursor) = cursor.filter(|value| !value.is_null()) {
            let mut updated = source.clone();
            let mut config = updated
                .config_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default();
            config.insert("web_sync_cursor".to_string(), cursor.clone());
            updated.config_json = Some(Value::Object(config).to_string());
            updated.updated_at = Utc::now().to_rfc3339();
            let os_usernames = crate::conversations::host_os_usernames();
            let os_username_refs: Vec<&str> = os_usernames.iter().map(String::as_str).collect();
            crate::conversations::upsert_conversation_stream_tx(
                &mut tx,
                &updated,
                &os_username_refs,
            )
            .await
            .map_err(AppError::Store)?;
        }
        let now = Utc::now().to_rfc3339();
        if let Some(mut config) =
            crate::accounts::store::load_web_sync_config_tx(&mut tx, account_id)
                .await
                .map_err(AppError::Store)?
        {
            config.last_synced_at = Some(now.clone());
            crate::accounts::store::update_web_sync_config_tx(&mut tx, &config)
                .await
                .map_err(AppError::Store)?;
        }
        if let Some(mut account) = crate::accounts::store::load_account_tx(&mut tx, account_id)
            .await
            .map_err(AppError::Store)?
        {
            if account.status != AccountStatus::Disabled {
                account.status = AccountStatus::Active;
                account.last_error_code = None;
                account.last_error_message = None;
                account.last_verified_at = Some(now.clone());
                account.updated_at = now;
                crate::accounts::store::update_account_tx(&mut tx, &account)
                    .await
                    .map_err(AppError::Store)?;
            }
        }
        // 一个逻辑写一次 bump：账号域与会话域在同一个事务里一起推进。
        asset_core::store::bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        Ok(result)
    }
}

/// 读取某个数据流当前的网页增量游标（`conversation_streams.config_json.web_sync_cursor`）。
pub(crate) fn companion_cursor(source: &ConversationStream) -> Option<Value> {
    source
        .config_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|value| value.get("web_sync_cursor").cloned())
        .filter(|value| !value.is_null())
}

/// 按 `external_id` 幂等合并进工作区标准化快照（原子替换）。
fn merge_snapshot(work_dir: &Path, incoming: &[NormalizedConversationSession]) -> AppResult<()> {
    std::fs::create_dir_all(work_dir).map_err(AppError::external)?;
    let path = work_dir.join(SNAPSHOT_FILE_NAME);
    let mut merged: Vec<NormalizedConversationSession> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|value| value.get("sessions").cloned())
        .and_then(|value| serde_json::from_value::<Vec<NormalizedConversationSession>>(value).ok())
        .unwrap_or_default();

    for session in incoming {
        match merged
            .iter_mut()
            .find(|existing| existing.external_id == session.external_id)
        {
            Some(existing) => *existing = session.clone(),
            None => merged.push(session.clone()),
        }
    }

    let payload = json!({ "sessions": merged });
    let temporary = work_dir.join(format!("{SNAPSHOT_FILE_NAME}.tmp"));
    std::fs::write(&temporary, payload.to_string()).map_err(AppError::external)?;
    std::fs::rename(&temporary, &path).map_err(AppError::external)?;
    Ok(())
}
