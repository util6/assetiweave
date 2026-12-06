//! `aiwc provider market` 的双模式视图（#381）。
//!
//! 目录与刷新两个返回结构：条目投影只保留脚本需要的稳定字段，分发形态按主机
//! 可用性标注 `available`，人类模式给紧凑表格 + 可照抄的安装命令。

use super::provider::distribution_label;
use crate::render::core::{OutputContext, Renderable};
use crate::render::kit;
use agent_providers::{AcpMarketCatalog, AcpMarketEntry};
use plugin_manager::UpdateStatus;
use serde_json::{json, Value};
use std::io::{self, Write};

// ---- ACP marketplace -------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketDistributionView {
    pub kind: String,
    pub available: bool,
    pub package: Option<String>,
    pub archive: Option<String>,
    pub platforms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketEntryView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub installed: bool,
    pub managed: bool,
    pub local_version: Option<String>,
    pub update: &'static str,
    pub distributions: Vec<MarketDistributionView>,
}

impl MarketEntryView {
    pub fn from_entry(entry: &AcpMarketEntry) -> Self {
        Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            description: entry.description.clone(),
            installed: entry.installed,
            managed: entry.managed,
            local_version: entry.local_version.clone(),
            update: update_label(entry.update.as_ref()),
            distributions: entry
                .distributions
                .iter()
                .map(|form| MarketDistributionView {
                    kind: distribution_label(form.kind).to_string(),
                    available: form.platform_matched,
                    package: form.package.clone(),
                    archive: form.archive.clone(),
                    platforms: form.available_platforms.clone(),
                })
                .collect(),
        }
    }

    fn forms_label(&self) -> String {
        let forms: Vec<String> = self
            .distributions
            .iter()
            .filter(|form| form.available)
            .map(|form| form.kind.clone())
            .collect();
        if forms.is_empty() {
            "none".to_string()
        } else {
            forms.join(",")
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "description": self.description,
            "installed": self.installed,
            "managed": self.managed,
            "localVersion": self.local_version,
            "update": self.update,
            "distributions": self.distributions.iter().map(|form| json!({
                "kind": form.kind,
                "available": form.available,
                "package": form.package,
                "archive": form.archive,
                "platforms": form.platforms,
            })).collect::<Vec<_>>(),
        })
    }
}

fn update_label(status: Option<&UpdateStatus>) -> &'static str {
    match status {
        None => "unknown",
        Some(UpdateStatus::UpToDate) => "up_to_date",
        Some(UpdateStatus::UpdateAvailable { .. }) => "update_available",
        Some(UpdateStatus::AheadOfRemote { .. }) => "ahead_of_remote",
        Some(UpdateStatus::Offline { .. }) => "offline",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketListViewModel {
    pub source: String,
    pub offline: bool,
    pub fetched_at: String,
    pub notice: Option<String>,
    pub entries: Vec<MarketEntryView>,
}

impl MarketListViewModel {
    /// `offline` records that the caller forced the cached snapshot, because a
    /// locally served cache still reports `remote` provenance upstream.
    pub fn from_catalog(catalog: &AcpMarketCatalog, offline: bool) -> Self {
        Self {
            source: catalog.source.as_str().to_string(),
            offline: catalog.is_offline() || offline,
            fetched_at: catalog.fetched_at.to_rfc3339(),
            notice: catalog.notice.clone(),
            entries: catalog
                .entries
                .iter()
                .map(MarketEntryView::from_entry)
                .collect(),
        }
    }

    /// Applies the `--query` / `--distribution` filters over the projected rows.
    pub fn filtered(mut self, query: Option<&str>, distribution: Option<&str>) -> Self {
        if let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) {
            let needle = query.to_lowercase();
            self.entries.retain(|entry| {
                entry.id.to_lowercase().contains(&needle)
                    || entry.name.to_lowercase().contains(&needle)
                    || entry.description.to_lowercase().contains(&needle)
            });
        }
        if let Some(form) = distribution {
            self.entries.retain(|entry| {
                entry
                    .distributions
                    .iter()
                    .any(|d| d.kind == form && d.available)
            });
        }
        self
    }
}

impl Renderable for MarketListViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "ACP market: {} snapshot fetched {}",
            self.source, self.fetched_at
        )?;
        if let Some(notice) = &self.notice {
            writeln!(w, "Note: {notice}")?;
        }
        if self.entries.is_empty() {
            writeln!(w, "No marketplace entries matched.")?;
            return writeln!(
                w,
                "{}",
                kit::hint_line("run 'aiwc provider market refresh --yes' to re-fetch the registry")
            );
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["ID", "VERSION", "INSTALLED", "UPDATE", "FORMS"],
        );
        for entry in &self.entries {
            table.add_row(vec![
                comfy_table::Cell::new(&entry.id),
                comfy_table::Cell::new(&entry.version),
                comfy_table::Cell::new(match (&entry.installed, &entry.local_version) {
                    (true, Some(local)) => format!("yes ({local})"),
                    (true, None) => "yes".to_string(),
                    _ => "no".to_string(),
                }),
                kit::status_cell(entry.update, update_tone(entry.update)),
                comfy_table::Cell::new(entry.forms_label()),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(w, "Total: {} marketplace entries", self.entries.len())?;
        let next = self
            .entries
            .first()
            .map(|entry| format!("aiwc provider install {} --dry-run", entry.id))
            .unwrap_or_else(|| "aiwc provider market refresh --yes".to_string());
        writeln!(w, "{}", kit::hint_line(&next))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "source": self.source,
            "offline": self.offline,
            "fetchedAt": self.fetched_at,
            "count": self.entries.len(),
            "notice": self.notice,
            "entries": self.entries.iter().map(MarketEntryView::to_json).collect::<Vec<_>>(),
        })
    }
}

fn update_tone(update: &str) -> kit::Tone {
    match update {
        "up_to_date" => kit::Tone::Ok,
        "update_available" => kit::Tone::Warn,
        "offline" => kit::Tone::Neutral,
        _ => kit::Tone::Neutral,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketEntryViewModel {
    pub entry: MarketEntryView,
}

impl Renderable for MarketEntryViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        let entry = &self.entry;
        writeln!(w, "ACP market entry `{}` ({})", entry.id, entry.name)?;
        writeln!(w, "  Version        {}", entry.version)?;
        writeln!(
            w,
            "  Installed      {}",
            entry
                .local_version
                .clone()
                .unwrap_or_else(|| "no".to_string())
        )?;
        writeln!(
            w,
            "  Managed        {}",
            if entry.managed { "yes" } else { "no" }
        )?;
        writeln!(w, "  Update         {}", entry.update)?;
        writeln!(w, "  Description    {}", entry.description)?;
        writeln!(w, "  Distributions")?;
        for form in &entry.distributions {
            let detail = form
                .package
                .clone()
                .or_else(|| form.archive.clone())
                .unwrap_or_else(|| "—".to_string());
            let availability = if form.available {
                ""
            } else {
                " (not for this host)"
            };
            writeln!(w, "    - {:<7}{detail}{availability}", form.kind)?;
        }
        writeln!(
            w,
            "{}",
            kit::hint_line(&format!("aiwc provider install {} --dry-run", entry.id))
        )
    }

    fn to_json_data(&self) -> Value {
        json!({ "entry": self.entry.to_json() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketRefreshViewModel {
    pub refreshed_at: String,
    pub source: String,
    pub offline: bool,
    pub count: usize,
    pub notice: Option<String>,
}

impl MarketRefreshViewModel {
    pub fn from_catalog(catalog: &AcpMarketCatalog) -> Self {
        Self {
            refreshed_at: catalog.fetched_at.to_rfc3339(),
            source: catalog.source.as_str().to_string(),
            offline: catalog.is_offline(),
            count: catalog.entries.len(),
            notice: catalog.notice.clone(),
        }
    }
}

impl Renderable for MarketRefreshViewModel {
    fn render_human(&self, w: &mut dyn Write, _ctx: &OutputContext) -> io::Result<()> {
        writeln!(
            w,
            "Refreshed ACP market catalog: {} entries from {} at {}",
            self.count, self.source, self.refreshed_at
        )?;
        if let Some(notice) = &self.notice {
            writeln!(w, "Note: {notice}")?;
        }
        writeln!(w, "{}", kit::hint_line("aiwc provider market list"))
    }

    fn to_json_data(&self) -> Value {
        json!({
            "refreshedAt": self.refreshed_at,
            "source": self.source,
            "offline": self.offline,
            "count": self.count,
            "notice": self.notice,
        })
    }
}

#[cfg(test)]
#[path = "provider_market_tests.rs"]
mod tests;
