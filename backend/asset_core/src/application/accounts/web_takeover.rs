use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    AccountAuthType, AccountCredentialSnapshot, CredentialCookieJar, WebBrowserEngine,
    WebSyncAccountConfig,
};
use crate::backend::infrastructure::browser_host::{
    BrowserEngine, InteractiveCloseOutcome, LockedBrowserEngine,
};
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    run_web_plugin_v2, WebPluginAction, WebPluginCredentialsUpdatedEvent, WebPluginIdentityEvent,
    WebPluginManifest, WebPluginMode, WebPluginV2Event, WebPluginV2EventSink,
    WebPluginV2RunOptions, WebPluginV2RunOutput,
};
use crate::backend::infrastructure::path_utils::normalize_std_path_for_storage;
use crate::backend::infrastructure::tasks::TaskContext;
use crate::backend::store::{
    begin_immediate, load_account_sqlx, load_web_sync_config_sqlx, update_account_sqlx_tx,
    update_web_sync_config_sqlx_tx,
};
use chrono::Utc;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

#[derive(Debug)]
pub(crate) enum InteractiveSessionOutcome {
    Completed {
        output: Box<WebPluginV2RunOutput>,
        engine: BrowserEngine,
        executable: PathBuf,
    },
    UserClosed,
    TimedOut,
    Cancelled,
}

pub(crate) struct InteractiveSessionParams<'a> {
    pub service: &'a AppService,
    pub manifest: &'a WebPluginManifest,
    pub action: WebPluginAction,
    pub auth_type: AccountAuthType,
    pub account_id: &'a str,
    pub site_id: &'a str,
    pub target_url: &'a str,
    pub locked_engine: Option<&'a LockedBrowserEngine>,
    pub credentials: Option<&'a AccountCredentialSnapshot>,
    pub cursor: Option<&'a Value>,
    pub work_dir: &'a Path,
    pub settings: &'a Value,
    pub persist_realtime: bool,
    pub task_ctx: Option<&'a TaskContext>,
    pub stage_id: Option<&'a str>,
    pub cancellation: Option<&'a CancellationToken>,
}

pub(crate) fn locked_engine_from_config(
    config: &WebSyncAccountConfig,
) -> Option<LockedBrowserEngine> {
    let engine = match config.browser_engine? {
        WebBrowserEngine::Chrome => BrowserEngine::Chrome,
        WebBrowserEngine::Edge => BrowserEngine::Edge,
    };
    let stored_path = config.browser_binary_stored_path.as_deref()?.trim();
    if stored_path.is_empty() {
        return None;
    }
    Some(LockedBrowserEngine::new(engine, stored_path.to_string()))
}

pub(crate) fn to_web_browser_engine(engine: BrowserEngine) -> WebBrowserEngine {
    match engine {
        BrowserEngine::Chrome => WebBrowserEngine::Chrome,
        BrowserEngine::Edge => WebBrowserEngine::Edge,
    }
}

pub(crate) fn apply_credentials_updated(
    existing: Option<&AccountCredentialSnapshot>,
    auth_type: AccountAuthType,
    event: &WebPluginCredentialsUpdatedEvent,
) -> AccountCredentialSnapshot {
    let mut snapshot = existing
        .cloned()
        .unwrap_or_else(|| AccountCredentialSnapshot::new(auth_type));
    snapshot.auth_type = auth_type;
    if !event.cookies.is_empty() || snapshot.cookie_jar.is_none() {
        snapshot.cookie_jar = Some(CredentialCookieJar {
            cookies: event.cookies.clone(),
        });
    }
    if let Some(ua) = event
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        snapshot.user_agent = Some(ua.to_string());
    }
    if let Some(extra) = event.extra.as_ref() {
        if !extra.is_null() {
            snapshot.extension = Some(extra.clone());
        }
    }
    snapshot
}

pub(crate) async fn persist_account_identity_if_present(
    service: &AppService,
    account_id: &str,
    identity: &WebPluginIdentityEvent,
) -> AppResult<()> {
    let Some(mut account) = load_account_sqlx(service.pool(), service.tenant_id(), account_id)
        .await
        .map_err(AppError::Store)?
    else {
        return Ok(());
    };
    let mut changed = false;
    if let Some(identifier) = identity
        .account_identifier
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        if account.account_identifier.as_deref() != Some(identifier) {
            account.account_identifier = Some(identifier.to_string());
            changed = true;
        }
    }
    if let Some(display_name) = identity
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        if account.display_name != display_name {
            account.display_name = display_name.to_string();
            changed = true;
        }
    }
    if let Some(avatar_url) = identity
        .avatar_url
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        if account.avatar_url.as_deref() != Some(avatar_url) {
            account.avatar_url = Some(avatar_url.to_string());
            changed = true;
        }
    }
    if let Some(expires_at) = identity
        .expires_at
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        if account.expires_at.as_deref() != Some(expires_at) {
            account.expires_at = Some(expires_at.to_string());
            changed = true;
        }
    }
    if !changed {
        return Ok(());
    }
    account.updated_at = Utc::now().to_rfc3339();
    let mut tx = begin_immediate(service.pool())
        .await
        .map_err(AppError::Store)?;
    update_account_sqlx_tx(&mut tx, service.tenant_id(), &account)
        .await
        .map_err(AppError::Store)?;
    tx.commit().await.map_err(AppError::Db)?;
    Ok(())
}

pub(crate) async fn persist_locked_browser_if_unset(
    service: &AppService,
    account_id: &str,
    engine: BrowserEngine,
    executable: &Path,
) -> AppResult<()> {
    let Some(mut config) =
        load_web_sync_config_sqlx(service.pool(), service.tenant_id(), account_id)
            .await
            .map_err(AppError::Store)?
    else {
        return Ok(());
    };
    if config.browser_engine.is_some()
        && config
            .browser_binary_stored_path
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
    {
        return Ok(());
    }
    config.browser_engine = Some(to_web_browser_engine(engine));
    config.browser_binary_stored_path = Some(normalize_std_path_for_storage(executable)?);
    let mut tx = begin_immediate(service.pool())
        .await
        .map_err(AppError::Store)?;
    update_web_sync_config_sqlx_tx(&mut tx, service.tenant_id(), &config)
        .await
        .map_err(AppError::Store)?;
    tx.commit().await.map_err(AppError::Db)?;
    Ok(())
}

pub(crate) fn build_realtime_event_sink(
    service: &AppService,
    account_id: &str,
    auth_type: AccountAuthType,
    initial_credentials: Option<&AccountCredentialSnapshot>,
    persist_realtime: bool,
    task_ctx: Option<&TaskContext>,
    stage_id: Option<&str>,
) -> WebPluginV2EventSink {
    let service = service.clone();
    let account_id = account_id.to_string();
    let cred_state = Arc::new(AsyncMutex::new(initial_credentials.cloned()));
    let runtime = task_ctx.map(|ctx| ctx.runtime().clone());
    let task_id = task_ctx.map(|ctx| ctx.task_id().to_string());
    let stage_id = stage_id.map(str::to_string);

    Arc::new(move |event: WebPluginV2Event| {
        let service = service.clone();
        let account_id = account_id.clone();
        let cred_state = Arc::clone(&cred_state);
        let runtime = runtime.clone();
        let task_id = task_id.clone();
        let stage_id = stage_id.clone();
        Box::pin(async move {
            match event {
                WebPluginV2Event::Identity(ref identity) if persist_realtime => {
                    persist_account_identity_if_present(&service, &account_id, identity)
                        .await
                        .map_err(|err| {
                            crate::backend::infrastructure::error::InfraError::external(
                                err.to_string(),
                            )
                        })?;
                }
                WebPluginV2Event::CredentialsUpdated(ref creds) if persist_realtime => {
                    let mut guard = cred_state.lock().await;
                    let updated = apply_credentials_updated(guard.as_ref(), auth_type, creds);
                    service
                        .account_credential_store()
                        .write(&account_id, &updated)?;
                    *guard = Some(updated);
                }
                WebPluginV2Event::Progress(ref progress) => {
                    if let (Some(runtime), Some(task_id), Some(stage_id)) =
                        (runtime.as_ref(), task_id.as_deref(), stage_id.as_deref())
                    {
                        let _ = runtime.set_stage_progress(
                            task_id,
                            stage_id,
                            progress.current.unwrap_or(0),
                            progress.total,
                            progress.message.clone(),
                        );
                    }
                }
                _ => {}
            }
            Ok(())
        })
    })
}

pub(crate) async fn run_interactive_plugin_session(
    params: InteractiveSessionParams<'_>,
) -> AppResult<InteractiveSessionOutcome> {
    let takeover_gate = params.service.runtime.web_takeover_gate();
    let _takeover_guard = takeover_gate.lock().await;

    if params.task_ctx.is_some_and(TaskContext::is_cancelled)
        || params
            .cancellation
            .is_some_and(CancellationToken::is_cancelled)
    {
        return Ok(InteractiveSessionOutcome::Cancelled);
    }

    let session = params
        .service
        .browser_runtime()
        .open_interactive(params.account_id, params.target_url, params.locked_engine)
        .await
        .map_err(AppError::from)?;
    if params.task_ctx.is_some_and(TaskContext::is_cancelled)
        || params
            .cancellation
            .is_some_and(CancellationToken::is_cancelled)
    {
        let cancel_now = CancellationToken::new();
        cancel_now.cancel();
        let _ = session.wait_for_close(Some(&cancel_now)).await;
        return Ok(InteractiveSessionOutcome::Cancelled);
    }
    let engine = session.engine();
    let executable = session.executable().to_path_buf();
    let cdp_endpoint = session.cdp_endpoint().to_string();

    if params.persist_realtime {
        persist_locked_browser_if_unset(params.service, params.account_id, engine, &executable)
            .await?;
    }

    let common_dir = params.service.runtime.config().common_runtime_dir();
    let finish_token = CancellationToken::new();
    let plugin_cancel = params
        .cancellation
        .map(CancellationToken::child_token)
        .or_else(|| params.task_ctx.map(|ctx| ctx.cancellation().child_token()))
        .unwrap_or_default();
    let sink = build_realtime_event_sink(
        params.service,
        params.account_id,
        params.auth_type,
        params.credentials,
        params.persist_realtime,
        params.task_ctx,
        params.stage_id,
    );

    let interactive_timeout = params.service.browser_runtime().interactive_timeout();
    let plugin_fut = run_web_plugin_v2(WebPluginV2RunOptions {
        manifest: params.manifest,
        action: params.action,
        mode: WebPluginMode::Interactive,
        account_id: params.account_id,
        site_id: params.site_id,
        target_url: Some(params.target_url),
        cdp_endpoint: Some(&cdp_endpoint),
        credentials: params.credentials,
        cursor: params.cursor,
        work_dir: params.work_dir,
        common_runtime_dir: Some(&common_dir),
        settings: params.settings,
        timeout: Some(interactive_timeout + std::time::Duration::from_secs(30)),
        cancellation: Some(&plugin_cancel),
        event_sink: Some(sink),
    });
    let window_fut = session.wait_for_close(Some(&finish_token));
    tokio::pin!(plugin_fut);
    tokio::pin!(window_fut);

    tokio::select! {
        plugin_result = &mut plugin_fut => {
            finish_token.cancel();
            let _ = window_fut.await;
            match plugin_result {
                Ok(output) => Ok(InteractiveSessionOutcome::Completed {
                    output: Box::new(output),
                    engine,
                    executable,
                }),
                Err(crate::backend::infrastructure::error::InfraError::Cancelled(_)) => {
                    Ok(InteractiveSessionOutcome::Cancelled)
                }
                Err(err) => Err(AppError::Infra(err)),
            }
        }
        window_result = &mut window_fut => {
            plugin_cancel.cancel();
            let _ = plugin_fut.await;
            let outcome = window_result.map_err(AppError::from)?;
            match outcome {
                InteractiveCloseOutcome::Completed => Ok(InteractiveSessionOutcome::Cancelled),
                InteractiveCloseOutcome::UserClosed => Ok(InteractiveSessionOutcome::UserClosed),
                InteractiveCloseOutcome::TimedOut => Ok(InteractiveSessionOutcome::TimedOut),
            }
        }
    }
}

#[cfg(test)]
#[path = "web_takeover_tests.rs"]
mod tests;
