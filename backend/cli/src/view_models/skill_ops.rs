//! Dual-mode view models for `aiwc skill reconcile`, `doctor`, and `rehydrate` (#481).

use crate::render::core::{OutputContext, Renderable};
use crate::render::kit::{self, Tone};
use crate::view_models::profile::deployment_strategy_label;
use asset_service::skills::{RehydrateResult, SkillDoctorReport, TargetReconcileResult};
use comfy_table::Cell;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillReconcileViewModel {
    pub dry_run: bool,
    pub target_count: usize,
    pub changed_count: usize,
    pub applied_count: usize,
    pub removed_count: usize,
    pub results: Vec<TargetReconcileResult>,
}

impl SkillReconcileViewModel {
    pub fn from_results(dry_run: bool, results: Vec<TargetReconcileResult>) -> Self {
        let target_count = results.len();
        let changed_count = results.iter().filter(|item| item.changed).count();
        let applied_count = results.iter().map(|item| item.applied_count).sum();
        let removed_count = results.iter().map(|item| item.removed_count).sum();
        Self {
            dry_run,
            target_count,
            changed_count,
            applied_count,
            removed_count,
            results,
        }
    }
}

impl Renderable for SkillReconcileViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        if self.results.is_empty() {
            return writeln!(w, "No matching enabled targets to reconcile.");
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &[
                "Target",
                "Strategy",
                "Changed",
                "Applied",
                "Removed",
                "Conflicts",
            ],
        );
        for item in &self.results {
            table.add_row(vec![
                Cell::new(&item.target_id),
                Cell::new(deployment_strategy_label(item.strategy)),
                if item.changed {
                    kit::status_cell(
                        if self.dry_run { "would_change" } else { "yes" },
                        Tone::Warn,
                    )
                } else {
                    kit::status_cell("no", Tone::Ok)
                },
                Cell::new(item.applied_count.to_string()),
                Cell::new(item.removed_count.to_string()),
                Cell::new(item.skipped_conflicts.len().to_string()),
            ]);
        }
        writeln!(w, "{table}")?;
        writeln!(
            w,
            "\nTargets: {} | Changed: {} | Applied: {} | Removed: {}{}",
            self.target_count,
            self.changed_count,
            self.applied_count,
            self.removed_count,
            if self.dry_run { " (dry-run)" } else { "" }
        )
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDoctorViewModel {
    pub report: SkillDoctorReport,
}

impl Renderable for SkillDoctorViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let report = &self.report;
        writeln!(
            w,
            "Skill Doctor: {} (targets={}, sources={}, skills={}, errors={}, warnings={})",
            if report.healthy {
                "HEALTHY"
            } else {
                "ISSUES FOUND"
            },
            report.checked_targets,
            report.checked_sources,
            report.checked_skills,
            report.error_count,
            report.warning_count
        )?;
        if report.issues.is_empty() {
            return writeln!(w, "No issues detected.");
        }
        let mut table = kit::table(ctx);
        kit::header(
            &mut table,
            &["Severity", "Category", "Message", "Remediation"],
        );
        for issue in &report.issues {
            let sev_cell = if issue.severity == "error" {
                kit::status_cell("error", Tone::Error)
            } else {
                kit::status_cell("warning", Tone::Warn)
            };
            table.add_row(vec![
                sev_cell,
                Cell::new(&issue.category),
                Cell::new(&issue.message),
                Cell::new(&issue.remediation),
            ]);
        }
        writeln!(w, "{table}")
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.report).unwrap_or(Value::Null)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRehydrateViewModel {
    pub result: RehydrateResult,
}

impl Renderable for SkillRehydrateViewModel {
    fn render_human(&self, w: &mut dyn Write, ctx: &OutputContext) -> io::Result<()> {
        let result = &self.result;
        if !result.sources.is_empty() {
            let mut table = kit::table(ctx);
            kit::header(
                &mut table,
                &["Source", "Action", "Commit", "Root Path", "Error"],
            );
            for src in &result.sources {
                let action_cell = match src.action.as_str() {
                    "cloned" => kit::status_cell(&src.action, Tone::Ok),
                    "failed" => kit::status_cell(&src.action, Tone::Error),
                    "would_clone" | "skipped_no_remote" => {
                        kit::status_cell(&src.action, Tone::Warn)
                    }
                    _ => Cell::new(&src.action),
                };
                table.add_row(vec![
                    Cell::new(&src.source_name),
                    action_cell,
                    Cell::new(
                        src.checked_out_sha
                            .as_deref()
                            .map(kit::short_hash)
                            .unwrap_or_else(|| "—".to_string()),
                    ),
                    Cell::new(&src.root_path),
                    Cell::new(src.error.as_deref().unwrap_or("—")),
                ]);
            }
            writeln!(w, "{table}")?;
        }
        writeln!(
            w,
            "Rehydrate complete (sources={}, upstreams={}, rescanned_skills={}, reconciled_targets={}{})",
            result.sources.len(),
            result.upstreams.len(),
            result.rescanned_skill_count,
            result.reconcile_results.len(),
            if result.dry_run { ", dry-run" } else { "" }
        )
    }

    fn to_json_data(&self) -> Value {
        serde_json::to_value(&self.result).unwrap_or(Value::Null)
    }
}
