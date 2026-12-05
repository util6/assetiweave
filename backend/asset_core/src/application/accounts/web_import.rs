use super::dto::{
    SystemBrowserProfileView, WebAccountBrowserImportItemResult, WebAccountBrowserImportResult,
    WebAccountImportItemStatus, WebAccountManualImportResult,
};
use super::params::{
    clean_optional, ManualCredentialFormatKind, WebAccountBrowserImportParams,
    WebAccountManualImportParams,
};
use super::web_import_finalize::{
    build_cookie_snapshot, failed_site_item, is_profile_level_browser_error,
    map_system_engine_to_host, map_web_engine_to_system, recovery_hint_from_details,
    resolve_default_domain, resolve_site_target_domains, sanitize_app_error,
    whoami_failure_to_app_error, ImportedAccountSpec,
};
use super::web_takeover::to_web_browser_engine;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::infrastructure::browser_host::{BrowserEngine, LockedBrowserEngine};
use crate::backend::infrastructure::conversations::web_plugin_v2::sanitize_plugin_error_message;
use crate::backend::infrastructure::error::InfraError;
use crate::backend::infrastructure::manual_credential::{
    parse_manual_credential, ManualCredentialFormat,
};
use crate::backend::infrastructure::system_browser::{BrowserProfileTarget, BrowserReadError};
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, StageStatus, TaskContext, TaskHandle, TaskKind,
    TaskOutcome, TaskOutput, TaskSpec,
};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

enum BrowserSiteImportOutcome {
    Item(Box<WebAccountBrowserImportItemResult>),
    ProfileError(AppError),
}

impl AppService {
    /// 第一步静默枚举本机 Chrome 与 Edge 的可用 Profile 元数据（零密钥/Cookie 访问）。
    pub fn list_system_browser_profiles(&self) -> AppResult<Vec<SystemBrowserProfileView>> {
        let profiles = self
            .system_browser_reader()
            .list_profiles()
            .map_err(AppError::from)?;
        Ok(profiles
            .into_iter()
            .map(|profile| SystemBrowserProfileView {
                browser_engine: to_web_browser_engine(map_system_engine_to_host(profile.engine)),
                profile_id: profile.profile_id,
                profile_name: profile.profile_name,
                account_email: profile.account_email,
                avatar_hint: profile.avatar_hint,
                is_default_browser: profile.is_default_browser,
                is_last_used: profile.is_last_used,
            })
            .collect())
    }

    /// 以后台流水线任务形式从选定 Chrome / Edge Profile 批量或单站导入网页账号（ADR-0017）。
    pub fn start_web_account_browser_import_task(
        &self,
        params: WebAccountBrowserImportParams,
    ) -> AppResult<TaskHandle<WebAccountBrowserImportResult>> {
        self.spawn_browser_import_pipeline(params, None)
    }

    /// 第二步显式导入：从选定 Chrome / Edge Profile 定向读取目标站点 Cookie，经 `whoami`
    /// 实测校验后去重合并入库并转入隔离 Profile 托管。多站点批量自动走 ADR-0017 流水线。
    pub async fn import_web_account_from_browser_profile(
        &self,
        params: WebAccountBrowserImportParams,
    ) -> AppResult<WebAccountBrowserImportResult> {
        let (target, site_ids) = validate_browser_import_params(&params)?;
        if site_ids.len() == 1 {
            return self
                .execute_browser_profile_import(&target, &site_ids, params.keep_alive_enabled, None)
                .await;
        }

        let error_slot: Arc<Mutex<Option<AppError>>> = Arc::new(Mutex::new(None));
        let handle = self.spawn_browser_import_pipeline(params, Some(Arc::clone(&error_slot)))?;
        let task_id = handle.task_id().to_string();
        let snapshot = handle
            .wait_until_finished(self.runtime.task_runtime())
            .await
            .ok_or_else(|| AppError::External("browser import task disappeared".to_string()))?;

        if let Ok(mut guard) = error_slot.lock() {
            if let Some(err) = guard.take() {
                return Err(err);
            }
        }
        if let Some(result_val) = snapshot.result {
            if let Ok(mut parsed) =
                serde_json::from_value::<WebAccountBrowserImportResult>(result_val)
            {
                parsed.task_id = Some(task_id);
                return Ok(parsed);
            }
        }
        if let Some(err_view) = snapshot.error {
            return Err(AppError::from(err_view));
        }
        Err(AppError::External(
            "browser import task finished without result".to_string(),
        ))
    }

    /// 手动粘贴 cURL / Cookie Header / JSON 导入网页账号：纯文本解析、`whoami` 校验后
    /// 走与浏览器导入完全一致的去重合并与隔离托管管道，失败绝不写入脏账号。
    pub async fn import_web_account_from_manual_input(
        &self,
        params: WebAccountManualImportParams,
    ) -> AppResult<WebAccountManualImportResult> {
        let site_id = params.site_id.trim().to_string();
        if site_id.is_empty() {
            return Err(AppError::Validation(
                "site_id must not be empty".to_string(),
            ));
        }
        let manifest = self
            .resolve_web_plugin_for_site(&site_id, None)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!("v2 web plugin not configured for site: {site_id}"))
            })?;

        let default_domain = resolve_default_domain(&manifest).unwrap_or_default();
        let requested_format = params.format.map(to_infra_manual_format);
        let parsed = parse_manual_credential(&params.input, requested_format, &default_domain)
            .map_err(AppError::from)?;

        let detected_format = from_infra_manual_format(parsed.format());
        let user_agent = parsed.user_agent().map(str::to_string);
        let cookies = parsed.into_cookies();
        let initial_creds = build_cookie_snapshot(&cookies, user_agent.as_deref());

        let (outcome, headless_browser) = self
            .execute_whoami_probe(
                &manifest,
                &site_id,
                None,
                &initial_creds,
                manifest.site_url.as_deref(),
                None,
                None,
            )
            .await
            .map_err(|err| sanitize_app_error(err, Some(&initial_creds)))?;

        if !outcome.verified {
            return Err(whoami_failure_to_app_error(&outcome, Some(&initial_creds)));
        }

        let final_creds = outcome
            .credentials
            .clone()
            .unwrap_or_else(|| initial_creds.clone());
        let (preferred_engine, preferred_executable) = match headless_browser {
            Some((engine, path)) => (Some(engine), Some(path)),
            None => (None, None),
        };
        let fallback_name = clean_optional(params.display_name);
        let (account, created) = self
            .finalize_imported_web_account(ImportedAccountSpec {
                site_id: &site_id,
                outcome: &outcome,
                credentials: final_creds,
                preferred_engine,
                preferred_executable: preferred_executable.as_deref(),
                fallback_display_name: fallback_name.as_deref(),
                keep_alive_enabled: params.keep_alive_enabled,
            })
            .await?;

        Ok(WebAccountManualImportResult {
            account,
            created,
            format: detected_format,
        })
    }

    fn spawn_browser_import_pipeline(
        &self,
        params: WebAccountBrowserImportParams,
        error_slot: Option<Arc<Mutex<Option<AppError>>>>,
    ) -> AppResult<TaskHandle<WebAccountBrowserImportResult>> {
        let (target, site_ids) = validate_browser_import_params(&params)?;
        let dedup_key = Some(format!(
            "web-import:{}:{}",
            params.browser_engine.as_str(),
            target.profile_id()
        ));
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::DISCOVER, "读取浏览器站点凭据")
            .stage(stages::AUTH_VERIFY, "校验站点账号身份")
            .stage(stages::PERSIST_CREDENTIALS, "写入账号与隔离托管")
            .stage(stages::FINALIZE, "完成账号导入")
            .build();
        let spec = TaskSpec::global(TaskKind::WebAccountImport, dedup_key)
            .with_tenant_id(self.tenant_id())
            .with_title(format!(
                "从 {} ({}) 导入网页账号",
                target.engine().display_name(),
                target.profile_id()
            ))
            .with_conflict_policy(ConflictPolicy::Reject)
            .with_pipeline(pipeline);

        let service = self.clone();
        let keep_alive_enabled = params.keep_alive_enabled;
        self.spawn_pipeline_task(spec, move |ctx| async move {
            let result = service
                .execute_browser_profile_import(&target, &site_ids, keep_alive_enabled, Some(&ctx))
                .await;
            match result {
                Ok(mut import_result) => {
                    import_result.task_id = Some(ctx.task_id().to_string());
                    let summary = format!(
                        "导入完成：新建 {}，更新 {}，失败 {}",
                        import_result.created_count,
                        import_result.merged_count,
                        import_result.failed_count
                    );
                    if import_result.failed_count > 0
                        && (import_result.created_count + import_result.merged_count) > 0
                    {
                        ctx.set_outcome(TaskOutcome::PartialSuccess, Some(summary.clone()), None);
                    }
                    Ok(TaskOutput::with_summary(import_result, summary))
                }
                Err(err) => {
                    let sanitized = sanitize_plugin_error_message(&err.to_string());
                    let infra_err = match &err {
                        AppError::Cancelled(_) => InfraError::Cancelled(sanitized),
                        AppError::Validation(_) => InfraError::Validation(sanitized),
                        AppError::NotFound(_) => InfraError::NotFound(sanitized),
                        AppError::Conflict(_) => InfraError::Conflict(sanitized),
                        AppError::Domain { .. } => InfraError::Domain(err.view()),
                        _ => InfraError::external(sanitized),
                    };
                    if let Some(slot) = error_slot {
                        if let Ok(mut guard) = slot.lock() {
                            *guard = Some(err);
                        }
                    }
                    Err(infra_err)
                }
            }
        })
    }

    async fn execute_browser_profile_import(
        &self,
        target: &BrowserProfileTarget,
        site_ids: &[String],
        keep_alive_enabled: bool,
        task_ctx: Option<&TaskContext>,
    ) -> AppResult<WebAccountBrowserImportResult> {
        let host_engine = map_system_engine_to_host(target.engine());
        let installed = self
            .browser_runtime()
            .resolve_installation_for_engine(host_engine)
            .await
            .ok()
            .flatten();
        let locked_for_probe = installed
            .as_ref()
            .map(|inst| LockedBrowserEngine::new(host_engine, inst.stored_path.clone()));
        let preferred_executable = installed.as_ref().map(|inst| inst.executable.as_path());

        let total = site_ids.len() as u64;
        let mut items = Vec::with_capacity(site_ids.len());
        let mut created_count = 0usize;
        let mut merged_count = 0usize;
        let mut failed_count = 0usize;

        let mut discover_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::DISCOVER));
        let mut auth_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::AUTH_VERIFY));
        let mut persist_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::PERSIST_CREDENTIALS));

        for (index, site_id) in site_ids.iter().enumerate() {
            if let Some(ctx) = task_ctx {
                if ctx.is_cancelled() {
                    return Err(AppError::Cancelled(
                        "web account browser import cancelled".to_string(),
                    ));
                }
            }
            let step_num = (index + 1) as u64;
            if let Some(guard) = discover_guard.as_ref() {
                guard.set_progress(step_num, Some(total), Some(format!("处理站点 {site_id}")));
            }
            if let Some(guard) = auth_guard.as_ref() {
                guard.record_step(
                    "import_site",
                    Some(format!("校验并导入 {site_id}")),
                    Some(step_num),
                    Some(total),
                );
            }

            let site_outcome = self
                .import_single_site_from_browser(
                    target,
                    site_id,
                    host_engine,
                    preferred_executable,
                    locked_for_probe.as_ref(),
                    keep_alive_enabled,
                    task_ctx,
                )
                .await;

            match site_outcome {
                BrowserSiteImportOutcome::Item(item) => {
                    let item = *item;
                    match item.status {
                        WebAccountImportItemStatus::Created => created_count += 1,
                        WebAccountImportItemStatus::Merged => merged_count += 1,
                        WebAccountImportItemStatus::Failed => {
                            failed_count += 1;
                            if let Some(guard) = auth_guard.as_mut() {
                                guard.record_failure(
                                    item.error_code
                                        .clone()
                                        .unwrap_or_else(|| "import_failed".to_string()),
                                    item.error_message
                                        .clone()
                                        .unwrap_or_else(|| "site import failed".to_string()),
                                    item.retryable,
                                );
                            }
                        }
                    }
                    items.push(item);
                }
                BrowserSiteImportOutcome::ProfileError(err) => {
                    if created_count + merged_count == 0 {
                        if let Some(guard) = discover_guard.as_mut() {
                            guard.fail(err.code(), err.to_string(), err.retryable());
                        }
                        return Err(err);
                    }
                    let view = err.view();
                    let recovery_hint = recovery_hint_from_details(view.details.as_deref());
                    for remaining_site in &site_ids[index..] {
                        failed_count += 1;
                        if let Some(guard) = auth_guard.as_mut() {
                            guard.record_failure(&view.code, &view.message, view.retryable);
                        }
                        items.push(failed_site_item(
                            remaining_site,
                            &view.code,
                            &view.message,
                            recovery_hint.clone(),
                            view.retryable,
                        ));
                    }
                    break;
                }
            }
        }

        if failed_count > 0 && (created_count + merged_count) > 0 {
            if let Some(guard) = auth_guard.as_mut() {
                guard.finish_with_status(StageStatus::PartialSuccess);
            }
        }
        drop(persist_guard.take());
        drop(auth_guard.take());
        drop(discover_guard.take());
        let _finalize_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::FINALIZE));

        Ok(WebAccountBrowserImportResult {
            browser_engine: to_web_browser_engine(host_engine),
            profile_id: target.profile_id().to_string(),
            items,
            created_count,
            merged_count,
            failed_count,
            task_id: task_ctx.map(|ctx| ctx.task_id().to_string()),
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn import_single_site_from_browser(
        &self,
        target: &BrowserProfileTarget,
        site_id: &str,
        host_engine: BrowserEngine,
        preferred_executable: Option<&Path>,
        locked_for_probe: Option<&LockedBrowserEngine>,
        keep_alive_enabled: bool,
        task_ctx: Option<&TaskContext>,
    ) -> BrowserSiteImportOutcome {
        let manifest = match self.resolve_web_plugin_for_site(site_id, None).await {
            Ok(Some(manifest)) => manifest,
            Ok(None) => {
                return BrowserSiteImportOutcome::Item(Box::new(failed_site_item(
                    site_id,
                    "not_found",
                    format!("v2 web plugin not configured for site: {site_id}"),
                    None,
                    false,
                )));
            }
            Err(err) => return item_from_app_error(site_id, err),
        };

        let target_domains = resolve_site_target_domains(&manifest);
        if target_domains.is_empty() {
            let err = BrowserReadError::NoTargetDomains;
            return BrowserSiteImportOutcome::Item(Box::new(failed_site_item(
                site_id,
                err.code(),
                err.to_string(),
                err.recovery_hint().map(str::to_string),
                err.retryable(),
            )));
        }

        let snapshot = match self
            .system_browser_reader()
            .read_profile_cookies(target, &target_domains)
        {
            Ok(snapshot) => snapshot,
            Err(err) => {
                if is_profile_level_browser_error(&err) {
                    return BrowserSiteImportOutcome::ProfileError(AppError::from(err));
                }
                return BrowserSiteImportOutcome::Item(Box::new(failed_site_item(
                    site_id,
                    err.code(),
                    err.to_string(),
                    err.recovery_hint().map(str::to_string),
                    err.retryable(),
                )));
            }
        };

        let initial_creds = build_cookie_snapshot(&snapshot.cookies, None);
        let probe_res = self
            .execute_whoami_probe(
                &manifest,
                site_id,
                locked_for_probe,
                &initial_creds,
                manifest.site_url.as_deref(),
                task_ctx,
                task_ctx.map(|_| stages::AUTH_VERIFY),
            )
            .await;

        let (outcome, headless_browser) = match probe_res {
            Ok(res) => res,
            Err(AppError::Cancelled(msg)) => {
                return BrowserSiteImportOutcome::ProfileError(AppError::Cancelled(msg));
            }
            Err(err) => {
                return item_from_app_error(site_id, sanitize_app_error(err, Some(&initial_creds)));
            }
        };

        if !outcome.verified {
            let err = whoami_failure_to_app_error(&outcome, Some(&initial_creds));
            return item_from_app_error(site_id, err);
        }

        let final_creds = outcome
            .credentials
            .clone()
            .unwrap_or_else(|| initial_creds.clone());
        let headless_exec = headless_browser.as_ref().map(|(_, path)| path.as_path());
        let executable = preferred_executable.or(headless_exec);

        match self
            .finalize_imported_web_account(ImportedAccountSpec {
                site_id,
                outcome: &outcome,
                credentials: final_creds,
                preferred_engine: Some(host_engine),
                preferred_executable: executable,
                fallback_display_name: Some(target.profile_id()),
                keep_alive_enabled,
            })
            .await
        {
            Ok((account, created)) => {
                BrowserSiteImportOutcome::Item(Box::new(WebAccountBrowserImportItemResult {
                    site_id: site_id.to_string(),
                    status: if created {
                        WebAccountImportItemStatus::Created
                    } else {
                        WebAccountImportItemStatus::Merged
                    },
                    account: Some(account),
                    error_code: None,
                    error_message: None,
                    recovery_hint: None,
                    retryable: false,
                }))
            }
            Err(err) => item_from_app_error(site_id, sanitize_app_error(err, Some(&initial_creds))),
        }
    }
}

fn validate_browser_import_params(
    params: &WebAccountBrowserImportParams,
) -> AppResult<(BrowserProfileTarget, Vec<String>)> {
    let system_engine = map_web_engine_to_system(params.browser_engine);
    let target = BrowserProfileTarget::new(system_engine, params.profile_id.trim())
        .map_err(AppError::from)?;
    let site_ids = normalize_site_ids(params)?;
    Ok((target, site_ids))
}

fn normalize_site_ids(params: &WebAccountBrowserImportParams) -> AppResult<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for raw in params
        .site_ids
        .iter()
        .chain(params.site_id.iter())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if seen.insert(raw.to_string()) {
            ordered.push(raw.to_string());
        }
    }
    if ordered.is_empty() {
        return Err(AppError::Validation(
            "at least one site_id is required".to_string(),
        ));
    }
    Ok(ordered)
}

fn to_infra_manual_format(format: ManualCredentialFormatKind) -> ManualCredentialFormat {
    match format {
        ManualCredentialFormatKind::Curl => ManualCredentialFormat::Curl,
        ManualCredentialFormatKind::CookieHeader => ManualCredentialFormat::CookieHeader,
        ManualCredentialFormatKind::Json => ManualCredentialFormat::Json,
    }
}

fn from_infra_manual_format(format: ManualCredentialFormat) -> ManualCredentialFormatKind {
    match format {
        ManualCredentialFormat::Curl => ManualCredentialFormatKind::Curl,
        ManualCredentialFormat::CookieHeader => ManualCredentialFormatKind::CookieHeader,
        ManualCredentialFormat::Json => ManualCredentialFormatKind::Json,
    }
}

fn item_from_app_error(site_id: &str, err: AppError) -> BrowserSiteImportOutcome {
    let view = err.view();
    let recovery_hint = recovery_hint_from_details(view.details.as_deref());
    BrowserSiteImportOutcome::Item(Box::new(failed_site_item(
        site_id,
        view.code,
        view.message,
        recovery_hint,
        view.retryable,
    )))
}

#[cfg(test)]
#[path = "web_import_tests.rs"]
mod tests;
