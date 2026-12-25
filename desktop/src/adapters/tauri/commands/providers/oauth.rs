//! Official OAuth isolated login as an ADR-0017 managed task (#418).
//!
//! The command returns immediately with a `TaskView`; the three phases run inside one
//! background pipeline task whose stages are compile-time `stages::*` constants entered through
//! RAII guards, so the task centre shows real progress and no UI thread ever waits on a vendor
//! process. No private `*-task-updated` track is created: the standard pipeline events are the
//! only signal.
//!
//! The engine side of the flow is injected through [`agent_providers::OAuthLoginHost`]:
//! `agent_providers` must never link `agent_engine`, so overlay materialization and the vendor's
//! own authorization handshake live here, in the composition root.
//!
//! Only drivers whose **native authorization entry point is evidenced inside this repository**
//! are launchable (`codex login`, `claude login`, `agy acp --login`). A driver with no such
//! evidence is refused rather than guessed at.

use asset_service::AppService;
use std::{path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use agent_engine::drivers::{
    antigravity::materialize_antigravity_overlay,
    claude::{materialize_claude_overlay, resolve_claude_home},
    codebuddy::home::{materialize_codebuddy_overlay, resolve_codebuddy_home_layout},
    codex::{materialize_codex_shadow_home, resolve_codex_home_layout},
};
use agent_providers::runtime::runtime_binary_candidates;
use agent_providers::{
    DriverKind, OAuthLoginHost, OAuthLoginPlan, OAuthLoginRequest, ProviderInstanceConfig,
    ProviderInstanceId, ProviderService, DEFAULT_CREDENTIAL_TIMEOUT,
};
use async_trait::async_trait;
use tauri::State;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::check::task_view_from_handle;
use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::contracts::*;
use asset_core::tasks::task_view::TaskView;
use asset_core::tasks::{
    stages, task_context::TaskContext, InfraError, PipelineDescriptor, TaskKind, TaskOutput,
    TaskSpec,
};

/// How long the launcher waits for the vendor to print an authorization URL.
const AUTHORIZATION_URL_TIMEOUT: Duration = Duration::from_secs(60);

/// Upper bound on one authorization URL before it is surfaced.
const MAX_AUTHORIZATION_URL_LENGTH: usize = 8_192;

/// Params for `start_official_oauth_login`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OfficialOAuthParams {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    #[serde(default)]
    pub(crate) display_name: Option<String>,
}

/// The native authorization entry point each engine exposes.
///
/// Every entry is established from strings this repository already ships
/// (`codex/home.rs`, `claude/home.rs`, `antigravity/auth_url.rs`); a driver with no such
/// evidence returns `None` and is refused.
fn native_login_arguments(driver: &DriverKind) -> Option<&'static [&'static str]> {
    match driver {
        DriverKind::Codex => Some(&["login"]),
        DriverKind::Claude => Some(&["login"]),
        DriverKind::Antigravity => Some(&["acp", "--login"]),
        _ => None,
    }
}

/// Builds the full launch argument list for one isolated official OAuth flow.
///
/// Antigravity requires `--gemini-dir <overlay>` and `--app-data-dir antigravity-acp` so
/// `agy acp --login` stores its credential file inside the instance overlay rather than the
/// default `antigravity-cli` subdirectory.
fn login_command_arguments(plan: &OAuthLoginPlan) -> Option<Vec<String>> {
    let mut args: Vec<String> = native_login_arguments(&plan.driver)?
        .iter()
        .map(|arg| (*arg).to_string())
        .collect();
    if plan.driver == DriverKind::Antigravity {
        args.push("--gemini-dir".to_string());
        args.push(plan.overlay_dir.to_string_lossy().into_owned());
        args.push("--app-data-dir".to_string());
        args.push("antigravity-acp".to_string());
    }
    Some(args)
}

/// Extracts the first `https://` URL a vendor printed, refusing anything oversized.
fn authorization_url(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let start = trimmed.find("https://")?;
    let candidate: String = trimmed[start..]
        .chars()
        .take_while(|ch| !ch.is_whitespace() && !matches!(ch, '"' | '\'' | '<' | '>'))
        .collect();
    (candidate.len() <= MAX_AUTHORIZATION_URL_LENGTH).then_some(candidate)
}

/// Resolves the executable that owns `driver`'s native authorization flow.
async fn resolve_executable(
    provider: &ProviderService,
    driver: &DriverKind,
) -> Result<PathBuf, String> {
    if let Ok(Some(runtime)) = provider.runtime_for(driver).await {
        if let Some(binary) = runtime.binary_path.as_deref().map(str::trim) {
            if !binary.is_empty() {
                let expanded = provider.anchors().expand(binary);
                if expanded.is_file() {
                    return Ok(expanded);
                }
            }
        }
    }
    for candidate in runtime_binary_candidates(driver) {
        if let Ok(path) = which::which(&candidate) {
            return Ok(path);
        }
    }
    Err(format!(
        "本机找不到 {} 的官方登录入口，请先安装该引擎。",
        driver.as_str()
    ))
}

/// Engine-backed host: real `AuthOverlay` materialization plus the vendor's own login process.
struct EngineOAuthHost {
    host_home: PathBuf,
    provider: Arc<ProviderService>,
}

impl EngineOAuthHost {
    /// Materializes the instance's overlay through the engine driver that owns the layout.
    ///
    /// The engine projects shared entries back to the vendor's own directory; the instance's
    /// credential stays private inside the app-owned overlay.
    fn materialize(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, String> {
        match &config.driver {
            DriverKind::Codex => {
                let layout = resolve_codex_home_layout(config, &self.host_home);
                materialize_codex_shadow_home(&layout).map_err(|error| error.to_string())?;
                Ok(layout.process_home().to_path_buf())
            }
            DriverKind::Claude => {
                let layout = resolve_claude_home(config, &self.host_home)
                    .map_err(|error| error.to_string())?;
                materialize_claude_overlay(&layout).map_err(|error| error.to_string())?;
                Ok(layout.process_home().to_path_buf())
            }
            DriverKind::CodeBuddy => {
                let layout = resolve_codebuddy_home_layout(config, &self.host_home);
                materialize_codebuddy_overlay(&layout).map_err(|error| error.to_string())?;
                Ok(layout.process_config_dir().to_path_buf())
            }
            DriverKind::Antigravity => {
                let native = self
                    .provider
                    .anchors()
                    .expand_opt(config.shared_home_dir.as_ref())
                    .ok_or_else(|| "Antigravity 实例缺少原生目录".to_string())?;
                let overlay = self
                    .provider
                    .anchors()
                    .expand_opt(config.isolated_dir.as_ref())
                    .ok_or_else(|| "Antigravity 实例缺少隔离目录".to_string())?;
                materialize_antigravity_overlay(&native, &overlay)
                    .map_err(|error| error.to_string())?;
                Ok(overlay)
            }
            other => Err(format!(
                "driver '{}' 没有官方 OAuth 隔离登录目录布局",
                other.as_str()
            )),
        }
    }
}

#[async_trait]
impl OAuthLoginHost for EngineOAuthHost {
    fn materialize_overlay(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, String> {
        self.materialize(config)
    }

    /// Spawns the vendor's own authorization flow with **exactly** the sanitized environment.
    ///
    /// `env_clear` is what makes the isolation real: the child cannot inherit a single parent
    /// authentication variable, so it cannot pick up the machine's `NativePrimary` login. The
    /// child then completes its own loopback callback while the control plane watches for the
    /// isolated credential.
    async fn authorize(&self, plan: &OAuthLoginPlan) -> Result<Option<String>, String> {
        let arguments = login_command_arguments(plan).ok_or_else(|| {
            format!(
                "driver '{}' 没有仓库内可证的官方授权入口，本工单不猜测命令",
                plan.driver.as_str()
            )
        })?;
        let program = resolve_executable(&self.provider, &plan.driver).await?;

        let mut command = tokio::process::Command::new(program);
        command
            .args(arguments)
            .current_dir(&plan.overlay_dir)
            .env_clear()
            .envs(plan.environment.clone())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法读取授权子进程输出".to_string())?;
        let stderr = child.stderr.take();

        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let stdout_tx = line_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if stdout_tx.send(line).is_err() {
                    break;
                }
            }
        });
        if let Some(stderr) = stderr {
            let stderr_tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if stderr_tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let deadline = tokio::time::Instant::now() + AUTHORIZATION_URL_TIMEOUT;
        let mut surfaced_url = None;
        while let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) {
            match tokio::time::timeout(remaining, line_rx.recv()).await {
                Ok(Some(line)) => {
                    if let Some(url) = authorization_url(&line) {
                        surfaced_url = Some(url);
                        break;
                    }
                }
                Ok(None) | Err(_) => break,
            }
        }
        drop(line_rx);

        // The vendor completes its own callback; reap the child in the background so a flow
        // that never finishes cannot leak a process.
        tokio::spawn(async move {
            let _ = tokio::time::timeout(DEFAULT_CREDENTIAL_TIMEOUT, child.wait()).await;
            let _ = child.kill().await;
        });
        Ok(surfaced_url)
    }
}

fn oauth_summary(
    instance_id: &ProviderInstanceId,
    authorization_url: Option<&str>,
    outcome: &agent_providers::OAuthLoginOutcome,
) -> serde_json::Value {
    serde_json::json!({
        "instanceId": instance_id.as_str(),
        "authorizationUrl": authorization_url,
        "accountIdentifier": outcome.account_identifier,
        "planLabel": outcome.plan_label,
        "capabilitiesConfirmed": outcome.capabilities_confirmed,
        "credentialPath": outcome.credential_path.to_string_lossy(),
    })
}

/// Starts an official OAuth isolated login as a three-stage ADR-0017 background task.
#[tauri::command]
pub(crate) fn start_official_oauth_login(
    state: State<'_, AppState>,
    params: OfficialOAuthParams,
) -> RuntimeAppResult<TaskView> {
    let instance_id = ProviderInstanceId::parse(params.instance_id.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let driver = DriverKind::parse(params.driver.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);
    let host_home = provider.anchors().home.clone();

    let pipeline = PipelineDescriptor::builder()
        .stage(
            stages::ACCOUNT_OAUTH_ISOLATE,
            "物化隔离目录并剥离父进程认证变量",
        )
        .stage(
            stages::ACCOUNT_OAUTH_AUTHORIZE,
            "引导原厂官方授权并等待隔离凭证落盘",
        )
        .stage(stages::ACCOUNT_OAUTH_PROBE, "零污染探活回填身份与协议能力")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("account_oauth:{}", instance_id)),
    )
    .with_title("官方 OAuth 隔离登录")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx: TaskContext| async move {
        let host = EngineOAuthHost {
            host_home,
            provider: Arc::clone(&provider),
        };
        let request = OAuthLoginRequest {
            instance_id: instance_id.clone(),
            driver,
            display_name: params
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
        };

        let plan = {
            let mut stage = cx.enter_stage(stages::ACCOUNT_OAUTH_ISOLATE);
            stage.progress(0, Some(1), Some("物化隔离目录".to_string()));
            let plan = provider
                .prepare_official_oauth_login(request, &host)
                .await
                .map_err(|error| {
                    let message = error.user_message();
                    stage.record_failure("account_oauth_isolate", message.clone(), false);
                    InfraError::external(message)
                })?;
            stage.progress(1, Some(1), Some("隔离目录就绪".to_string()));
            plan
        };
        if cx.is_cancelled() {
            return Err(InfraError::Cancelled("官方 OAuth 登录已取消".to_string()));
        }

        let (authorization_url, credential_path) = {
            let mut stage = cx.enter_stage(stages::ACCOUNT_OAUTH_AUTHORIZE);
            stage.progress(0, Some(1), Some("启动原厂授权流程".to_string()));
            match provider
                .authorize_official_oauth_login(&plan, &host, DEFAULT_CREDENTIAL_TIMEOUT)
                .await
            {
                Ok(result) => {
                    if let Some(url) = result.0.as_deref() {
                        stage.progress(0, Some(1), Some(format!("请在浏览器完成授权：{url}")));
                    }
                    stage.progress(1, Some(1), Some("隔离凭证已落盘".to_string()));
                    result
                }
                Err(error) => {
                    let message = error.user_message();
                    stage.record_failure("account_oauth_authorize", message.clone(), false);
                    return Err(InfraError::external(message));
                }
            }
        };
        if cx.is_cancelled() {
            return Err(InfraError::Cancelled("官方 OAuth 登录已取消".to_string()));
        }

        let outcome = {
            let mut stage = cx.enter_stage(stages::ACCOUNT_OAUTH_PROBE);
            stage.progress(0, Some(1), Some("零会话探活".to_string()));
            let outcome = provider
                .probe_official_oauth_login(&plan, authorization_url.clone(), credential_path)
                .await
                .map_err(|error| {
                    let message = error.user_message();
                    stage.record_failure("account_oauth_probe", message.clone(), true);
                    InfraError::external(message)
                })?;
            stage.progress(1, Some(1), Some("身份与协议能力已回填".to_string()));
            outcome
        };

        Ok::<_, InfraError>(TaskOutput::with_summary(
            oauth_summary(&instance_id, authorization_url.as_deref(), &outcome),
            "官方 OAuth 隔离登录完成",
        ))
    })?;
    task_view_from_handle(&state, handle)
}

#[cfg(test)]
#[path = "oauth_tests.rs"]
mod tests;
