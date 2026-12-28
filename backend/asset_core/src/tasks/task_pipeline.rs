use super::task_activity::WorkerTracker;
use super::tasks::{
    StageStatus, TaskActivity, TaskFailure, TaskKind, TaskMetric, TaskRuntime, TaskSkippedGroup,
    TaskStage,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
pub const STAGE_TIMEOUT_ERROR_CODE: &str = "stage_timeout";

pub mod stages {
    pub const DISCOVER: &str = "discover";
    pub const SCAN_FILES: &str = "scan_files";
    pub const PERSIST_INDEX: &str = "persist_index";
    pub const VERIFY: &str = "verify";
    pub const FINALIZE: &str = "finalize";
    pub const PREPARE: &str = "prepare";
    pub const PRUNE: &str = "prune";
    pub const VACUUM: &str = "vacuum";
    pub const SESSION_FACTS: &str = "session_facts";
    pub const RECENT_SNAPSHOT: &str = "recent_snapshot";
    pub const GLOBAL_CONSOLIDATION: &str = "global_consolidation";
    pub const MARKDOWN_PROJECTION: &str = "markdown_projection";
    pub const MEMORY_COGNITION_PREPARE: &str = "memory.cognition.prepare";
    pub const MEMORY_COGNITION_EXPLORE: &str = "memory.cognition.explore";
    pub const MEMORY_COGNITION_COMMIT: &str = "memory.cognition.commit";
    pub const AGENT_DOWNLOAD: &str = "download";
    pub const AGENT_INSTALL: &str = "install";
    pub const AGENT_VERIFY: &str = "verify";
    pub const AGENT_CLEANUP: &str = "cleanup";

    // 插件（conversation.adapter 市场）安装/升级写路径 (#340)
    //
    // 统一复用 `plugin_manager::ArtifactInstaller` 的下载/校验/解压/原子替换，
    // 因此阶段划分停在业务边界：取制品 → 落库激活 → 复核 → 清理暂存。
    pub const PLUGIN_DOWNLOAD: &str = "plugin_download";
    pub const PLUGIN_VERIFY: &str = "plugin_verify";
    pub const PLUGIN_CLEANUP: &str = "plugin_cleanup";

    // 模型价格同步 (ModelPricingSync)
    pub const FETCH_PRICING: &str = "fetch_pricing";
    pub const PERSIST_CATALOG: &str = "persist_catalog";

    // 会话同步收尾的按需查价 (ConversationSync)
    pub const PRICE_USAGE_MODELS: &str = "price_usage_models";

    // 本地网页桥接伴侣同步 (#410)
    //
    // 两阶段编译期常量：先把任务下发给在线伴侣扩展（无在线伴侣时该阶段直接
    // Skipped 并返回 `companion_offline`），再等待伴侣经 `/v1/ext/ingest`
    // 回传并完成入库。
    pub const COMPANION_DISPATCH: &str = "companion_dispatch";
    pub const COMPANION_COLLECT: &str = "companion_collect";

    // ACP Provider 运行时主动探活 (#379)
    //
    // 两阶段编译期常量：先握手连接（被动探活，建立可用性/鉴权态），
    // 再主动刷新动态模型与用量。宿主侧 `check_provider_runtime` 据此
    // 构造 `PipelineDescriptor` 并桥接 `cx.progress()` → `ProgressCallback`。
    pub const PROVIDER_PROBE_CONNECT: &str = "provider_probe_connect";
    pub const PROVIDER_PROBE_MODELS: &str = "provider_probe_models";

    // 指定账号与模型手动实测验证 (#427)
    //
    // 两阶段编译期常量：先准备隔离会话上下文与能力约束（非临时会话提醒校验），
    // 再发起最小 OneShot 回合验证（严格禁止工具调用与审批放行并自动清理会话）。
    pub const PROVIDER_MODEL_VERIFY_PREPARE: &str = "provider.model.verify.prepare";
    pub const PROVIDER_MODEL_VERIFY_EXECUTE: &str = "provider.model.verify.execute";

    // ACP 市场刷新与受管运行时生命周期 (#380)
    pub const PROVIDER_MARKET_FETCH: &str = "provider_market_fetch";
    pub const PROVIDER_MARKET_SYNTHESIZE: &str = "provider_market_synthesize";
    pub const PROVIDER_RUNTIME_FETCH: &str = "provider_runtime_fetch";
    pub const PROVIDER_RUNTIME_INSTALL: &str = "provider_runtime_install";
    pub const PROVIDER_RUNTIME_VERIFY: &str = "provider_runtime_verify";
    pub const PROVIDER_RUNTIME_PREFLIGHT: &str = "provider_runtime_preflight";
    pub const PROVIDER_RUNTIME_REMOVE: &str = "provider_runtime_remove";

    // 统一图标中心同步与离线缓存 (#392, #393)
    pub const ICON_REGISTRY_FETCH: &str = "icon_registry_fetch";
    pub const ICON_REGISTRY_PERSIST: &str = "icon_registry_persist";

    // 账号配额与余额感知 (#419)
    //
    // 两阶段编译期常量：先由控制面裁决哪些账号允许自动刷新（`ManualOnly` 账号恒定
    // 跳过，上游调用次数严格为 0），再对放行账号执行单次拉取并落库。显式手动刷新
    // 复用同一对阶段，只是裁决结果不同。
    pub const ACCOUNT_QUOTA_PLAN: &str = "account_quota_plan";
    pub const ACCOUNT_QUOTA_FETCH: &str = "account_quota_fetch";

    // 官方 OAuth 隔离登录引导 (#418)
    //
    // 三阶段编译期常量：先物化目标实例的 AuthOverlay / IsolatedData 隔离目录并剥离父进程
    // 认证变量（绝不在此阶段启动任何子进程），再引导原厂官方授权并等待隔离凭证落盘，
    // 最后跑零污染两阶段探活把身份与协议能力真相写回控制面缓存。
    pub const ACCOUNT_OAUTH_ISOLATE: &str = "account_oauth_isolate";
    pub const ACCOUNT_OAUTH_AUTHORIZE: &str = "account_oauth_authorize";
    pub const ACCOUNT_OAUTH_PROBE: &str = "account_oauth_probe";

    // 外部账号导入后的后台轻量握手探活 (#418)
    //
    // 两阶段编译期常量：先被动探活（绝不允许开启任何会话），再跑零会话 `initialize`
    // 握手把身份与协议能力真相写回控制面缓存。
    pub const ACCOUNT_IMPORT_PROBE_PASSIVE: &str = "account_import_probe_passive";
    pub const ACCOUNT_IMPORT_PROBE_HANDSHAKE: &str = "account_import_probe_handshake";

    // Skill 批量挂载、旧软链迁移与换机恢复流水线 (#480 / ADR-0017)
    pub const SKILL_MOUNT_PREFLIGHT: &str = "preflight";
    pub const SKILL_MOUNT_APPLY: &str = "apply";
    pub const SKILL_MOUNT_VERIFY: &str = "verify";

    // 跨设备本地会话库无冲突 ATTACH DATABASE 合并 (#493 / ADR-0017)
    pub const CONVERSATION_MERGE_PREFLIGHT: &str = "conversation_merge_preflight";
    pub const CONVERSATION_MERGE_APPLY: &str = "conversation_merge_apply";
    pub const CONVERSATION_MERGE_INDEX: &str = "conversation_merge_index";

    // Prompt Skill 历史全量回扫流水线 (#534 / #536 / ADR-0017)
    pub const CONVERSATION_SKILL_BACKFILL_RESYNC: &str = "conversation_skill_backfill_resync";
    pub const CONVERSATION_SKILL_BACKFILL_REPROJECT: &str = "conversation_skill_backfill_reproject";

    // 卡片翻译流水线 (ADR-0031 T05)
    pub const TRANSLATION_PREPARE: &str = "translation_prepare";
    pub const TRANSLATION_DISPATCH: &str = "translation_dispatch";
    pub const TRANSLATION_COMMIT: &str = "translation_commit";
}

/// 开放任务分类。
///
/// 既可以承接系统内置的 `TaskKind` 命名空间，也可以承接第三方或动态扩展的自由命名空间。
/// 例如：`conversation/sync`、`system/backup`、`custom/my_flow`。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskCategory(pub String);

impl TaskCategory {
    pub fn new(category: impl Into<String>) -> Self {
        Self(category.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for TaskCategory {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for TaskCategory {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<TaskKind> for TaskCategory {
    fn from(kind: TaskKind) -> Self {
        Self(kind.default_category_string().to_string())
    }
}

impl std::fmt::Display for TaskCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 流水线阶段描述符。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageDescriptor {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub user_visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

fn default_true() -> bool {
    true
}

impl StageDescriptor {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            user_visible: true,
            timeout_ms: None,
        }
    }

    pub fn with_user_visible(mut self, user_visible: bool) -> Self {
        self.user_visible = user_visible;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout_ms = Some(timeout.as_millis().max(1) as u64);
        self
    }
}

/// 声明式流水线骨架描述符。
///
/// 任务提交时提供该骨架，TaskRuntime 将在任务初始化阶段预置全量 stages（状态为 Pending），
/// 确保前端/CLI 一次性感知完整执行计划，杜绝运行时突兀跳出新阶段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineDescriptor {
    pub stages: Vec<StageDescriptor>,
}

impl PipelineDescriptor {
    pub fn new(stages: impl IntoIterator<Item = StageDescriptor>) -> Self {
        Self {
            stages: stages.into_iter().collect(),
        }
    }

    pub fn builder() -> PipelineDescriptorBuilder {
        PipelineDescriptorBuilder::default()
    }

    pub fn to_stage_timeouts(&self) -> HashMap<String, Duration> {
        self.stages
            .iter()
            .filter_map(|desc| {
                desc.timeout_ms
                    .filter(|ms| *ms > 0)
                    .map(|ms| (desc.id.clone(), Duration::from_millis(ms)))
            })
            .collect()
    }

    /// 将描述符转换为初始 TaskStage 列表（全部预置为 Pending）。
    pub fn to_initial_stages(&self) -> Vec<TaskStage> {
        self.stages
            .iter()
            .map(|desc| TaskStage {
                id: desc.id.clone(),
                name: desc.name.clone(),
                status: StageStatus::Pending,
                started_at: None,
                finished_at: None,
                duration_ms: None,
                progress: None,
                current_activities: Vec::new(),
                metrics: Vec::new(),
                failures: Vec::new(),
                skipped: Vec::new(),
                agent_session_ref: None,
                steps: Vec::new(),
                metadata: None,
            })
            .collect()
    }
}

/// 流水线描述符构建器。
#[derive(Debug, Default)]
pub struct PipelineDescriptorBuilder {
    stages: Vec<StageDescriptor>,
}

impl PipelineDescriptorBuilder {
    pub fn stage(mut self, id: impl Into<String>, name: impl Into<String>) -> Self {
        self.stages.push(StageDescriptor::new(id, name));
        self
    }

    pub fn stage_with_visibility(
        mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        user_visible: bool,
    ) -> Self {
        self.stages
            .push(StageDescriptor::new(id, name).with_user_visible(user_visible));
        self
    }

    /// 为最近添加的阶段附加软超时配置。
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        if let Some(last) = self.stages.pop() {
            self.stages.push(last.with_timeout(timeout));
        }
        self
    }

    pub fn build(self) -> PipelineDescriptor {
        PipelineDescriptor {
            stages: self.stages,
        }
    }
}

/// 作用域阶段哨兵 (RAII StageGuard)
///
/// 生命周期与流水线阶段严格绑定：
/// 1. 构造/enter 时自动将阶段标记为 `Running` 并记录开始时间；
/// 2. 离开作用域 (Drop) 时：
///    - 若发生 Panic 展开，自动闭环为 `Failed` 并记录 `stage_panic` 失败凭证；
///    - 若收到取消信号，自动闭环为 `Canceled`；
///    - 若内部已收集失败项或显式标记失败，自动闭环为 `Failed`；
///    - 若正常结束且未指定终态，自动以 `Succeeded` 终结，并自动计算耗时；
///    - 杜绝传统异步任务中因 `?` 早期返回或漏调 finish 导致的阶段永久挂起。
pub struct StageGuard {
    task_id: String,
    stage_id: String,
    runtime: TaskRuntime,
    task_cancellation: CancellationToken,
    stage_cancellation: CancellationToken,
    timed_out: Arc<AtomicBool>,
    watchdog_abort: Option<tokio::task::AbortHandle>,
    status: Option<StageStatus>,
    metrics: Vec<TaskMetric>,
    failures: Vec<TaskFailure>,
    skipped: Vec<TaskSkippedGroup>,
    completed: bool,
}

impl StageGuard {
    pub fn enter(
        task_id: impl Into<String>,
        stage_id: impl Into<String>,
        runtime: TaskRuntime,
        cancellation: CancellationToken,
    ) -> Self {
        let task_id = task_id.into();
        let stage_id = stage_id.into();
        let configured_timeout = runtime.stage_timeout(&task_id, &stage_id);
        let _ = runtime.update_stage_status(&task_id, &stage_id, StageStatus::Running);
        let stage_cancellation = cancellation.child_token();
        let mut guard = Self {
            task_id,
            stage_id,
            runtime,
            task_cancellation: cancellation,
            stage_cancellation,
            timed_out: Arc::new(AtomicBool::new(false)),
            watchdog_abort: None,
            status: None,
            metrics: Vec::new(),
            failures: Vec::new(),
            skipped: Vec::new(),
            completed: false,
        };
        if let Some(timeout) = configured_timeout {
            guard.arm_watchdog(timeout);
        }
        guard
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.arm_watchdog(timeout);
        self
    }

    fn arm_watchdog(&mut self, timeout: Duration) {
        if let Some(abort) = self.watchdog_abort.take() {
            abort.abort();
        }
        let handle_opt = self
            .runtime
            .runtime_handle()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let Some(handle) = handle_opt else {
            return;
        };
        let task_cancel = self.task_cancellation.clone();
        let stage_cancel = self.stage_cancellation.clone();
        let timed_out = self.timed_out.clone();
        let join = handle.spawn(async move {
            tokio::select! {
                _ = task_cancel.cancelled() => {}
                _ = tokio::time::sleep(timeout) => {
                    timed_out.store(true, Ordering::Release);
                    stage_cancel.cancel();
                }
            }
        });
        self.watchdog_abort = Some(join.abort_handle());
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub fn stage_id(&self) -> &str {
        &self.stage_id
    }

    pub fn is_cancelled(&self) -> bool {
        self.task_cancellation.is_cancelled()
    }

    pub fn is_timed_out(&self) -> bool {
        self.timed_out.load(Ordering::Acquire) && !self.task_cancellation.is_cancelled()
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.stage_cancellation
    }

    pub fn record_metric(&mut self, code: impl Into<String>, value: u64) {
        let code = code.into();
        if let Some(existing) = self.metrics.iter_mut().find(|m| m.code == code) {
            existing.value += value;
        } else {
            self.metrics.push(TaskMetric { code, value });
        }
    }

    pub fn record_failure(
        &mut self,
        code: impl Into<String>,
        message: impl Into<String>,
        retryable: bool,
    ) {
        self.failures.push(TaskFailure {
            code: code.into(),
            message: message.into(),
            stage: self.stage_id.clone(),
            identity: None,
            retryable,
            path: None,
            timestamp: Utc::now().to_rfc3339(),
        });
    }

    pub fn record_skipped(&mut self, reason_code: impl Into<String>, sample: impl Into<String>) {
        let reason_code = reason_code.into();
        let sample = sample.into();
        if let Some(group) = self
            .skipped
            .iter_mut()
            .find(|g| g.reason_code == reason_code)
        {
            group.count += 1;
            if group.samples.len() < 5 {
                group.samples.push(sample);
            }
        } else {
            self.skipped.push(TaskSkippedGroup {
                reason_code,
                count: 1,
                samples: vec![sample],
            });
        }
    }

    pub fn worker(&self, worker_id: impl Into<String>) -> WorkerTracker {
        WorkerTracker::new(
            self.task_id.clone(),
            self.stage_id.clone(),
            worker_id,
            self.runtime.clone(),
        )
    }

    pub fn progress(&self, current: u64, total: Option<u64>, note: Option<String>) {
        self.set_progress(current, total, note);
    }

    pub fn record_step(
        &self,
        operation: impl Into<String>,
        detail: Option<String>,
        current: Option<u64>,
        total: Option<u64>,
    ) {
        let _ = self.runtime.record_stage_step(
            &self.task_id,
            &self.stage_id,
            operation,
            detail,
            current,
            total,
        );
    }

    pub fn activity(
        &self,
        worker_id: impl Into<String>,
        operation: impl Into<String>,
        display_path: Option<String>,
    ) {
        let activity = TaskActivity {
            stage_id: self.stage_id.clone(),
            worker_id: worker_id.into(),
            operation: operation.into(),
            path: None,
            display_path,
            started_at: Utc::now().to_rfc3339(),
            current: None,
            total: None,
        };
        let _ = self.runtime.record_activity(&self.task_id, activity);
    }

    pub fn remove_activity(&self, worker_id: &str) {
        let _ = self
            .runtime
            .remove_activity(&self.task_id, &self.stage_id, worker_id);
    }

    pub fn record_skipped_group(
        &mut self,
        reason_code: impl Into<String>,
        samples: impl IntoIterator<Item = impl Into<String>>,
    ) {
        let reason_code = reason_code.into();
        let samples: Vec<String> = samples.into_iter().map(Into::into).collect();
        let count = samples.len() as u64;
        if let Some(group) = self
            .skipped
            .iter_mut()
            .find(|g| g.reason_code == reason_code)
        {
            group.count += count;
            for sample in samples {
                if group.samples.len() < 5 {
                    group.samples.push(sample);
                }
            }
        } else {
            let mut stored_samples = samples;
            stored_samples.truncate(5);
            self.skipped.push(TaskSkippedGroup {
                reason_code,
                count,
                samples: stored_samples,
            });
        }
    }

    pub fn set_progress(&self, current: u64, total: Option<u64>, note: Option<String>) {
        let _ =
            self.runtime
                .set_stage_progress(&self.task_id, &self.stage_id, current, total, note);
    }

    pub fn set_agent_session_ref(&self, session_ref: Option<agent_contracts::AgentSessionRef>) {
        let _ =
            self.runtime
                .set_stage_agent_session_ref(&self.task_id, &self.stage_id, session_ref);
    }

    pub fn set_metadata(&self, metadata: Option<serde_json::Value>) {
        let _ = self
            .runtime
            .set_stage_metadata(&self.task_id, &self.stage_id, metadata);
    }

    /// 显式标记阶段为跳过 (Skipped)
    pub fn skip(&mut self, reason_code: impl Into<String>, reason_message: impl Into<String>) {
        self.status = Some(StageStatus::Skipped);
        self.record_skipped(reason_code, reason_message);
    }

    /// 显式标记阶段为失败 (Failed)
    pub fn fail(&mut self, code: impl Into<String>, message: impl Into<String>, retryable: bool) {
        self.status = Some(StageStatus::Failed);
        self.record_failure(code, message, retryable);
    }

    /// 显式指定闭环状态
    pub fn finish_with_status(&mut self, status: StageStatus) {
        self.status = Some(status);
    }

    /// 提前闭环 StageGuard，不再等待 drop
    pub fn finish(mut self) {
        self.do_finish();
    }

    fn do_finish(&mut self) {
        if self.completed {
            return;
        }
        self.completed = true;
        if let Some(abort) = self.watchdog_abort.take() {
            abort.abort();
        }

        let timed_out = self.is_timed_out();
        if timed_out
            && !self
                .failures
                .iter()
                .any(|f| f.code == STAGE_TIMEOUT_ERROR_CODE)
        {
            self.record_failure(
                STAGE_TIMEOUT_ERROR_CODE,
                format!("阶段 '{}' 执行超时", self.stage_id),
                true,
            );
        }

        let final_status = if std::thread::panicking() {
            self.failures.push(TaskFailure {
                code: "stage_panic".to_string(),
                message: "阶段执行过程中触发意外 panic".to_string(),
                stage: self.stage_id.clone(),
                identity: None,
                retryable: false,
                path: None,
                timestamp: Utc::now().to_rfc3339(),
            });
            StageStatus::Failed
        } else if let Some(explicit) = self.status {
            explicit
        } else if self.task_cancellation.is_cancelled() {
            StageStatus::Canceled
        } else if timed_out || !self.failures.is_empty() {
            StageStatus::Failed
        } else {
            StageStatus::Succeeded
        };

        let _ = self.runtime.finish_stage(
            &self.task_id,
            &self.stage_id,
            final_status,
            std::mem::take(&mut self.metrics),
            std::mem::take(&mut self.failures),
            std::mem::take(&mut self.skipped),
        );
    }
}

impl Drop for StageGuard {
    fn drop(&mut self) {
        self.do_finish();
    }
}

#[cfg(test)]
#[path = "task_pipeline_tests.rs"]
mod tests;
