//! `aiwc account` 控制面 Agent 账号资产的双模式视图（#420）。
//!
//! 每个结构都实现 [`Renderable`]：人类模式给紧凑表格，`--format json` 给稳定 camelCase
//! 载荷。视图只做投影与标签，I/O 与错误映射归 `service::account_agent`。
//!
//! 三条不可协商的事实源：
//! - 存储隔离模式来自 [`ProviderInstanceConfig::storage_layout`]，不猜；
//! - 协议能力摘要来自缓存的 [`ProviderStatusSnapshot::capabilities`]，并始终带上
//!   `probe_state`（#404 的「待探活确认」语义不能被丢掉）；
//! - 配额/余额摘要只来自**缓存**的 [`UsageSource`]，列表与详情绝不触发任何上游读取。

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use agent_contracts::{
    CapabilityProbeState, ProviderInstanceConfig, ProviderStatusSnapshot, QuotaMode, RefreshPolicy,
    StorageLayout,
};
use agent_providers::{ProviderInstanceRecord, UsageSource, UsageWindow};
use serde_json::{json, Value};
use std::io::{self, Write};

use super::provider::{auth_label, connectivity_label, enabled_capabilities, health_label};

// ---- shared projections ----------------------------------------------------

/// Storage isolation layout wire token (`native_primary` / `auth_overlay` / `isolated_data`).
pub(crate) fn layout_label(layout: StorageLayout) -> &'static str {
    layout.as_str()
}

pub(crate) fn probe_state_label(state: CapabilityProbeState) -> &'static str {
    match state {
        CapabilityProbeState::Unprobed => "unprobed",
        CapabilityProbeState::Confirmed => "confirmed",
        CapabilityProbeState::VersionChangedNeedsRevalidation => {
            "version_changed_needs_revalidation"
        }
        CapabilityProbeState::ConfigChangedNeedsRevalidation => "config_changed_needs_revalidation",
    }
}

pub(crate) fn quota_mode_label(mode: QuotaMode) -> &'static str {
    match mode {
        QuotaMode::SubscriptionWindows => "subscription_windows",
        QuotaMode::PrepaidBalance => "prepaid_balance",
        QuotaMode::PayAsYouGoNoQuota => "pay_as_you_go_no_quota",
        QuotaMode::Unsupported => "unsupported",
    }
}

pub(crate) fn refresh_policy_label(policy: RefreshPolicy) -> &'static str {
    match policy {
        RefreshPolicy::AutoWithCooldown => "auto_with_cooldown",
        RefreshPolicy::ManualOnly => "manual_only",
    }
}

fn opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

/// #404 协议能力摘要：能力名列表永远与 `probe_state` 同行出现。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCapabilitySummary {
    pub probe_state: String,
    pub confirmed: bool,
    pub needs_revalidation: bool,
    pub supported: Vec<String>,
}

impl AgentCapabilitySummary {
    pub(crate) fn from_snapshot(snapshot: Option<&ProviderStatusSnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self {
                probe_state: probe_state_label(CapabilityProbeState::Unprobed).to_string(),
                confirmed: false,
                needs_revalidation: false,
                supported: Vec::new(),
            };
        };
        let state = snapshot.capabilities.probe_state;
        Self {
            probe_state: probe_state_label(state).to_string(),
            confirmed: state.is_confirmed(),
            needs_revalidation: state.needs_revalidation(),
            supported: enabled_capabilities(Some(snapshot)),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "probeState": self.probe_state,
            "confirmed": self.confirmed,
            "needsRevalidation": self.needs_revalidation,
            "supported": self.supported,
            "supportedCount": self.supported.len(),
        })
    }

    /// One-line human badge: state first, because an unprobed row must never read as support.
    pub(crate) fn label(&self) -> String {
        if self.supported.is_empty() {
            format!("{} · none reported", self.probe_state)
        } else {
            format!("{} · {} supported", self.probe_state, self.supported.len())
        }
    }
}

/// 最新**缓存**配额/余额摘要。`refresh_policy` 永远随行：`manual_only` 账号的数字不能被
/// 读成「自动刷新过」。
#[derive(Debug, Clone, PartialEq)]
pub struct AgentQuotaSummary {
    pub plan_label: Option<String>,
    pub quota_mode: String,
    pub refresh_policy: String,
    pub manual_only: bool,
    pub checked_at: Option<String>,
    pub unavailable_message: Option<String>,
    pub windows: Vec<AgentQuotaWindow>,
    pub balances: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentQuotaWindow {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub used_percent: f64,
    pub remaining_percent: f64,
    pub resets_at: Option<String>,
}

impl AgentQuotaWindow {
    fn from_window(window: &UsageWindow) -> Self {
        Self {
            id: window.id.clone(),
            kind: format!("{:?}", window.kind).to_lowercase(),
            label: window.label.clone(),
            used_percent: window.used_percent,
            remaining_percent: window.remaining_percent,
            resets_at: window.resets_at.map(|at| at.to_rfc3339()),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "label": self.label,
            "usedPercent": self.used_percent,
            "remainingPercent": self.remaining_percent,
            "resetsAt": self.resets_at,
        })
    }
}

impl AgentQuotaSummary {
    pub(crate) fn from_source(source: Option<&UsageSource>) -> Self {
        let Some(source) = source else {
            return Self {
                plan_label: None,
                quota_mode: quota_mode_label(QuotaMode::Unsupported).to_string(),
                refresh_policy: refresh_policy_label(RefreshPolicy::AutoWithCooldown).to_string(),
                manual_only: false,
                checked_at: None,
                unavailable_message: Some("no cached quota snapshot".to_string()),
                windows: Vec::new(),
                balances: Vec::new(),
            };
        };
        Self {
            plan_label: opt(source.plan_label.as_deref()),
            quota_mode: quota_mode_label(source.quota_mode).to_string(),
            refresh_policy: refresh_policy_label(source.refresh_policy).to_string(),
            manual_only: source.is_manual_only(),
            checked_at: source.checked_at.map(|at| at.to_rfc3339()),
            unavailable_message: opt(source.unavailable_message.as_deref()),
            windows: source
                .windows
                .iter()
                .map(AgentQuotaWindow::from_window)
                .collect(),
            balances: source
                .balances
                .iter()
                .map(|balance| {
                    json!({
                        "currency": balance.currency,
                        "remaining": balance.remaining,
                        "total": balance.total,
                        "expiresAt": balance.expires_at.map(|at| at.to_rfc3339()),
                    })
                })
                .collect(),
        }
    }

    /// The least-remaining window, which is what a compact indicator shows.
    pub(crate) fn tightest_remaining_percent(&self) -> Option<f64> {
        self.windows
            .iter()
            .map(|window| window.remaining_percent)
            .min_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal))
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "planLabel": self.plan_label,
            "quotaMode": self.quota_mode,
            "refreshPolicy": self.refresh_policy,
            "manualOnly": self.manual_only,
            "checkedAt": self.checked_at,
            "unavailableMessage": self.unavailable_message,
            "tightestRemainingPercent": self.tightest_remaining_percent(),
            "windows": self.windows.iter().map(AgentQuotaWindow::to_json).collect::<Vec<_>>(),
            "balances": self.balances,
        })
    }

    pub(crate) fn label(&self) -> String {
        let policy = if self.manual_only {
            "manual-only"
        } else {
            "auto"
        };
        match self.tightest_remaining_percent() {
            Some(remaining) => format!(
                "{} · {} · {policy} · {remaining:.0}% left",
                self.quota_mode,
                self.plan_label.as_deref().unwrap_or("—")
            ),
            None => format!(
                "{} · {} · {policy} · no window",
                self.quota_mode,
                self.plan_label.as_deref().unwrap_or("—")
            ),
        }
    }
}

/// One control-plane account asset row.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentAccountRow {
    pub instance_id: String,
    pub engine: String,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub enabled: bool,
    pub storage_layout: String,
    pub isolated_dir: Option<String>,
    pub shared_home_dir: Option<String>,
    pub auth_method: Option<String>,
    pub region: Option<String>,
    pub gateway_template_id: Option<String>,
    pub import_source: Option<String>,
    pub role_notes: Option<String>,
    pub status: String,
    pub connectivity: String,
    pub auth_status: String,
    pub models_retained: bool,
    pub cooldown_until: Option<String>,
    pub capabilities: AgentCapabilitySummary,
    pub quota: AgentQuotaSummary,
}

impl AgentAccountRow {
    pub(crate) fn from_parts(
        record: &ProviderInstanceRecord,
        snapshot: Option<&ProviderStatusSnapshot>,
        quota: Option<&UsageSource>,
    ) -> Self {
        let config: &ProviderInstanceConfig = &record.config;
        Self {
            instance_id: config.instance_id.as_str().to_string(),
            engine: config.driver.as_str().to_string(),
            display_name: opt(config.display_name.as_deref()),
            account_identifier: opt(config.account_identifier.as_deref()),
            enabled: config.enabled,
            storage_layout: layout_label(config.storage_layout).to_string(),
            isolated_dir: opt(config.isolated_dir.as_ref().map(|path| path.as_str())),
            shared_home_dir: opt(config.shared_home_dir.as_ref().map(|path| path.as_str())),
            auth_method: opt(config.auth_method.as_deref()),
            region: opt(config.region.as_deref()),
            gateway_template_id: opt(config.gateway_template_id.as_deref()),
            import_source: opt(config.import_source.as_deref()),
            role_notes: opt(config.role_notes.as_deref()),
            status: snapshot
                .map(|snapshot| health_label(snapshot.state).to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            connectivity: snapshot
                .map(|snapshot| connectivity_label(snapshot.connectivity_status()).to_string())
                .unwrap_or_else(|| "unverified".to_string()),
            auth_status: snapshot
                .map(|snapshot| auth_label(snapshot.auth_status).to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            models_retained: snapshot.is_some_and(|snapshot| snapshot.models_retained),
            cooldown_until: snapshot
                .and_then(|snapshot| snapshot.cooldown_until.map(|at| at.to_rfc3339())),
            capabilities: AgentCapabilitySummary::from_snapshot(snapshot),
            quota: AgentQuotaSummary::from_source(quota),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "instanceId": self.instance_id,
            "engine": self.engine,
            "displayName": self.display_name,
            "accountIdentifier": self.account_identifier,
            "enabled": self.enabled,
            "storageLayout": self.storage_layout,
            "isolatedDir": self.isolated_dir,
            "sharedHomeDir": self.shared_home_dir,
            "authMethod": self.auth_method,
            "region": self.region,
            "gatewayTemplateId": self.gateway_template_id,
            "importSource": self.import_source,
            "roleNotes": self.role_notes,
            "status": self.status,
            "connectivity": self.connectivity,
            "authStatus": self.auth_status,
            "modelsRetained": self.models_retained,
            "cooldownUntil": self.cooldown_until,
            "capabilities": self.capabilities.to_json(),
            "quota": self.quota.to_json(),
        })
    }

    fn identity_label(&self) -> String {
        match (
            self.display_name.as_deref(),
            self.account_identifier.as_deref(),
        ) {
            (Some(name), Some(identifier)) if name != identifier => {
                format!("{name} ({identifier})")
            }
            (Some(name), _) => name.to_string(),
            (None, Some(identifier)) => identifier.to_string(),
            (None, None) => "—".to_string(),
        }
    }
}

// ---- account list ----------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentAccountListViewModel {
    pub rows: Vec<AgentAccountRow>,
}

impl Renderable for AgentAccountListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            writeln!(w, "No Agent account assets matched.")?;
            return writeln!(w, "{}", kit::hint_line("aiwc account import --preview"));
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &[
                "INSTANCE",
                "ENGINE",
                "IDENTITY",
                "LAYOUT",
                "ENABLED",
                "STATUS",
                "CAPABILITIES",
                "QUOTA",
                "ROLE NOTES",
            ],
        );
        for row in &self.rows {
            table.add_row(vec![
                comfy_table::Cell::new(&row.instance_id),
                comfy_table::Cell::new(&row.engine),
                comfy_table::Cell::new(row.identity_label()),
                comfy_table::Cell::new(&row.storage_layout),
                comfy_table::Cell::new(if row.enabled { "yes" } else { "no" }),
                kit::status_cell(
                    row.status.clone(),
                    super::provider::status_tone(&row.status),
                ),
                comfy_table::Cell::new(row.capabilities.label()),
                comfy_table::Cell::new(row.quota.label()),
                comfy_table::Cell::new(row.role_notes.clone().unwrap_or_else(|| "—".to_string())),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "Total: {} Agent account assets", self.rows.len())?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc account show {}", self.rows[0].instance_id))
        )
    }

    fn to_json_data(&self) -> Value {
        Value::Array(self.rows.iter().map(AgentAccountRow::to_json).collect())
    }
}

// ---- account show ----------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct AgentAccountDetailViewModel {
    pub row: AgentAccountRow,
}

impl Renderable for AgentAccountDetailViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        let row = &self.row;
        writeln!(w, "Agent account `{}`", row.instance_id)?;
        let mut lines: Vec<(&str, String)> = vec![
            ("Engine", row.engine.clone()),
            ("Identity", row.identity_label()),
            ("Layout", row.storage_layout.clone()),
            (
                "Enabled",
                if row.enabled { "yes" } else { "no" }.to_string(),
            ),
            ("Status", row.status.clone()),
            ("Auth", row.auth_status.clone()),
            ("Capabilities", row.capabilities.label()),
            ("Quota", row.quota.label()),
            (
                "Role notes",
                row.role_notes.clone().unwrap_or_else(|| "—".to_string()),
            ),
        ];
        for (label, value) in [
            ("Isolated dir", row.isolated_dir.as_deref()),
            ("Shared home", row.shared_home_dir.as_deref()),
            ("Auth method", row.auth_method.as_deref()),
            ("Region", row.region.as_deref()),
            ("Gateway", row.gateway_template_id.as_deref()),
            ("Import source", row.import_source.as_deref()),
        ] {
            if let Some(value) = value {
                lines.push((label, value.to_string()));
            }
        }
        for (label, value) in lines {
            writeln!(w, "  {label:<14}{value}")?;
        }
        if !row.capabilities.supported.is_empty() {
            writeln!(w, "  Supported ({})", row.capabilities.supported.len())?;
            for capability in &row.capabilities.supported {
                writeln!(w, "    - {capability}")?;
            }
        }
        if !row.quota.windows.is_empty() {
            writeln!(w, "  Quota windows ({})", row.quota.windows.len())?;
            for window in &row.quota.windows {
                writeln!(
                    w,
                    "    - {} · {:.0}% left{}",
                    window.label,
                    window.remaining_percent,
                    window
                        .resets_at
                        .as_deref()
                        .map(|at| format!(" (resets {at})"))
                        .unwrap_or_default()
                )?;
            }
        }
        writeln!(w, "  Balances ({})", row.quota.balances.len())?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc account quota {}", row.instance_id))
        )
    }

    fn to_json_data(&self) -> Value {
        self.row.to_json()
    }
}

// ---- account probe ---------------------------------------------------------

/// Result of one explicit zero-session `initialize` handshake.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentAccountProbeViewModel {
    pub instance_id: String,
    pub engine: String,
    pub probed_version: Option<String>,
    pub status: String,
    pub connectivity: String,
    pub auth_status: String,
    pub models_retained: bool,
    pub cooldown_until: Option<String>,
    pub capabilities: AgentCapabilitySummary,
    /// Always `"handshake"`: this path creates no session and leaves no session residue.
    pub mode: String,
}

impl AgentAccountProbeViewModel {
    pub(crate) fn from_snapshot(snapshot: &ProviderStatusSnapshot) -> Self {
        Self {
            instance_id: snapshot.instance_id.as_str().to_string(),
            engine: snapshot.driver.as_str().to_string(),
            probed_version: opt(snapshot.probed_version.as_deref()),
            status: health_label(snapshot.state).to_string(),
            connectivity: connectivity_label(snapshot.connectivity_status()).to_string(),
            auth_status: auth_label(snapshot.auth_status).to_string(),
            models_retained: snapshot.models_retained,
            cooldown_until: snapshot.cooldown_until.map(|at| at.to_rfc3339()),
            capabilities: AgentCapabilitySummary::from_snapshot(Some(snapshot)),
            mode: "handshake".to_string(),
        }
    }
}

impl Renderable for AgentAccountProbeViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "Agent account `{}` handshake probe", self.instance_id)?;
        writeln!(w, "  Mode          {}", self.mode)?;
        writeln!(w, "  Engine        {}", self.engine)?;
        writeln!(
            w,
            "  Probed version {}",
            self.probed_version.as_deref().unwrap_or("—")
        )?;
        writeln!(w, "  Status        {}", self.status)?;
        writeln!(w, "  Auth          {}", self.auth_status)?;
        writeln!(w, "  Capabilities  {}", self.capabilities.label())?;
        for capability in &self.capabilities.supported {
            writeln!(w, "    - {capability}")?;
        }
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc account show {}", self.instance_id))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "instanceId": self.instance_id,
            "engine": self.engine,
            "mode": self.mode,
            "probedVersion": self.probed_version,
            "status": self.status,
            "connectivity": self.connectivity,
            "authStatus": self.auth_status,
            "modelsRetained": self.models_retained,
            "cooldownUntil": self.cooldown_until,
            "capabilities": self.capabilities.to_json(),
        })
    }
}

// ---- account quota ---------------------------------------------------------

/// One quota read, cached or explicitly refreshed.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentAccountQuotaViewModel {
    pub instance_id: String,
    /// `"cache"` or `"manual_refresh"`.
    pub source: String,
    /// `"refreshed"` / `"skipped_manual_only"` / `"skipped_cooldown"` / `"cache"`.
    pub outcome: String,
    pub quota: AgentQuotaSummary,
}

impl Renderable for AgentAccountQuotaViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "Agent account `{}` quota", self.instance_id)?;
        writeln!(w, "  Source        {}", self.source)?;
        writeln!(w, "  Outcome       {}", self.outcome)?;
        writeln!(w, "  Summary       {}", self.quota.label())?;
        if let Some(message) = self.quota.unavailable_message.as_deref() {
            writeln!(w, "  Unavailable   {message}")?;
        }
        for window in &self.quota.windows {
            writeln!(
                w,
                "    - {} · {:.0}% left",
                window.label, window.remaining_percent
            )?;
        }
        writeln!(w, "  Balances ({})", self.quota.balances.len())?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!(
                "aiwc account quota {} --refresh",
                self.instance_id
            ))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "instanceId": self.instance_id,
            "source": self.source,
            "outcome": self.outcome,
            "quota": self.quota.to_json(),
        })
    }
}

// ---- account import --------------------------------------------------------

/// One classified candidate of a read-only import preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountImportItemView {
    pub instance_id: String,
    pub engine: String,
    pub source_kind: String,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub region: Option<String>,
    pub plan_label: Option<String>,
    pub source: String,
    pub status: String,
    pub message: Option<String>,
}

impl AccountImportItemView {
    fn to_json(&self) -> Value {
        json!({
            "instanceId": self.instance_id,
            "engine": self.engine,
            "sourceKind": self.source_kind,
            "displayName": self.display_name,
            "accountIdentifier": self.account_identifier,
            "region": self.region,
            "planLabel": self.plan_label,
            "source": self.source,
            "status": self.status,
            "message": self.message,
        })
    }
}

/// One account this build refuses to read read-only, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountImportUnreadableView {
    pub source_kind: String,
    pub account_identifier: Option<String>,
    pub source: String,
    pub reason: String,
}

impl AccountImportUnreadableView {
    fn to_json(&self) -> Value {
        json!({
            "sourceKind": self.source_kind,
            "accountIdentifier": self.account_identifier,
            "source": self.source,
            "reason": self.reason,
        })
    }
}

/// Read-only preview of an external account import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountImportPreviewViewModel {
    pub root: Option<String>,
    pub root_origin: Option<String>,
    pub items: Vec<AccountImportItemView>,
    pub unreadable: Vec<AccountImportUnreadableView>,
    pub new_count: usize,
    pub refreshable_count: usize,
    pub already_up_to_date_count: usize,
    pub conflict_count: usize,
}

impl Renderable for AccountImportPreviewViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "External account import preview (read-only)")?;
        writeln!(
            w,
            "  Root          {}",
            self.root.as_deref().unwrap_or("<none found>")
        )?;
        writeln!(
            w,
            "  Origin        {}",
            self.root_origin.as_deref().unwrap_or("—")
        )?;
        if self.items.is_empty() && self.unreadable.is_empty() {
            writeln!(w, "No external account candidates were discovered.")?;
            return writeln!(
                w,
                "{}",
                kit::hint_line("pass --source <DIR> to read an explicit external data root")
            );
        }
        if !self.items.is_empty() {
            let mut table = kit::table(ctx);
            kit::header(
                &mut table,
                &[
                    "INSTANCE", "ENGINE", "SOURCE", "IDENTITY", "REGION", "PLAN", "STATUS",
                ],
            );
            for item in &self.items {
                table.add_row(vec![
                    comfy_table::Cell::new(&item.instance_id),
                    comfy_table::Cell::new(&item.engine),
                    comfy_table::Cell::new(&item.source_kind),
                    comfy_table::Cell::new(
                        item.account_identifier
                            .clone()
                            .or_else(|| item.display_name.clone())
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                    comfy_table::Cell::new(item.region.clone().unwrap_or_else(|| "—".to_string())),
                    comfy_table::Cell::new(
                        item.plan_label.clone().unwrap_or_else(|| "—".to_string()),
                    ),
                    comfy_table::Cell::new(&item.status),
                ]);
            }
            writeln!(w, "{table}")?;
        }
        for entry in &self.unreadable {
            writeln!(
                w,
                "  ! unreadable {} ({}) — {}",
                entry.account_identifier.as_deref().unwrap_or("—"),
                entry.source_kind,
                entry.reason
            )?;
        }
        writeln!(
            w,
            "Totals: new={} refreshable={} up_to_date={} conflict={} unreadable={}",
            self.new_count,
            self.refreshable_count,
            self.already_up_to_date_count,
            self.conflict_count,
            self.unreadable.len()
        )?;
        writeln!(w, "{}", kit::hint_line("aiwc account import --apply --yes"))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "mode": "preview",
            "root": self.root,
            "rootOrigin": self.root_origin,
            "items": self.items.iter().map(AccountImportItemView::to_json).collect::<Vec<_>>(),
            "unreadable": self.unreadable.iter().map(AccountImportUnreadableView::to_json).collect::<Vec<_>>(),
            "newCount": self.new_count,
            "refreshableCount": self.refreshable_count,
            "alreadyUpToDateCount": self.already_up_to_date_count,
            "conflictCount": self.conflict_count,
        })
    }
}

/// One applied candidate and the lightweight probe the host chained after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountImportProbeView {
    pub instance_id: String,
    pub status: String,
    pub message: Option<String>,
}

impl AccountImportProbeView {
    fn to_json(&self) -> Value {
        json!({
            "instanceId": self.instance_id,
            "status": self.status,
            "message": self.message,
        })
    }
}

/// Result of applying an external account import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountImportReportViewModel {
    pub root: Option<String>,
    pub root_origin: Option<String>,
    pub imported: Vec<String>,
    pub refreshed: Vec<String>,
    pub skipped: usize,
    pub failed: Vec<(String, String)>,
    /// `instance id -> lightweight handshake outcome`.
    pub probes: Vec<AccountImportProbeView>,
    /// Applied accounts whose layout owns an internal managed conversation stream
    /// (`StorageLayout::IsolatedData`, i.e. the OpenCode data-isolation track).
    pub managed_streams: Vec<String>,
    /// False when the composition root injected no managed-stream port, in which case
    /// `managed_streams` is an honest "would register" list, not a registration receipt.
    pub managed_stream_port_injected: bool,
}

impl Renderable for AccountImportReportViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "External account import applied")?;
        writeln!(
            w,
            "  Root          {}",
            self.root.as_deref().unwrap_or("<none found>")
        )?;
        writeln!(w, "  Imported      {}", self.imported.len())?;
        for id in &self.imported {
            writeln!(w, "    - {id}")?;
        }
        writeln!(w, "  Refreshed     {}", self.refreshed.len())?;
        for id in &self.refreshed {
            writeln!(w, "    - {id}")?;
        }
        writeln!(w, "  Skipped       {}", self.skipped)?;
        writeln!(
            w,
            "  Managed streams {} (port injected: {})",
            self.managed_streams.len(),
            if self.managed_stream_port_injected {
                "yes"
            } else {
                "no"
            }
        )?;
        for id in &self.managed_streams {
            writeln!(w, "    - {id}")?;
        }
        writeln!(w, "  Probed        {}", self.probes.len())?;
        for probe in &self.probes {
            writeln!(
                w,
                "    - {} → {}{}",
                probe.instance_id,
                probe.status,
                probe
                    .message
                    .as_deref()
                    .map(|message| format!(" ({message})"))
                    .unwrap_or_default()
            )?;
        }
        if !self.failed.is_empty() {
            writeln!(w, "  Failed        {}", self.failed.len())?;
            for (id, message) in &self.failed {
                writeln!(w, "    - {id}: {message}")?;
            }
        }
        writeln!(w, "{}", kit::hint_line("aiwc account list --scope agent"))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "mode": "apply",
            "root": self.root,
            "rootOrigin": self.root_origin,
            "imported": self.imported,
            "refreshed": self.refreshed,
            "skipped": self.skipped,
            "managedStreams": self.managed_streams,
            "managedStreamPortInjected": self.managed_stream_port_injected,
            "probed": self.probes.iter().map(AccountImportProbeView::to_json).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(|(instance_id, message)| json!({
                "instanceId": instance_id,
                "message": message,
            })).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
#[path = "account_agent_tests.rs"]
mod tests;
