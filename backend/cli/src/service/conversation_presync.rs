//! `aiwc conversation list` 前置轻量同步的 5 态判定与预算解析（#422）。
//!
//! 这里只做**纯函数**折叠：把 `AppService::sync_conversations_for_presync_with_budget`
//! 的返回（`Value` 或 `AppError`）收敛成 `ok | partial | failed | empty | skipped` 五态，
//! 并给出单行告警摘要。编排（构造参数、调用入口）在 [`super::conversation`] 的
//! `impl CliService` 里。
//!
//! 五态是 list 自己的语义，与 `conversation sync` 人类输出的 `SyncOutcomeKind`
//! （`ran / no_installed_plugins / ...`）**不是同一套**，不要合并。

use std::time::Duration;

use asset_core::application::AppError;
use serde_json::Value;

use crate::text::single_line_truncated;

/// 前置同步预算的窄作用域环境变量：只在 list 前置同步这一处读取。
pub const SYNC_TIMEOUT_ENV: &str = "ASSETIWEAVE_CONVERSATION_LIST_SYNC_TIMEOUT_MS";

/// 默认预算（毫秒）：10 秒。
pub const DEFAULT_SYNC_TIMEOUT_MS: u64 = 10_000;

/// 单行告警的最大字符数，超出截断（避免把整段错误日志塞进一行）。
const WARNING_MAX_CHARS: usize = 200;

/// list 前置同步的 5 态（JSON `meta.sync.status` 的唯一取值来源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationSyncStatus {
    /// 同步正常完成，没有任何失败或跳过。
    Ok,
    /// 至少一个数据源成功，但另有数据源失败 / 插件被跳过。
    ///
    /// **对 spec 的补充解释**：spec #422 只写了「`errors` 非空 → `partial`」，
    /// 这里把**插件被跳过**（`skippedPlugins` 非空 + `results` 非空）也算作 `partial`。
    /// 理由：被跳过的数据源同样是「本该同步却没同步」——若报 `ok`，用户会以为
    /// 列表已经反映了全部本地会话，从而静默地看着陈旧数据。与其静默，不如降级
    /// 成 `partial` 并在 `meta.sync.warning` 里点名被跳过的插件。
    /// 这一条是**有意解释**，不是遗漏，不要回退成只认 `errors`。
    Partial,
    /// 同步整体失败（含超时、取消），或没有任何数据源成功。
    Failed,
    /// 没有可同步的对象（无安装/无启用/启用但不可用），同步未真正执行。
    Empty,
    /// 用户显式 `--no-sync`，本次运行完全没有触发同步。
    ///
    /// 注意：这不影响 `last_sync_at`——历史成功同步记录照常展示，只是本次没有新的同步。
    Skipped,
}

impl ConversationSyncStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Empty => "empty",
            Self::Skipped => "skipped",
        }
    }
}

/// 一次前置同步的可渲染结论：状态 + 可选单行告警。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresyncOutcome {
    pub status: ConversationSyncStatus,
    pub warning: Option<String>,
}

impl PresyncOutcome {
    pub fn skipped() -> Self {
        Self {
            status: ConversationSyncStatus::Skipped,
            warning: None,
        }
    }

    /// 作用域内没有可同步的对象（例如 `--adapter` 指向 web 适配器）：不触发同步，也不告警。
    ///
    /// **spec 未定义的第三态（有意解释）**：`--adapter <web>` 时判 `empty` 而不是
    /// `skipped`。web 记录走的是网页采集流水线，本地 session 同步对它天然没有对象；
    /// 这与「用户显式 `--no-sync`」是两回事，所以不能报 `skipped`（那会把「本来就没得同步」
    /// 说成「用户主动跳过」），更不能落到 `failed` 的 `no matching conversation sources`。
    /// 同理，表尾 `Last sync:` 对 web 作用域展示 `—` 而不是 `never`：session 同步时间
    /// 对 web 记录没有意义，展示 `never` 会误导用户以为需要跑一次同步。
    pub fn empty() -> Self {
        Self {
            status: ConversationSyncStatus::Empty,
            warning: None,
        }
    }
}

/// 读取前置同步预算：环境变量毫秒数，缺省或无法解析回落 10 秒。
pub fn sync_budget() -> Duration {
    sync_budget_from(std::env::var(SYNC_TIMEOUT_ENV).ok().as_deref())
}

/// [`sync_budget`] 的纯函数内核（便于单测，不读进程环境）。
pub fn sync_budget_from(raw: Option<&str>) -> Duration {
    let millis = raw
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_SYNC_TIMEOUT_MS);
    Duration::from_millis(millis)
}

/// 把一次成功返回的同步结果折叠成 5 态。
///
/// 判定顺序（与 spec #422 逐条对应）：
/// 1. `outcome != "ran"` → `empty`（三种空跑都归此态，零写入，不算失败）；
/// 2. `errors` 里存在**取消/超时**项 → `failed`（spec 原文：「同步整体报错
///    **或超时取消**」）；这一条**优先于** `partial`，因为「有数据源成功」不能
///    改变「本轮是被掐断的」这一事实；
/// 3. `results` 为空且 `errors` 非空 → `failed`（没有任何数据源成功）；
/// 4. `results` 非空且（`errors` 非空 或 `skippedPlugins` 非空）→ `partial`；
/// 5. 其余 → `ok`。
pub fn classify_sync_result(value: &Value, budget_ms: u64) -> PresyncOutcome {
    let outcome_code = value
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("ran");
    if outcome_code != "ran" {
        return PresyncOutcome {
            status: ConversationSyncStatus::Empty,
            warning: None,
        };
    }

    let results = array_of(value, "results");
    let errors = array_of(value, "errors");
    let skipped = array_of(value, "skippedPlugins");

    // 预算到点时，取消会以「单源错误」而不是顶层 Err 的形式回来（`source_id=None`
    // 的预同步会把单源错误收进 `errors`），所以这里也要能识别出超时。**必须排在
    // partial 之前**：只要有取消/超时项，本轮就是整体失败的（A2）。
    if errors.iter().any(|error| is_cancellation(error)) {
        return PresyncOutcome {
            status: ConversationSyncStatus::Failed,
            warning: Some(single_line(&format!(
                "conversation presync timed out after {budget_ms}ms ({})",
                describe_failures(&errors, &skipped)
            ))),
        };
    }

    if results.is_empty() && !errors.is_empty() {
        return PresyncOutcome {
            status: ConversationSyncStatus::Failed,
            warning: Some(single_line(&format!(
                "conversation presync failed: {}",
                describe_failures(&errors, &skipped)
            ))),
        };
    }

    if !results.is_empty() && (!errors.is_empty() || !skipped.is_empty()) {
        return PresyncOutcome {
            status: ConversationSyncStatus::Partial,
            warning: Some(single_line(&format!(
                "conversation presync incomplete: {}",
                describe_failures(&errors, &skipped)
            ))),
        };
    }

    PresyncOutcome {
        status: ConversationSyncStatus::Ok,
        warning: None,
    }
}

/// 把一次失败的同步（含超时/取消）折叠成 `failed` + 单行告警。
///
/// 超时是**可判定的**：`asset_core::application::AppError` 在 CLI 侧可达，所以这里
/// 直接匹配错误变体 [`AppError::Timeout`] / [`AppError::Cancelled`]，不再靠字符串猜。
/// 命中超时口径时告警点名预算，让用户知道「结果可能不完整」而不是「适配器坏了」。
pub fn classify_sync_error(error: &AppError, budget_ms: u64) -> PresyncOutcome {
    let warning = match error {
        AppError::Timeout(_) | AppError::Cancelled(_) => {
            format!("conversation presync timed out after {budget_ms}ms; results may be stale")
        }
        other => format!("conversation presync failed: {other}"),
    };
    PresyncOutcome {
        status: ConversationSyncStatus::Failed,
        warning: Some(single_line(&warning)),
    }
}

/// 判定单源错误项是否是「取消/超时」。
///
/// **为什么这里仍是文本匹配**：`errors` 是流水线已经**序列化**过的 JSON，
/// 拿不到 `AppError` 变体（顶层错误才走 [`classify_sync_error`] 的变体匹配）。
/// 全仓的「超时/取消」文本判定只收敛到这一个 helper，别在别处散落子串判断。
fn is_cancellation(error: &Value) -> bool {
    field(error, "message").is_some_and(is_timeout_or_cancel_text)
}

/// 「超时/取消」文本判定（唯一实现）。
fn is_timeout_or_cancel_text(message: &str) -> bool {
    let lowered = message.to_ascii_lowercase();
    lowered.contains("cancel") || lowered.contains("timed out") || lowered.contains("budget")
}

fn array_of<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

/// 汇总失败适配器与原因摘要：`codex (adapter exited 1); plugin com.x (plugin_disabled)`。
fn describe_failures(errors: &[&Value], skipped: &[&Value]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for error in errors {
        let adapter = field(error, "adapter_id")
            .or_else(|| field(error, "source_id"))
            .unwrap_or("unknown adapter");
        let message = field(error, "message").unwrap_or("unknown error");
        parts.push(format!("{adapter} ({message})"));
    }
    for plugin in skipped {
        let plugin_id = field(plugin, "pluginId")
            .or_else(|| field(plugin, "plugin_id"))
            .unwrap_or("unknown plugin");
        let reason = field(plugin, "reason").unwrap_or("skipped");
        parts.push(format!("plugin {plugin_id} ({reason})"));
    }
    if parts.is_empty() {
        "no detail reported".to_string()
    } else {
        parts.join("; ")
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// 单行化：折叠所有换行/连续空白，并按字符数截断。
///
/// 实现已抽到 [`crate::text::single_line_truncated`]，`render` 侧复用同一份
/// （#422 review B6：不要两处各写一份「折叠空白 + 截断」）。
fn single_line(text: &str) -> String {
    single_line_truncated(text, WARNING_MAX_CHARS, "…")
}

/// 薄适配：判断 `--adapter` 是否指向 web 适配器（web 作用域的 session 同步时间无意义）。
///
/// **判定实现只有一份**：转调 core 的
/// `conversation_sync_support::is_web_record_adapter`（`web_records` capability
/// **或** id 以 `-web` 结尾）。这里只负责按 id 从已水合列表里挑出目标适配器。
/// 不能只判 id 后缀——带 capability 的自定义 web 包会被漏掉。
pub fn adapter_is_web_scope(
    adapters: &[asset_core::domain::conversations::ConversationAdapter],
    adapter_id: &str,
) -> bool {
    let target = adapters.iter().find(|adapter| adapter.id == adapter_id);
    asset_core::application::conversations::conversation_sync_support::is_web_record_adapter(
        target, adapter_id,
    )
}

#[cfg(test)]
#[path = "conversation_presync_tests.rs"]
mod tests;
