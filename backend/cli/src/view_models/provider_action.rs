//! 安装 / 升级 / 卸载 / 启停 / 探活 / 模型清单的双模式视图（#381）。
//!
//! 统一口径：预览态与生效态共用一个结构，靠 `applied` 区分；人类模式永远给出
//! 下一步可照抄命令，JSON 模式字段稳定、不带任何提示噪音。

use super::provider::{
    auth_label, connectivity_label, context_label, health_label, models_json, runtime_json,
    status_tone, ProviderModelView, ProviderRuntimeView,
};
use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use crate::service::provider_plan::PlanAction;
use agent_contracts::{DriverKind, ModelDescriptor, ProviderStatusSnapshot};
use serde_json::{json, Value};
use std::io::{self, Write};

// ---- install / upgrade / uninstall ----------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderInstallViewModel {
    pub action: PlanAction,
    pub applied: bool,
    pub id: String,
    pub driver: String,
    pub version: String,
    pub distribution: String,
    pub source: Option<String>,
    pub preview_token: String,
    pub runtime: Option<ProviderRuntimeView>,
}

impl Renderable for ProviderInstallViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        if self.applied {
            writeln!(
                w,
                "{} provider runtime `{}` {} ({})",
                verb(self.action),
                self.driver,
                self.version,
                self.distribution
            )?;
            if let Some(runtime) = &self.runtime {
                if let Some(path) = &runtime.path {
                    writeln!(w, "  Installed at {path}")?;
                }
            }
            return writeln!(
                w,
                "{}",
                kit::hint_line(&format!("aiwc provider check {}", self.id))
            );
        }
        writeln!(w, "{} plan (dry run)", title(self.action))?;
        writeln!(w, "  ID           {}", self.id)?;
        writeln!(w, "  Driver       {}", self.driver)?;
        writeln!(w, "  Version      {}", self.version)?;
        writeln!(w, "  Distribution {}", self.distribution)?;
        if let Some(source) = &self.source {
            writeln!(w, "  Source       {source}")?;
        }
        writeln!(w, "  Preview token {}", self.preview_token)?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!(
                "aiwc provider {} {} --yes --preview-token {}",
                self.action.as_str(),
                self.id,
                self.preview_token
            ))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "action": self.action.as_str(),
            "dryRun": !self.applied,
            "applied": self.applied,
            "id": self.id,
            "driver": self.driver,
            "version": self.version,
            "distribution": self.distribution,
            "source": self.source,
            "previewToken": self.preview_token,
            "runtime": runtime_json(self.runtime.as_ref()),
        })
    }
}

fn verb(action: PlanAction) -> &'static str {
    match action {
        PlanAction::Upgrade => "Upgraded",
        PlanAction::Install => "Installed",
    }
}

fn title(action: PlanAction) -> &'static str {
    match action {
        PlanAction::Upgrade => "Provider upgrade",
        PlanAction::Install => "Provider install",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderUninstallViewModel {
    pub applied: bool,
    pub id: String,
    pub driver: String,
    pub managed_dir: Option<String>,
    pub enabled_instances: u64,
    pub preview_token: String,
}

impl Renderable for ProviderUninstallViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        if self.applied {
            writeln!(w, "Removed provider runtime `{}`", self.driver)?;
            if let Some(dir) = &self.managed_dir {
                writeln!(w, "  Deleted {dir}")?;
            }
            return writeln!(w, "{}", kit::hint_line("aiwc provider list"));
        }
        writeln!(w, "Provider uninstall plan (dry run)")?;
        writeln!(w, "  ID                {}", self.id)?;
        writeln!(w, "  Driver            {}", self.driver)?;
        writeln!(
            w,
            "  Managed dir       {}",
            self.managed_dir.clone().unwrap_or_else(|| "—".to_string())
        )?;
        writeln!(w, "  Enabled instances {}", self.enabled_instances)?;
        writeln!(w, "  Preview token     {}", self.preview_token)?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!(
                "aiwc provider uninstall {} --yes --preview-token {}",
                self.id, self.preview_token
            ))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "action": "uninstall",
            "dryRun": !self.applied,
            "applied": self.applied,
            "id": self.id,
            "driver": self.driver,
            "managedDir": self.managed_dir,
            "enabledInstances": self.enabled_instances,
            "previewToken": self.preview_token,
        })
    }
}

// ---- enable / disable ------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderToggleViewModel {
    pub id: String,
    pub driver: String,
    pub enabled: bool,
    pub status: String,
}

impl ProviderToggleViewModel {
    pub fn from_status(snapshot: &ProviderStatusSnapshot) -> Self {
        Self {
            id: snapshot.instance_id.as_str().to_string(),
            driver: snapshot.driver.as_str().to_string(),
            enabled: snapshot.enabled,
            status: health_label(snapshot.state).to_string(),
        }
    }
}

impl Renderable for ProviderToggleViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "{} provider instance `{}` (driver: {}, status: {})",
            if self.enabled { "Enabled" } else { "Disabled" },
            self.id,
            self.driver,
            self.status
        )?;
        let hint = if self.enabled {
            format!("aiwc provider check {}", self.id)
        } else {
            format!("aiwc provider inspect {}", self.id)
        };
        writeln!(w, "{}", kit::hint_line(&hint))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "id": self.id,
            "driver": self.driver,
            "enabled": self.enabled,
            "status": self.status,
        })
    }
}

// ---- check ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCheckItemView {
    pub id: String,
    pub driver: String,
    pub status: String,
    pub connectivity: String,
    pub auth_status: String,
    pub installed: bool,
    pub version: Option<String>,
    pub models_retained: bool,
    pub cooldown_until: Option<String>,
    pub error_code: Option<String>,
    pub message: Option<String>,
}

impl ProviderCheckItemView {
    fn from_snapshot(snapshot: &ProviderStatusSnapshot) -> Self {
        Self {
            id: snapshot.instance_id.as_str().to_string(),
            driver: snapshot.driver.as_str().to_string(),
            status: health_label(snapshot.state).to_string(),
            connectivity: connectivity_label(snapshot.connectivity_status()).to_string(),
            auth_status: auth_label(snapshot.auth_status).to_string(),
            installed: snapshot.installed,
            version: snapshot.version.clone(),
            models_retained: snapshot.models_retained,
            cooldown_until: snapshot.cooldown_until.map(|at| at.to_rfc3339()),
            error_code: snapshot.error_code.clone(),
            message: snapshot.message.clone(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "driver": self.driver,
            "status": self.status,
            "connectivity": self.connectivity,
            "authStatus": self.auth_status,
            "installed": self.installed,
            "version": self.version,
            "modelsRetained": self.models_retained,
            "cooldownUntil": self.cooldown_until,
            "errorCode": self.error_code,
            "message": self.message,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCheckViewModel {
    /// `passive` or `active` (`--deep`).
    pub mode: &'static str,
    pub items: Vec<ProviderCheckItemView>,
}

impl ProviderCheckViewModel {
    pub fn from_snapshots(mode: &'static str, snapshots: &[ProviderStatusSnapshot]) -> Self {
        Self {
            mode,
            items: snapshots
                .iter()
                .map(ProviderCheckItemView::from_snapshot)
                .collect(),
        }
    }

    fn healthy(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.connectivity == "connected")
            .count()
    }
}

impl Renderable for ProviderCheckViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.items.is_empty() {
            writeln!(w, "No provider instances to probe.")?;
            return writeln!(w, "{}", kit::hint_line("aiwc provider list --enabled"));
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["ID", "DRIVER", "STATUS", "AUTH", "VERSION", "DETAIL"],
        );
        for item in &self.items {
            let detail = item
                .error_code
                .clone()
                .or_else(|| item.message.clone())
                .unwrap_or_else(|| "—".to_string());
            table.add_row(vec![
                comfy_table::Cell::new(&item.id),
                comfy_table::Cell::new(&item.driver),
                kit::status_cell(&item.status, status_tone(&item.status)),
                comfy_table::Cell::new(&item.auth_status),
                comfy_table::Cell::new(item.version.clone().unwrap_or_else(|| "—".to_string())),
                comfy_table::Cell::new(detail),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(
            w,
            "Probe mode: {}. Healthy: {}/{}",
            self.mode,
            self.healthy(),
            self.items.len()
        )?;
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc provider check {} --deep", self.items[0].id))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "mode": self.mode,
            "checked": self.items.len(),
            "healthy": self.healthy(),
            "items": self.items.iter().map(ProviderCheckItemView::to_json).collect::<Vec<_>>(),
        })
    }
}

// ---- models ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderModelsViewModel {
    pub id: String,
    pub driver: String,
    /// `cache` (default) or `probe` (`--refresh`).
    pub source: &'static str,
    pub connectivity: String,
    pub models_retained: bool,
    pub models: Vec<ProviderModelView>,
}

impl ProviderModelsViewModel {
    #[cfg(test)]
    pub fn from_parts(
        id: String,
        driver: &DriverKind,
        source: &'static str,
        models: Vec<ModelDescriptor>,
    ) -> Self {
        Self::from_parts_with_status(id, driver, source, "unverified", false, models)
    }

    pub fn from_parts_with_status(
        id: String,
        driver: &DriverKind,
        source: &'static str,
        connectivity: &str,
        models_retained: bool,
        models: Vec<ModelDescriptor>,
    ) -> Self {
        Self {
            id,
            driver: driver.as_str().to_string(),
            source,
            connectivity: connectivity.to_string(),
            models_retained,
            models: models
                .iter()
                .map(ProviderModelView::from_descriptor)
                .collect(),
        }
    }
}

impl Renderable for ProviderModelsViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.models.is_empty() {
            writeln!(w, "No models known for provider `{}`.", self.id)?;
            return writeln!(
                w,
                "{}",
                kit::hint_line(&format!("aiwc provider models {} --refresh", self.id))
            );
        }
        let mut table = kit::table(ctx);
        kit::header(&mut table, &["SLUG", "NAME", "DEFAULT", "CONTEXT"]);
        for model in &self.models {
            table.add_row(vec![
                comfy_table::Cell::new(&model.slug),
                comfy_table::Cell::new(&model.name),
                if model.is_default {
                    kit::status_cell("yes", kit::Tone::Ok)
                } else {
                    comfy_table::Cell::new("no")
                },
                comfy_table::Cell::new(context_label(model.context_window)),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(
            w,
            "Total: {} models (source: {}, connectivity: {})",
            self.models.len(),
            self.source,
            self.connectivity
        )?;
        if self.models_retained {
            writeln!(
                w,
                "Warning: showing retained historical model cache; live refresh has not succeeded."
            )?;
        }
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc provider inspect {}", self.id))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({
            "id": self.id,
            "driver": self.driver,
            "source": self.source,
            "connectivity": self.connectivity,
            "modelsRetained": self.models_retained,
            "count": self.models.len(),
            "models": models_json(&self.models),
        })
    }
}

#[cfg(test)]
#[path = "provider_action_tests.rs"]
mod tests;
