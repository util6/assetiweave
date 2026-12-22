//! `aiwc provider` 的双模式视图（#381）。
//!
//! 每个返回结构都实现 [`Renderable`]：人类模式给紧凑表格或状态摘要 + 一句下一步
//! 提示，`--format json` 走稳定 camelCase 字段。**严禁**退回只发 JSON 的旧范式。
//!
//! 视图只做投影：join / 标签 / 排序都在这里，I/O 与错误映射归 `service::provider`。

use crate::args::provider::ProviderKindFilter;
use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use agent_contracts::{
    ConnectivityStatus, DriverKind, ModelDescriptor, ProviderHealthState, ProviderStatusSnapshot,
};
use agent_providers::{ProviderInstanceRecord, ProviderRuntimeRecord, RuntimeForm};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};

// ---- shared projections ----------------------------------------------------

/// 驱动家族：内置一等驱动 vs 长尾 ACP 运行时。
pub fn provider_kind(driver: &DriverKind) -> &'static str {
    match driver {
        DriverKind::Custom(_) | DriverKind::GenericAcp => "acp",
        _ => "builtin",
    }
}

pub(crate) fn health_label(state: ProviderHealthState) -> &'static str {
    match state {
        ProviderHealthState::Ready => "ready",
        ProviderHealthState::Warning => "warning",
        ProviderHealthState::Error => "error",
        ProviderHealthState::Disabled => "disabled",
    }
}

pub(crate) fn auth_label(status: agent_contracts::ProviderAuthStatus) -> &'static str {
    use agent_contracts::ProviderAuthStatus;
    match status {
        ProviderAuthStatus::Authenticated => "authenticated",
        ProviderAuthStatus::Unauthenticated => "unauthenticated",
        ProviderAuthStatus::Unknown => "unknown",
    }
}

pub(crate) fn connectivity_label(status: ConnectivityStatus) -> &'static str {
    status.as_str()
}

pub(crate) fn distribution_label(form: RuntimeForm) -> &'static str {
    match form {
        RuntimeForm::BinaryArchive => "binary",
        RuntimeForm::Npx => "npx",
        RuntimeForm::Uvx => "uvx",
        RuntimeForm::CustomCommand => "custom",
    }
}

/// 已启用的能力名（按序列化键名字典序），避免在 CLI 侧手抄 30 个字段。
pub(crate) fn enabled_capabilities(snapshot: Option<&ProviderStatusSnapshot>) -> Vec<String> {
    let Some(snapshot) = snapshot else {
        return Vec::new();
    };
    let Ok(Value::Object(map)) = serde_json::to_value(&snapshot.capabilities) else {
        return Vec::new();
    };
    map.into_iter()
        .filter(|(_, value)| value == &Value::Bool(true))
        .map(|(key, _)| key)
        .collect()
}

/// 模型行投影：只保留脚本与人类真正需要的四列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderModelView {
    pub slug: String,
    pub name: String,
    pub is_default: bool,
    pub context_window: Option<u32>,
}

impl ProviderModelView {
    pub(crate) fn from_descriptor(model: &ModelDescriptor) -> Self {
        Self {
            slug: model.slug.clone(),
            name: model.name.clone(),
            is_default: model.is_default,
            context_window: model.context_window,
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "slug": self.slug,
            "name": self.name,
            "isDefault": self.is_default,
            "contextWindow": self.context_window,
        })
    }
}

pub(crate) fn models_json(models: &[ProviderModelView]) -> Value {
    Value::Array(models.iter().map(ProviderModelView::to_json).collect())
}

pub(crate) fn context_label(window: Option<u32>) -> String {
    window
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_string())
}

/// 运行时账本行的紧凑投影。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRuntimeView {
    pub source: String,
    pub form: Option<String>,
    pub version: Option<String>,
    pub path: Option<String>,
}

impl ProviderRuntimeView {
    pub fn from_record(record: &ProviderRuntimeRecord) -> Self {
        Self {
            source: record.source.as_str().to_string(),
            form: record.form.map(|form| distribution_label(form).to_string()),
            version: record.version.clone(),
            path: record
                .managed_dir
                .clone()
                .or_else(|| record.binary_path.clone()),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "source": self.source,
            "form": self.form,
            "version": self.version,
            "path": self.path,
        })
    }
}

pub(crate) fn runtime_json(runtime: Option<&ProviderRuntimeView>) -> Value {
    runtime
        .map(ProviderRuntimeView::to_json)
        .unwrap_or(Value::Null)
}

// ---- provider list ---------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderListRow {
    pub id: String,
    pub driver: String,
    pub kind: String,
    pub display_name: Option<String>,
    pub version: Option<String>,
    pub enabled: bool,
    pub status: String,
    pub connectivity: String,
    pub runtime: Option<ProviderRuntimeView>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderListViewModel {
    pub rows: Vec<ProviderListRow>,
}

impl ProviderListViewModel {
    /// Joins the runtime ledger with the seeded instances and their cached status.
    ///
    /// One row per installed runtime, plus one row per instance whose driver has no
    /// runtime yet (so a seeded-but-uninstalled provider is visible instead of absent).
    pub fn from_parts(
        runtimes: &[ProviderRuntimeRecord],
        instances: &[ProviderInstanceRecord],
        statuses: &[ProviderStatusSnapshot],
        enabled_only: bool,
        kind: Option<ProviderKindFilter>,
    ) -> Self {
        let mut instances_by_driver: BTreeMap<String, Vec<&ProviderInstanceRecord>> =
            BTreeMap::new();
        for instance in instances {
            let key = agent_providers::acp_market::effective_runtime_driver(&instance.config)
                .as_str()
                .to_string();
            instances_by_driver.entry(key).or_default().push(instance);
        }
        for group in instances_by_driver.values_mut() {
            group.sort_by(|a, b| a.instance_id().as_str().cmp(b.instance_id().as_str()));
        }

        let status_by_instance: BTreeMap<&str, &ProviderStatusSnapshot> = statuses
            .iter()
            .map(|snapshot| (snapshot.instance_id.as_str(), snapshot))
            .collect();

        let mut rows: BTreeMap<String, ProviderListRow> = BTreeMap::new();

        let mut runtimes: Vec<&ProviderRuntimeRecord> = runtimes.iter().collect();
        runtimes.sort_by(|a, b| a.driver.as_str().cmp(b.driver.as_str()));

        for runtime in runtimes {
            let driver_key = runtime.driver.as_str().to_string();
            let default_instance = instances_by_driver
                .get(&driver_key)
                .and_then(|group| default_instance(group));
            let status = default_instance
                .and_then(|instance| status_by_instance.get(instance.instance_id().as_str()))
                .copied();
            rows.insert(
                driver_key.clone(),
                ProviderListRow {
                    id: default_instance
                        .map(|instance| instance.instance_id().as_str().to_string())
                        .unwrap_or_else(|| driver_key.clone()),
                    driver: driver_key,
                    kind: provider_kind(&runtime.driver).to_string(),
                    display_name: default_instance.and_then(|i| i.config.display_name.clone()),
                    version: runtime
                        .version
                        .clone()
                        .or_else(|| status.and_then(|snapshot| snapshot.version.clone())),
                    enabled: default_instance
                        .map(|instance| instance.config.enabled)
                        .unwrap_or(false),
                    status: status
                        .map(|snapshot| health_label(snapshot.state))
                        .unwrap_or("installed")
                        .to_string(),
                    connectivity: status
                        .map(|snapshot| connectivity_label(snapshot.connectivity_status()))
                        .unwrap_or("unverified")
                        .to_string(),
                    runtime: Some(ProviderRuntimeView::from_record(runtime)),
                },
            );
        }

        for (driver_key, group) in instances_by_driver {
            if rows.contains_key(&driver_key) {
                continue;
            }
            let Some(default_instance) = default_instance(&group) else {
                continue;
            };
            let status = status_by_instance
                .get(default_instance.instance_id().as_str())
                .copied();
            rows.insert(
                driver_key.clone(),
                ProviderListRow {
                    id: default_instance.instance_id().as_str().to_string(),
                    driver: driver_key,
                    kind: provider_kind(default_instance.driver()).to_string(),
                    display_name: default_instance.config.display_name.clone(),
                    version: status.and_then(|snapshot| snapshot.version.clone()),
                    enabled: default_instance.config.enabled,
                    status: status
                        .map(|snapshot| health_label(snapshot.state))
                        .unwrap_or("installed")
                        .to_string(),
                    connectivity: status
                        .map(|snapshot| connectivity_label(snapshot.connectivity_status()))
                        .unwrap_or("unverified")
                        .to_string(),
                    runtime: None,
                },
            );
        }

        let rows = rows
            .into_values()
            .filter(|row| {
                kind.map(|filter| row.kind == filter.as_str())
                    .unwrap_or(true)
                    && (!enabled_only || (row.enabled && row.runtime.is_some()))
            })
            .collect();

        Self { rows }
    }
}

/// Prefers an enabled instance, falling back to the lexicographically first one.
fn default_instance<'a>(
    group: &[&'a ProviderInstanceRecord],
) -> Option<&'a ProviderInstanceRecord> {
    group
        .iter()
        .copied()
        .find(|instance| instance.config.enabled)
        .or_else(|| group.first().copied())
}

impl Renderable for ProviderListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.rows.is_empty() {
            writeln!(w, "No provider runtimes matched.")?;
            return writeln!(
                w,
                "{}",
                kit::hint_line("run 'aiwc provider market list' to find installable ACP agents")
            );
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &[
                "ID", "DRIVER", "KIND", "VERSION", "FORM", "ENABLED", "STATUS",
            ],
        );
        for row in &self.rows {
            let (form, source) = row
                .runtime
                .as_ref()
                .map(|runtime| {
                    (
                        runtime.form.clone().unwrap_or_else(|| "—".to_string()),
                        runtime.source.clone(),
                    )
                })
                .unwrap_or_else(|| ("—".to_string(), "missing".to_string()));
            table.add_row(vec![
                comfy_table::Cell::new(&row.id),
                comfy_table::Cell::new(&row.driver),
                comfy_table::Cell::new(&row.kind),
                comfy_table::Cell::new(row.version.clone().unwrap_or_else(|| "—".to_string())),
                comfy_table::Cell::new(format!("{form} ({source})")),
                comfy_table::Cell::new(if row.enabled { "yes" } else { "no" }),
                kit::status_cell(&row.status, status_tone(&row.status)),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "Total: {} provider rows", self.rows.len())?;
        let next = self
            .rows
            .first()
            .map(|row| format!("aiwc provider inspect {}", row.id))
            .unwrap_or_else(|| "aiwc provider market list".to_string());
        writeln!(w, "{}", kit::hint_line(&next))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "providers": self.rows.iter().map(|row| json!({
                "id": row.id,
                "driver": row.driver,
                "kind": row.kind,
                "displayName": row.display_name,
                "version": row.version,
                "enabled": row.enabled,
                "status": row.status,
                "connectivity": row.connectivity,
                "runtime": runtime_json(row.runtime.as_ref()),
            })).collect::<Vec<_>>(),
        })
    }
}

pub(crate) fn status_tone(status: &str) -> kit::Tone {
    match status {
        "ready" => kit::Tone::Ok,
        "warning" => kit::Tone::Warn,
        "error" => kit::Tone::Error,
        _ => kit::Tone::Neutral,
    }
}

// ---- provider inspect ------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDetailViewModel {
    pub id: String,
    pub driver: String,
    pub kind: String,
    pub display_name: Option<String>,
    pub enabled: bool,
    pub status: String,
    pub connectivity: String,
    pub auth_status: String,
    pub installed: bool,
    pub version: Option<String>,
    pub account_identifier: Option<String>,
    pub models_retained: bool,
    pub cooldown_until: Option<String>,
    pub runtime: Option<ProviderRuntimeView>,
    pub capabilities: Vec<String>,
    pub models: Vec<ProviderModelView>,
}

impl ProviderDetailViewModel {
    pub fn from_parts(
        id: String,
        instance: Option<&ProviderInstanceRecord>,
        runtime: Option<&ProviderRuntimeRecord>,
        status: Option<&ProviderStatusSnapshot>,
        models: Vec<ModelDescriptor>,
    ) -> Self {
        let driver = instance
            .map(|record| agent_providers::acp_market::effective_runtime_driver(&record.config))
            .or_else(|| status.map(|snapshot| snapshot.driver.clone()))
            .or_else(|| runtime.map(|record| record.driver.clone()))
            .unwrap_or_else(|| DriverKind::Custom(id.clone()));
        Self {
            id,
            kind: provider_kind(&driver).to_string(),
            driver: driver.as_str().to_string(),
            display_name: status
                .and_then(|snapshot| snapshot.display_name.clone())
                .or_else(|| instance.and_then(|record| record.config.display_name.clone())),
            enabled: instance
                .map(|record| record.config.enabled)
                .unwrap_or(false),
            status: status
                .map(|snapshot| health_label(snapshot.state))
                .unwrap_or_else(|| {
                    if runtime.is_some() {
                        "installed"
                    } else {
                        "uninstalled"
                    }
                })
                .to_string(),
            connectivity: status
                .map(|snapshot| connectivity_label(snapshot.connectivity_status()))
                .unwrap_or("unverified")
                .to_string(),
            auth_status: status
                .map(|snapshot| auth_label(snapshot.auth_status))
                .unwrap_or("unknown")
                .to_string(),
            installed: runtime.is_some()
                || instance
                    .and_then(|record| record.config.binary_override_path.as_ref())
                    .is_some(),
            version: status
                .and_then(|snapshot| snapshot.version.clone())
                .or_else(|| runtime.and_then(|record| record.version.clone())),
            account_identifier: status
                .and_then(|snapshot| snapshot.account_identifier.clone())
                .or_else(|| instance.and_then(|record| record.config.account_identifier.clone())),
            models_retained: status.is_some_and(|snapshot| snapshot.models_retained),
            cooldown_until: status
                .and_then(|snapshot| snapshot.cooldown_until.map(|at| at.to_rfc3339())),
            runtime: runtime.map(ProviderRuntimeView::from_record),
            capabilities: enabled_capabilities(status),
            models: models
                .iter()
                .map(ProviderModelView::from_descriptor)
                .collect(),
        }
    }
}

impl Renderable for ProviderDetailViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "Provider `{}`", self.id)?;
        let mut rows: Vec<(&str, String)> = vec![
            ("Driver", self.driver.clone()),
            ("Kind", self.kind.clone()),
            (
                "Display name",
                self.display_name.clone().unwrap_or_else(|| "—".to_string()),
            ),
            (
                "Enabled",
                if self.enabled { "yes" } else { "no" }.to_string(),
            ),
            ("Status", self.status.clone()),
            ("Connectivity", self.connectivity.clone()),
            ("Auth", self.auth_status.clone()),
            (
                "Installed",
                if self.installed { "yes" } else { "no" }.to_string(),
            ),
            (
                "Version",
                self.version.clone().unwrap_or_else(|| "—".to_string()),
            ),
        ];
        if let Some(account) = &self.account_identifier {
            rows.push(("Account", account.clone()));
        }
        if let Some(runtime) = &self.runtime {
            rows.push((
                "Runtime",
                format!(
                    "{} / {}",
                    runtime.form.clone().unwrap_or_else(|| "path".to_string()),
                    runtime.source
                ),
            ));
            if let Some(path) = &runtime.path {
                rows.push(("Path", path.clone()));
            }
        } else {
            rows.push(("Runtime", "not installed".to_string()));
        }
        rows.push((
            "Capabilities",
            if self.capabilities.is_empty() {
                "none reported".to_string()
            } else {
                self.capabilities.join(", ")
            },
        ));
        for (label, value) in rows {
            writeln!(w, "  {label:<13}{value}")?;
        }
        writeln!(w, "  Models ({})", self.models.len())?;
        if self.models.is_empty() {
            writeln!(w, "    (none cached yet)")?;
        }
        for model in &self.models {
            let marker = if model.is_default { " *default" } else { "" };
            writeln!(w, "    - {} ({}){marker}", model.slug, model.name)?;
        }
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc provider models {}", self.id))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "id": self.id,
            "driver": self.driver,
            "kind": self.kind,
            "displayName": self.display_name,
            "enabled": self.enabled,
            "status": self.status,
            "connectivity": self.connectivity,
            "authStatus": self.auth_status,
            "installed": self.installed,
            "version": self.version,
            "accountIdentifier": self.account_identifier,
            "modelsRetained": self.models_retained,
            "cooldownUntil": self.cooldown_until,
            "runtime": runtime_json(self.runtime.as_ref()),
            "capabilities": self.capabilities,
            "models": models_json(&self.models),
        })
    }
}

#[cfg(test)]
#[path = "provider_test_support.rs"]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
