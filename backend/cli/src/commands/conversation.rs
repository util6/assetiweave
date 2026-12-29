use crate::args::conversation::{
    ConversationAdapterCommands, ConversationArgs, ConversationCardCommands, ConversationCommands,
    ConversationDataCommands,
};
use crate::args::OutputFormat;
use crate::error::CliError;
use crate::render::{
    self, CommandOutput, ConversationSessionsViewModel, LastSyncView, OutputRenderer,
};
use crate::service::CliService;
use crate::view_models::{AdapterToggleViewModel, AdapterUpgradeViewModel};
use anyhow::Result;

pub async fn handle_conversation(
    args: ConversationArgs,
    service: Option<&CliService>,
    renderer: &OutputRenderer,
) -> Result<()> {
    let format = renderer.format();
    if let ConversationCommands::Adapter(a) = &args.command {
        match &a.command {
            ConversationAdapterCommands::Scaffold(s) => {
                return handle_adapter_scaffold(s, format);
            }
            ConversationAdapterCommands::Test(t) => {
                return handle_adapter_test(t, format).await;
            }
            _ => {}
        }
    }
    let service =
        service.expect("service must be bootstrapped for non-static conversation command");
    match args.command {
        ConversationCommands::Search(s) => {
            let query = match s.query {
                Some(ref q) if !q.trim().is_empty() => q.trim().to_string(),
                _ => return Err(CliError::search_query_required().into()),
            };
            let since = s
                .time
                .resolve()
                .map_err(|err| *err)?
                .map(|window| window.since(chrono::Utc::now()).to_rfc3339());
            let res = service
                .search_conversations(crate::service::ConversationSearchCliRequest {
                    query,
                    kinds: s.kinds,
                    semantic_roles: s.semantic_roles,
                    include_answers: s.include_answers,
                    limit: s.limit,
                    offset: s.offset,
                    since,
                    until: None,
                    timeline: s.timeline,
                })
                .await
                .map_err(|err| {
                    CliError::new_with_hint(
                        "INVALID_PARAMETER",
                        format!("{err:#}"),
                        "run 'aiwc conversation search --query <QUERY>' or 'aiwc conversation list'",
                    )
                })?;
            render::render_conversation_search(&res, format);
        }
        ConversationCommands::List(l) => {
            let window = l.time.resolve().map_err(|err| *err)?;
            let since = window
                .as_ref()
                .map(|window| window.since(chrono::Utc::now()).to_rfc3339());
            let window_desc = window.as_ref().map(|window| window.describe());

            // 前置轻量增量同步：先把本地新增会话拉进库，再列举。任何失败都降级为
            // 单行告警并继续列举，退出码保持 0（#422）。
            // 仅 Table 模式向 stderr 打印 `Warning:`；JSON 模式通过 `meta.sync.warning`
            // 暴露，保持 stderr 干净。
            let presync = service
                .presync_conversations_for_list(l.no_sync, l.adapter.as_deref())
                .await;
            if format == OutputFormat::Table {
                if let Some(warning) = presync.warning.as_deref() {
                    eprintln!("Warning: {warning}");
                }
            }

            let sessions = service.list_conversation_sessions(&l, since).await?;
            let watermarks = service.memory_session_watermark_index().await?;
            let last_sync = resolve_last_sync_view(service, l.adapter.as_deref(), format).await;
            let vm = ConversationSessionsViewModel::new(
                &sessions,
                window_desc,
                &watermarks,
                last_sync,
                presync,
            );
            renderer.emit(CommandOutput::structured(vm))?;
        }
        ConversationCommands::Outline(o) => {
            if let Some(ref layer_id) = o.layer {
                if asset_service::conversations::find_layer(layer_id).is_none() {
                    let available = asset_service::conversations::available_layer_ids().join(", ");
                    return Err(CliError::new_with_hint(
                        "INVALID_LAYER",
                        format!("Unknown layer '{layer_id}'. Available layers: {available}"),
                        format!("pass one of: {available}"),
                    )
                    .into());
                }
            }
            let outline = match service
                .conversation()
                .get_outlines(o.ids.clone(), o.detail_level(), o.layer.clone())
                .await
            {
                Ok(outline) => outline,
                Err(err) => {
                    let mapped = CliError::from_anyhow(&err);
                    if mapped.code == "AMBIGUOUS_ID" || mapped.code == "INVALID_PARAMETER" {
                        return Err(mapped.into());
                    }
                    let full_err = format!("{err:#}");
                    if full_err.contains("not found")
                        || full_err.contains("NotFound")
                        || full_err.contains("no session")
                    {
                        let id_label = if o.ids.len() == 1 {
                            o.ids[0].clone()
                        } else {
                            o.ids.join(", ")
                        };
                        return Err(CliError::outline_not_found(&id_label).into());
                    } else {
                        return Err(CliError::new_with_hint(
                            "OUTLINE_FAILED",
                            full_err,
                            "run 'aiwc conversation list'",
                        )
                        .into());
                    }
                }
            };
            render::render_compact_json_value(&outline);
        }
        ConversationCommands::Card(c) => match c.command {
            ConversationCardCommands::Get(g) => {
                let card = match service.conversation().get_card(g.card_id.clone()).await {
                    Ok(card) => card,
                    Err(err) => {
                        let mapped = CliError::from_anyhow(&err);
                        if mapped.code == "AMBIGUOUS_ID" || mapped.code == "INVALID_PARAMETER" {
                            return Err(mapped.into());
                        }
                        let full_err = format!("{err:#}");
                        if full_err.contains("not found") || full_err.contains("NotFound") {
                            return Err(CliError::card_not_found(&g.card_id).into());
                        } else {
                            return Err(CliError::new_with_hint(
                                "CARD_FAILED",
                                full_err,
                                "run 'aiwc conversation outline' or 'aiwc conversation search'",
                            )
                            .into());
                        }
                    }
                };
                if g.raw {
                    let limited = crate::policy_gate::limit_policy_output(card.content);
                    if limited.ends_with('\n') {
                        print!("{limited}");
                    } else {
                        println!("{limited}");
                    }
                } else {
                    render::render_ok_json(&card);
                }
            }
        },
        ConversationCommands::Sync(s) => {
            let res = match service.conversation().sync_conversations(&s).await {
                Ok(res) => res,
                Err(err) => {
                    let full_err = format!("{err:#}");
                    if let Some(ref adapter_id) = s.adapter {
                        if full_err.contains("not found") || full_err.contains("NotFound") {
                            return Err(CliError::adapter_not_found(adapter_id).into());
                        }
                    }
                    return Err(CliError::new_with_hint(
                        "SYNC_FAILED",
                        full_err,
                        "run 'aiwc conversation adapter list' or 'aiwc conversation list'",
                    )
                    .into());
                }
            };
            render::render_conversation_sync(&res, format);
        }
        ConversationCommands::Adapter(a) => match a.command {
            ConversationAdapterCommands::List => {
                let adapters = service.list_conversation_adapters().await?;
                render::render_conversation_adapters(&adapters, format);
            }
            ConversationAdapterCommands::Inspect(i) => {
                let res = match service
                    .conversation()
                    .inspect_adapter(i.adapter_id.clone())
                    .await
                {
                    Ok(res) => res,
                    Err(err) => {
                        let full_err = format!("{err:#}");
                        if full_err.contains("not found") || full_err.contains("NotFound") {
                            return Err(CliError::adapter_not_found(&i.adapter_id).into());
                        } else {
                            return Err(CliError::new_with_hint(
                                "ADAPTER_FAILED",
                                full_err,
                                "run 'aiwc conversation adapter list'",
                            )
                            .into());
                        }
                    }
                };
                render::render_json_value(&res);
            }
            ConversationAdapterCommands::Upgrade(u) => {
                let params =
                    asset_service::conversations::ConversationAdapterWorkspaceUpgradeParams {
                        package_dir: u.package_dir,
                        source_dir: u.source_dir,
                        developer: u.developer,
                        dry_run: u.dry_run,
                        yes: u.yes,
                    };
                let res = match service
                    .conversation()
                    .upgrade_adapter_workspace(params)
                    .await
                {
                    Ok(res) => res,
                    Err(err) => return Err(CliError::from_anyhow(&err).into()),
                };
                let model = AdapterUpgradeViewModel::from_value(&res);
                renderer.emit(CommandOutput::structured(model))?;
            }
            ConversationAdapterCommands::Unregister(u) => {
                if !u.dry_run && !u.yes {
                    return Err(CliError::new_with_hint(
                        "CONFIRMATION_REQUIRED",
                        "conversation adapter unregister requires --yes or --dry-run",
                        "pass --yes to confirm or --dry-run to preview",
                    )
                    .into());
                }
                let res = service
                    .conversation()
                    .unregister_adapter(u.adapter_id, u.dry_run, u.yes)
                    .await?;
                render::render_json_value(&res);
            }
            ConversationAdapterCommands::Scaffold(_) | ConversationAdapterCommands::Test(_) => {
                unreachable!()
            }
            ConversationAdapterCommands::Enable(e) => {
                render_adapter_toggle(service, e.adapter_id, true, renderer).await?;
            }
            ConversationAdapterCommands::Disable(d) => {
                render_adapter_toggle(service, d.adapter_id, false, renderer).await?;
            }
        },
        ConversationCommands::Data(d) => match d.command {
            ConversationDataCommands::Audit(a) => {
                let res = service
                    .conversation()
                    .audit_data(a.source, a.record_kind)
                    .await?;
                render::render_conversation_data_audit(&res, format);
            }
            ConversationDataCommands::Repair(r) => {
                let res = service
                    .conversation()
                    .repair_data(r.source, r.record_kind, r.dry_run, r.resync, r.yes)
                    .await?;
                render::render_json_value(&res);
            }
            ConversationDataCommands::Rollback(rb) => {
                let res = service
                    .conversation()
                    .rollback_data(rb.backup_path, rb.dry_run, rb.yes)
                    .await?;
                render::render_json_value(&res);
            }
            ConversationDataCommands::Compact(c) => {
                let res = service
                    .conversation()
                    .compact_database_space(c.health_only, c.yes)
                    .await?;
                render::render_json_value(&res);
            }
            ConversationDataCommands::Candidates(c) => {
                let res = service.conversation().list_cleanup_candidates(&c).await?;
                render::render_conversation_cleanup_candidates(&res, format);
            }
            ConversationDataCommands::Cleanup(c) => {
                let res = service.conversation().cleanup_conversations(&c).await?;
                render::render_conversation_cleanup(&res, format);
            }
            ConversationDataCommands::Merge(m) => {
                let res = match service.conversation().merge_conversation_database(&m).await {
                    Ok(res) => res,
                    Err(err) => return Err(CliError::from_anyhow(&err).into()),
                };
                render::render_conversation_merge(&res, format);
            }
        },
    }
    Ok(())
}

/// 折叠表尾 `Last sync:` 的两态（Table 展示与 JSON `meta` 同源取值）。
///
/// `last_sync_at` 的语义是「当前作用域内最近一次**成功** session 同步的记录时间」，
/// 与本次是否执行同步**无关**——所以 `--no-sync` 也要照常读它，否则用户昨天同步过、
/// 今天为了翻页加 `--no-sync` 就会看到假的 `never`。
///
/// **永不失败**：游标表读失败（`SQLITE_BUSY` / 锁竞争）时降级为 [`LastSyncView::Never`]，
/// Table 模式向 stderr 打一行提示，JSON 模式记入进程日志并保持 stderr 干净，绝不把
/// 整条 `list` 拖成 exit 1——spec #422 要求「无论何种同步状态，均继续执行会话列表查询并以退出码 0 正常返回」。
async fn resolve_last_sync_view(
    service: &CliService,
    adapter: Option<&str>,
    format: OutputFormat,
) -> LastSyncView {
    let last_sync = service
        .conversation_last_sync_at(adapter)
        .await
        .map_err(|error| format!("{error:#}"));

    let (view, notice) = fold_last_sync_view(last_sync);
    if let Some(notice) = notice {
        if format == OutputFormat::Table {
            eprintln!("Warning: {notice}");
        } else {
            tracing::warn!(error = %notice, "conversation list: failed to read last sync time");
        }
    }
    view
}

/// [`resolve_last_sync_view`] 的纯函数内核（便于单测：不碰 IO，直接喂 `Result`）。
fn fold_last_sync_view(
    last_sync: Result<Option<String>, String>,
) -> (LastSyncView, Option<String>) {
    match last_sync {
        Ok(Some(at)) => (LastSyncView::At(at), None),
        Ok(None) => (LastSyncView::Never, None),
        Err(error) => {
            let notice = crate::text::single_line_truncated(
                &format!("could not read the last sync time ({error})"),
                200,
                "…",
            );
            (LastSyncView::Never, Some(notice))
        }
    }
}

/// Enable/disable share one path: update SQLite `plugin_enablements`, then
/// render the exact state the backend persisted (never an optimistic local guess).
async fn render_adapter_toggle(
    service: &CliService,
    adapter_id: String,
    enabled: bool,
    renderer: &OutputRenderer,
) -> Result<()> {
    let state = service
        .conversation()
        .set_adapter_enabled(adapter_id, enabled)
        .await
        .map_err(|err| CliError::from_anyhow(&err))?;
    renderer.emit(CommandOutput::structured(
        AdapterToggleViewModel::from_enablement(state),
    ))?;
    Ok(())
}

fn handle_adapter_scaffold(
    args: &crate::args::conversation::ConversationAdapterScaffoldArgs,
    format: OutputFormat,
) -> Result<()> {
    let kind = match args.kind.as_str() {
        "driver" => asset_service::conversations::ConversationAdapterPluginKind::Driver,
        "wrapper" => asset_service::conversations::ConversationAdapterPluginKind::Wrapper,
        other => {
            return Err(CliError::new_with_hint(
                "INVALID_PARAMETER",
                format!("unsupported plugin kind: {other}"),
                "pass --kind driver or --kind wrapper",
            )
            .into());
        }
    };
    let result = asset_service::conversations::scaffold_external_adapter(
        asset_service::conversations::ExternalAdapterScaffoldParams {
            directory: args.dir.clone(),
            id: args.id.clone(),
            name: args.name.clone(),
            kind: Some(kind),
            wraps: args.wraps.clone(),
            runtime_type: None,
            runtime_entry: None,
            runtime_version: None,
            dry_run: args.dry_run,
        },
    )
    .map_err(|err| {
        CliError::new_with_hint(
            "SCAFFOLD_FAILED",
            err.to_string(),
            "check --kind, --id, --name, --dir, and --wraps arguments",
        )
    })?;
    if format == OutputFormat::Json {
        render::render_ok_json(&result);
    } else {
        let mode = if result.dry_run { "dry-run" } else { "created" };
        println!("Adapter scaffold ({mode}, {}): {}", args.kind, args.id);
        println!("  Manifest: {}", result.manifest_path);
        println!("  Package:  {}", result.export_request_fixture_path);
        println!("  Entry:    {}", result.export_response_fixture_path);
        println!("  Fixture:  {}", result.request_fixture_path);
        if !result.dry_run {
            println!(
                "Next: aiwc conversation adapter test {} --source {} --json",
                args.dir, result.request_fixture_path
            );
        }
    }
    Ok(())
}

async fn handle_adapter_test(
    args: &crate::args::conversation::ConversationAdapterTestArgs,
    format: OutputFormat,
) -> Result<()> {
    use std::io::Write as _;
    let params = asset_service::conversations::AdapterSelfTestParams {
        plugin_dir: std::path::PathBuf::from(&args.plugin_dir),
        source: args.source.as_ref().map(std::path::PathBuf::from),
        session_id: args.session_id.clone(),
        cleaning_dir: None,
        timeout: None,
    };
    let report = tokio::task::spawn_blocking(move || {
        asset_service::conversations::run_embedded_js_self_test(params)
    })
    .await
    .map_err(|err| CliError::new("SELF_TEST_JOIN_ERROR", format!("{err}")))?;

    if args.json || format == OutputFormat::Json {
        let json = serde_json::to_string_pretty(&report)?;
        println!("{json}");
        let _ = std::io::stdout().flush();
        if !report.ok {
            std::process::exit(1);
        }
        return Ok(());
    }

    if report.ok {
        println!(
            "PASS {} ({}): {}",
            report.adapter_id.as_deref().unwrap_or("plugin"),
            report.kind.as_deref().unwrap_or("driver"),
            report.message
        );
        println!("  Stages: {}", report.stages_passed.join(" -> "));
        if report.session_count > 0 || report.turn_count > 0 {
            println!(
                "  Stats:  {} session(s), {} turn(s), {} part(s)",
                report.session_count, report.turn_count, report.part_count
            );
        }
        if !report.card_kinds_seen.is_empty() {
            println!("  Cards:  {}", report.card_kinds_seen.join(", "));
        }
        for warn in &report.warnings {
            println!("  Warn:   {warn}");
        }
        return Ok(());
    }

    println!(
        "FAIL [{} / {}]: {}",
        report.stage, report.code, report.message
    );
    if let Some(file_hint) = report.file_hint.as_deref() {
        println!("  File:       {file_hint}");
    }
    if let Some(suggestion) = report.suggestion.as_deref() {
        println!("  Suggestion: {suggestion}");
    }
    if let Some(stack) = report.stack.as_deref() {
        println!("  Stack:\n{stack}");
    }
    let _ = std::io::stdout().flush();
    std::process::exit(1);
}

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;
