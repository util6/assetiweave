//! `aiwc provider` 命令处理层（#381）。
//!
//! 只做编排：解析参数 → 调 `service::provider` → 选一个实现了 `Renderable` 的
//! 视图 → 统一由 [`OutputRenderer`] 发射。错误一律 `CliError`，退出码语义统一。

use crate::args::provider::{ProviderArgs, ProviderCommands, ProviderMarketCommands};
use crate::error::CliError;
use crate::render::core::CommandOutput;
use crate::render::OutputRenderer;
use crate::service::provider::{InstallPlan, ProviderOperations, UninstallPlan};
use crate::service::CliService;
use crate::view_models::provider::distribution_label;
use crate::view_models::{
    MarketEntryView, MarketEntryViewModel, MarketListViewModel, MarketRefreshViewModel,
    ProviderDetailViewModel, ProviderInstallViewModel, ProviderRuntimeView,
    ProviderToggleViewModel, ProviderUninstallViewModel,
};
use anyhow::Result;

pub async fn handle_provider(args: ProviderArgs, renderer: &OutputRenderer) -> Result<()> {
    let service = CliService::bootstrap().await?;
    let ops = service.provider();
    match args.command {
        ProviderCommands::List(list) => {
            let view = ops
                .list(list.enabled, list.kind)
                .await
                .map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        ProviderCommands::Inspect(inspect) => {
            let view: ProviderDetailViewModel =
                ops.inspect(&inspect.id).await.map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        ProviderCommands::Market(market) => match market.command {
            ProviderMarketCommands::List(list) => {
                let catalog = ops
                    .market_catalog(list.offline)
                    .await
                    .map_err(anyhow::Error::new)?;
                let view = MarketListViewModel::from_catalog(&catalog, list.offline).filtered(
                    list.query.as_deref(),
                    list.distribution.map(|form| form.as_str()),
                );
                renderer.emit(CommandOutput::structured(view))?;
            }
            ProviderMarketCommands::Inspect(inspect) => {
                let entry = ops
                    .market_entry(&inspect.id)
                    .await
                    .map_err(anyhow::Error::new)?;
                renderer.emit(CommandOutput::structured(MarketEntryViewModel {
                    entry: MarketEntryView::from_entry(&entry),
                }))?;
            }
            ProviderMarketCommands::Refresh(refresh) => {
                if !refresh.yes {
                    return Err(confirmation("aiwc provider market refresh --yes"));
                }
                let catalog = ops.refresh_market().await.map_err(anyhow::Error::new)?;
                renderer.emit(CommandOutput::structured(
                    MarketRefreshViewModel::from_catalog(&catalog),
                ))?;
            }
        },
        ProviderCommands::Install(install) => {
            let plan = ops
                .plan_install(&install.id, install.distribution, install.version.clone())
                .await
                .map_err(anyhow::Error::new)?;
            run_install(
                &ops,
                plan,
                install.yes,
                install.dry_run,
                install.preview_token,
                renderer,
            )
            .await?;
        }
        ProviderCommands::Upgrade(upgrade) => {
            let plan = ops
                .plan_upgrade(&upgrade.id, upgrade.distribution, upgrade.version.clone())
                .await
                .map_err(anyhow::Error::new)?;
            run_install(
                &ops,
                plan,
                upgrade.yes,
                upgrade.dry_run,
                upgrade.preview_token,
                renderer,
            )
            .await?;
        }
        ProviderCommands::Uninstall(uninstall) => {
            let plan = ops
                .plan_uninstall(&uninstall.id)
                .await
                .map_err(anyhow::Error::new)?;
            run_uninstall(
                &ops,
                plan,
                uninstall.yes,
                uninstall.dry_run,
                uninstall.preview_token,
                renderer,
            )
            .await?;
        }
        ProviderCommands::Enable(enable) => {
            let view: ProviderToggleViewModel = ops
                .set_enabled(&enable.id, true)
                .await
                .map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        ProviderCommands::Disable(disable) => {
            let view: ProviderToggleViewModel = ops
                .set_enabled(&disable.id, false)
                .await
                .map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        ProviderCommands::Check(check) => {
            let view = ops
                .check(check.id.as_deref(), check.deep)
                .await
                .map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        ProviderCommands::Models(models) => {
            let view = ops
                .models(&models.id, models.refresh)
                .await
                .map_err(anyhow::Error::new)?;
            renderer.emit(CommandOutput::structured(view))?;
        }
    }
    Ok(())
}

/// Preview-or-apply for install/upgrade: `--dry-run` always wins, otherwise the
/// write only happens with an explicit `--yes`.
async fn run_install(
    ops: &ProviderOperations<'_>,
    plan: InstallPlan,
    yes: bool,
    dry_run: bool,
    preview_token: Option<String>,
    renderer: &OutputRenderer,
) -> Result<()> {
    let token = plan.preview_token();
    let apply = should_apply(yes, dry_run, preview_token.as_deref(), &token, &plan.id)?;
    let runtime = if apply {
        let record = ops.apply_install(&plan).await.map_err(anyhow::Error::new)?;
        Some(ProviderRuntimeView::from_record(&record))
    } else {
        None
    };
    renderer.emit(CommandOutput::structured(ProviderInstallViewModel {
        action: plan.action,
        applied: apply,
        id: plan.id,
        driver: plan.driver.as_str().to_string(),
        version: plan.version,
        distribution: distribution_label(plan.distribution).to_string(),
        source: plan.source,
        preview_token: token,
        runtime,
    }))?;
    Ok(())
}

async fn run_uninstall(
    ops: &ProviderOperations<'_>,
    plan: UninstallPlan,
    yes: bool,
    dry_run: bool,
    preview_token: Option<String>,
    renderer: &OutputRenderer,
) -> Result<()> {
    let token = plan.preview_token();
    let apply = should_apply(yes, dry_run, preview_token.as_deref(), &token, &plan.id)?;
    if apply {
        ops.apply_uninstall(&plan)
            .await
            .map_err(anyhow::Error::new)?;
    }
    renderer.emit(CommandOutput::structured(ProviderUninstallViewModel {
        applied: apply,
        id: plan.id,
        driver: plan.driver.as_str().to_string(),
        managed_dir: plan.managed_dir,
        enabled_instances: plan.enabled_instances,
        preview_token: token,
    }))?;
    Ok(())
}

fn should_apply(
    yes: bool,
    dry_run: bool,
    supplied_token: Option<&str>,
    actual_token: &str,
    id: &str,
) -> Result<bool> {
    let apply = yes && !dry_run;
    if !apply {
        return Ok(false);
    }
    let Some(expected) = supplied_token else {
        return Ok(true);
    };
    if expected == actual_token {
        return Ok(true);
    }
    Err(CliError::new_with_hint(
        "PREVIEW_MISMATCH",
        format!("preview token '{expected}' no longer matches '{id}'"),
        format!("re-run the preview and apply the fresh token '{actual_token}'"),
    )
    .into())
}

fn confirmation(next: &str) -> anyhow::Error {
    CliError::new_with_hint(
        "CONFIRMATION_REQUIRED",
        "this command writes to the control plane and needs an explicit confirmation",
        format!("run '{next}'"),
    )
    .into()
}
