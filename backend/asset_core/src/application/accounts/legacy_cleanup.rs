use crate::backend::application::prelude::*;
use crate::backend::infrastructure::runtime::RuntimeConfig;
use sqlx::SqlitePool;

const LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID: &str = "legacy_web_capture_cleanup_v1";

/// #413：启动期一次性安全清理旧网页采集管线遗留产物：
/// - 删除属于 `web` 域（含已被 #410 迁移清理掉主行的孤儿 Cookie 快照）的凭据文件；
/// - 删除隔离受控浏览器缓存目录（`web-profiles` / `web_profiles`）；
/// - 严格保护 `acp` 域凭据文件与 `web-sources` / `web_sources` 标准化会话快照不受任何触碰。
pub(crate) async fn cleanup_legacy_web_capture_artifacts_once_on_startup(
    pool: &SqlitePool,
    runtime_config: &RuntimeConfig,
) {
    match cleanup_legacy_web_capture_artifacts_once(pool, runtime_config).await {
        Ok((0, 0)) => {}
        Ok((removed_credentials, removed_profile_dirs)) => tracing::info!(
            target: "assetiweave.operation",
            operation = "app.legacy_web_capture.cleanup",
            removed_credentials,
            removed_profile_dirs,
            "cleaned up legacy web capture credentials and isolated profile directories"
        ),
        Err(error) => tracing::warn!(
            target: "assetiweave.operation",
            operation = "app.legacy_web_capture.cleanup",
            error = %error,
            "failed to clean up legacy web capture artifacts; will retry on next startup"
        ),
    }
}

pub(crate) async fn cleanup_legacy_web_capture_artifacts_once(
    pool: &SqlitePool,
    runtime_config: &RuntimeConfig,
) -> AppResult<(usize, usize)> {
    let already_done: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM app_settings WHERE settings_id = ?1 LIMIT 1")
            .bind(LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID)
            .fetch_optional(pool)
            .await?;
    if already_done.is_some() {
        return Ok((0, 0));
    }

    let rows: Vec<(String, String)> = sqlx::query_as("SELECT DISTINCT id, domain FROM accounts")
        .fetch_all(pool)
        .await?;
    let mut web_ids = std::collections::HashSet::new();
    let mut non_web_ids = std::collections::HashSet::new();
    for (id, domain) in rows {
        if domain == "web" {
            web_ids.insert(id);
        } else {
            non_web_ids.insert(id);
        }
    }

    let mut removed_credentials = 0usize;
    let credentials_root = &runtime_config.credentials_root;
    if credentials_root.is_dir() {
        if let Ok(entries) = std::fs::read_dir(credentials_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") || !path.is_file()
                {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if non_web_ids.contains(stem) {
                    continue;
                }
                let should_remove = if web_ids.contains(stem) {
                    true
                } else {
                    is_legacy_web_credential_snapshot(&path)
                };
                if should_remove && std::fs::remove_file(&path).is_ok() {
                    removed_credentials += 1;
                }
            }
        }
    }

    let mut removed_profile_dirs = 0usize;
    let state_root = runtime_config.isolated_state_root();
    for dir_name in ["web-profiles", "web_profiles"] {
        let dir = state_root.join(dir_name);
        if dir.is_dir() && std::fs::remove_dir_all(&dir).is_ok() {
            removed_profile_dirs += 1;
        }
    }

    let payload = serde_json::json!({
        "status": "done",
        "removed_credentials": removed_credentials,
        "removed_profile_dirs": removed_profile_dirs,
        "completed_at": chrono::Utc::now().to_rfc3339(),
    });
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) \
         VALUES (?1, 1, ?2, ?3) \
         ON CONFLICT(settings_id) DO UPDATE SET settings_json = excluded.settings_json, \
         updated_at = excluded.updated_at",
    )
    .bind(LEGACY_WEB_CAPTURE_CLEANUP_MARKER_ID)
    .bind(payload.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await?;
    tx.commit().await.map_err(AppError::Db)?;
    Ok((removed_credentials, removed_profile_dirs))
}

fn is_legacy_web_credential_snapshot(path: &std::path::Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(snapshot) =
        serde_json::from_str::<crate::backend::domain::AccountCredentialSnapshot>(&raw)
    else {
        return false;
    };
    matches!(
        snapshot.auth_type,
        crate::backend::domain::AccountAuthType::CookieJar
            | crate::backend::domain::AccountAuthType::BrowserProfile
            | crate::backend::domain::AccountAuthType::CompanionBridge
    ) || (snapshot.cookie_jar.is_some()
        && snapshot.oauth.is_none()
        && snapshot.api_key.is_none()
        && snapshot.env_overrides.is_empty())
}
