//! 本地网页桥接的进程内状态底座（#410）。
//!
//! 这里只承载**纯运行态**数据：内存存活的配对码、待下发给伴侣的同步任务、
//! 监听器状态快照。已配对实例的持久化真相在 SQLite `web_companion_pairings`。
//!
//! 本模块刻意不依赖 Application / Store / Domain：桥接 HTTP 路由位于
//! Application 层，由它编排 `AppService`；本模块只提供并发安全的状态容器。

use super::pairing_code::{PairingCodeError, PairingCodeSlot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{oneshot, Notify};

/// 下发给伴侣扩展的一次同步任务。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct CompanionSyncTask {
    pub task_id: String,
    pub site_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_identifiers: Option<Vec<String>>,
    /// `"incremental"` 或 `"full"`。
    pub mode: String,
}

/// 伴侣对某个站点的回执。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct CompanionSiteReport {
    pub site_id: String,
    pub discovered_accounts: u64,
    pub synced_accounts: u64,
    pub imported_sessions: u64,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
}

/// 伴侣任务结算终态（与 HTTP `/v1/ext/tasks/{task_id}/result` 对齐）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompanionTaskSettlementStatus {
    Succeeded,
    Partial,
    Failed,
}

impl CompanionTaskSettlementStatus {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "succeeded" => Some(Self::Succeeded),
            "partial" => Some(Self::Partial),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// 一次同步任务的结算回执。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct CompanionTaskSettlement {
    pub status: CompanionTaskSettlementStatus,
    pub site_reports: Vec<CompanionSiteReport>,
}

/// 监听器状态快照；端口冲突时桌面端不崩溃，只在这里记录诊断。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BridgeListenerStatus {
    pub running: bool,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
}

#[derive(Default)]
struct BridgeInner {
    pairing_code: Option<PairingCodeSlot>,
    pending_tasks: VecDeque<CompanionSyncTask>,
    settlements: HashMap<String, oneshot::Sender<CompanionTaskSettlement>>,
    listener: BridgeListenerStatus,
    resident_active: bool,
    listener_shutdown: Option<oneshot::Sender<()>>,
}

/// 进程内共享的桥接状态。
pub struct WebBridgeState {
    server_id: String,
    inner: Mutex<BridgeInner>,
    task_notify: Notify,
}

impl Default for WebBridgeState {
    fn default() -> Self {
        Self::new()
    }
}

impl WebBridgeState {
    pub fn new() -> Self {
        Self {
            server_id: uuid::Uuid::new_v4().to_string(),
            inner: Mutex::new(BridgeInner::default()),
            task_notify: Notify::new(),
        }
    }

    pub fn server_id(&self) -> &str {
        &self.server_id
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BridgeInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 生成一个新的配对码并覆盖旧槽位；返回展示形态 `1234-5678`。
    pub fn issue_pairing_code(&self) -> (String, u64) {
        let slot = PairingCodeSlot::issue(Instant::now());
        let display = slot.display();
        let remaining = slot.remaining_seconds(Instant::now());
        self.lock().pairing_code = Some(slot);
        (display, remaining)
    }

    /// 当前是否仍有未过期的待消费配对码；若已过期顺手清槽。
    pub fn has_pending_pairing_code(&self) -> bool {
        let mut guard = self.lock();
        if let Some(slot) = guard.pairing_code.as_ref() {
            if slot.is_expired(Instant::now()) {
                guard.pairing_code = None;
                return false;
            }
            return true;
        }
        false
    }

    /// 校验并**单次消费**配对码。
    pub fn consume_pairing_code(&self, candidate: &str) -> Result<(), PairingCodeError> {
        let mut guard = self.lock();
        let Some(slot) = guard.pairing_code.as_mut() else {
            return Err(PairingCodeError::Missing);
        };
        let outcome = slot.verify(candidate, Instant::now());
        if outcome.is_ok()
            || matches!(
                outcome,
                Err(PairingCodeError::Locked | PairingCodeError::Expired)
            )
        {
            guard.pairing_code = None;
        }
        outcome
    }

    /// 入队一个待下发任务，返回该任务的结算通道。
    pub fn enqueue_task(
        &self,
        task: CompanionSyncTask,
    ) -> oneshot::Receiver<CompanionTaskSettlement> {
        let (sender, receiver) = oneshot::channel();
        {
            let mut guard = self.lock();
            guard.settlements.insert(task.task_id.clone(), sender);
            guard.pending_tasks.push_back(task);
        }
        self.task_notify.notify_waiters();
        receiver
    }

    /// 取出一个尚未被该伴侣领取的任务；已在 `inflight` 中的任务保持排队。
    pub fn next_task(&self, inflight: &[String]) -> Option<CompanionSyncTask> {
        let mut guard = self.lock();
        let index = guard
            .pending_tasks
            .iter()
            .position(|task| !inflight.iter().any(|id| id == &task.task_id))?;
        guard.pending_tasks.remove(index)
    }

    /// 取消或超时后清理待派发队列与结算通道。
    pub fn cancel_task(&self, task_id: &str) {
        let mut guard = self.lock();
        guard.pending_tasks.retain(|task| task.task_id != task_id);
        guard.settlements.remove(task_id);
    }

    /// 结算一个任务；返回该任务是否确实在等待结算。
    pub fn settle_task(&self, task_id: &str, settlement: CompanionTaskSettlement) -> bool {
        let sender = self.lock().settlements.remove(task_id);
        sender.is_some_and(|sender| sender.send(settlement).is_ok())
    }

    /// 任务入队通知器（用于长轮询唤醒）。
    pub fn task_notifier(&self) -> &Notify {
        &self.task_notify
    }

    /// 记录监听器状态；端口冲突写诊断而不是崩溃。
    pub fn set_listener_status(&self, status: BridgeListenerStatus) {
        self.lock().listener = status;
    }

    pub fn listener_status(&self) -> BridgeListenerStatus {
        self.lock().listener.clone()
    }

    pub fn set_resident_active(&self, active: bool) {
        self.lock().resident_active = active;
    }

    pub fn is_resident_active(&self) -> bool {
        self.lock().resident_active
    }

    pub fn replace_listener_shutdown(
        &self,
        next: Option<oneshot::Sender<()>>,
    ) -> Option<oneshot::Sender<()>> {
        std::mem::replace(&mut self.lock().listener_shutdown, next)
    }
}

/// Web Bridge 纵切运行态容器（由组合根 `AppHost` 持有并在注入 `WebBridgeService` 时传入）。
pub struct WebBridgeRuntime {
    state: Arc<WebBridgeState>,
}

impl WebBridgeRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Arc::new(WebBridgeState::new()),
        })
    }

    pub fn state(&self) -> Arc<WebBridgeState> {
        Arc::clone(&self.state)
    }
}
