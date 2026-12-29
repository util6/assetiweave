#[path = "memory_commit.rs"]
mod memory_commit;

use crate::args::memory::{
    MemoryArgs, MemoryCommand, MemoryProjectCommand, MemoryRecentCommand, MemoryStateCommand,
    MemoryStatusArgs, MemoryWatermarkCommand,
};
use crate::args::OutputFormat;
use crate::render;
use crate::service::CliService;
use anyhow::Result;
use asset_service::memory::NodeStatus;

pub async fn handle_memory(
    args: MemoryArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    match args.command {
        MemoryCommand::Recent(r) => match r.command {
            MemoryRecentCommand::Get(g) => {
                let params = asset_service::memory::MemoryRecentQueryParams {
                    window: g
                        .time
                        .resolve()
                        .map_err(|err| *err)?
                        .map(|window| window.canonical()),
                    since: None,
                    until: None,
                    all: g.all,
                };
                let res = service.memory().get_recent_snapshot(params).await?;
                render::render_memory_markdown_view(&res, format);
            }
        },
        MemoryCommand::Project(p) => match p.command {
            MemoryProjectCommand::Get(g) => {
                let project_path = if g.current_project {
                    std::env::current_dir()
                        .ok()
                        .map(|p| p.to_string_lossy().to_string())
                } else {
                    g.project_path
                };
                let project_path = project_path.ok_or_else(|| {
                    anyhow::anyhow!(
                        "project path is required (provide <project_path> or use --current-project)"
                    )
                })?;
                let res = service.memory().get_project(project_path).await?;
                render::render_memory_markdown_view(&res, format);
            }
        },
        MemoryCommand::State(s) => match s.command {
            MemoryStateCommand::Get(g) => {
                let project = if g.current_project {
                    std::env::current_dir()
                        .ok()
                        .map(|p| p.to_string_lossy().to_string())
                } else {
                    g.project
                };
                let res = service.memory().get_state(project).await?;
                if g.raw {
                    println!("{}", serde_json::to_string_pretty(&res)?);
                } else {
                    render::render_json_value(&res);
                }
            }
        },
        MemoryCommand::Generate(g) => {
            let mut resolved_sessions = Vec::with_capacity(g.sessions.len());
            for raw in &g.sessions {
                let resolved = service.memory().resolve_session_id(raw).await;
                if !resolved.trim().is_empty() {
                    resolved_sessions.push(resolved);
                }
            }
            let output = service
                .app_service()
                .ai_orchestration()
                .run_memory_cognition(asset_service::ai_orchestration::MemoryCognitionInput {
                    project_slug: g.project,
                    session_ids: (!resolved_sessions.is_empty()).then_some(resolved_sessions),
                    no_sync: g.no_sync,
                    max_sessions_per_batch: None,
                    dry_run: g.dry_run,
                    trigger_kind: Some(asset_service::ai_orchestration::RunTriggerKind::Cli),
                    ..Default::default()
                })
                .await?;
            let all_failed = output.batches_failed > 0 && output.batches_succeeded == 0;
            match format {
                OutputFormat::Json => {
                    if !all_failed {
                        println!("{}", serde_json::to_string_pretty(&output)?);
                    }
                }
                OutputFormat::Table => {
                    println!(
                        "dry_run={} projects={} sessions={} batches={}/{} failed={} cancelled={} commits={} watermarks={}",
                        output.dry_run,
                        output.projects_scanned,
                        output.sessions_discovered,
                        output.batches_succeeded,
                        output.batches_planned,
                        output.batches_failed,
                        output.batches_cancelled,
                        output.commits_applied,
                        output.watermarks_advanced,
                    );
                }
            }
            if all_failed {
                return Err(crate::error::CliError::new(
                    "MEMORY_GENERATION_FAILED",
                    format!(
                        "memory generation failed for all {} batch(es) (run_id={})",
                        output.batches_failed,
                        output.run_id.as_deref().unwrap_or("-")
                    ),
                )
                .into());
            }
        }
        MemoryCommand::Status(st) => {
            handle_status(st, service, format).await?;
        }
        MemoryCommand::Commit(c) => {
            memory_commit::handle_commit(*c, service, format).await?;
        }
        MemoryCommand::Watermark(w) => match w.command {
            MemoryWatermarkCommand::Check(chk) => {
                let res = service
                    .memory()
                    .check_watermark(&chk.project, &chk.session_id)
                    .await?;
                render::render_json_value(&res);
            }
            MemoryWatermarkCommand::Advance(adv) => {
                let res = service
                    .memory()
                    .advance_watermark(&adv.project, &adv.session_id, adv.turn)
                    .await?;
                render::render_json_value(&res);
            }
            MemoryWatermarkCommand::Reset(rst) => {
                let res = if let Some(session_id) = rst.session.as_deref() {
                    service.memory().reset_session_watermark(session_id).await?
                } else {
                    service
                        .memory()
                        .reset_watermarks(rst.project.as_deref())
                        .await?
                };
                render::render_json_value(&res);
            }
        },
    }
    Ok(())
}

async fn handle_status(
    st: MemoryStatusArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    let status: NodeStatus = st.status.parse().map_err(|e| anyhow::anyhow!("{e}"))?;
    if status == NodeStatus::Continued {
        anyhow::bail!("node status 'continued' is deprecated and cannot be set; only unexplored, completed, and dismissed are allowed");
    }
    let project_slug = st.project.as_deref().map(|p| {
        if p.contains('/') || p.contains('\\') {
            asset_service::memory::project_path_to_slug(p)
        } else {
            p.to_string()
        }
    });
    let res = service
        .memory()
        .update_node_status(&st.node_id, status, project_slug.as_deref())
        .await?;

    match format {
        OutputFormat::Json => render::render_json_value(&serde_json::to_value(&res)?),
        OutputFormat::Table => {
            let mut table = comfy_table::Table::new();
            table.load_preset(comfy_table::presets::UTF8_FULL);
            table.set_header(vec![
                "Node ID",
                "Status",
                "Summary",
                "Turn Started At",
                "Updated At",
            ]);
            let started = res.turn_started_at.as_deref().unwrap_or("-");
            table.add_row(vec![
                &res.id,
                res.status.as_str(),
                &res.summary,
                started,
                &res.updated_at,
            ]);
            println!("{table}");
        }
    }
    Ok(())
}
