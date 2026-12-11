use crate::args::conversation::{
    ConversationAdapterCommands, ConversationArgs, ConversationCardCommands, ConversationCommands,
    ConversationDataCommands,
};
use crate::error::CliError;
use crate::render::{
    self, CommandOutput, ConversationSessionsViewModel, LastSyncView, OutputRenderer,
};
use crate::service::conversation_presync::{is_web_scope_adapter, ConversationSyncStatus};
use crate::service::CliService;
use crate::view_models::{AdapterToggleViewModel, AdapterUpgradeViewModel};
use anyhow::Result;

pub async fn handle_conversation(args: ConversationArgs, renderer: &OutputRenderer) -> Result<()> {
    let format = renderer.format();
    let service = CliService::bootstrap().await?;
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
            let presync = service
                .presync_conversations_for_list(l.no_sync, l.adapter.as_deref())
                .await;
            if let Some(warning) = presync.warning.as_deref() {
                eprintln!("Warning: {warning}");
            }

            let sessions = service.list_conversation_sessions(&l, since).await?;
            let watermarks = service.memory_session_watermark_index().await?;
            let last_sync =
                resolve_last_sync_view(&service, l.adapter.as_deref(), presync.status).await?;
            let vm = ConversationSessionsViewModel::new(
                &sessions,
                window_desc,
                &watermarks,
                last_sync,
                presync.status,
                presync.warning,
            );
            renderer.emit(CommandOutput::structured(vm))?;
        }
        ConversationCommands::Outline(o) => {
            if let Some(ref layer_id) = o.layer {
                if asset_core::backend::domain::conversations::find_layer(layer_id).is_none() {
                    let available =
                        asset_core::backend::domain::conversations::available_layer_ids()
                            .join(", ");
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
            render::render_json_value(&outline);
        }
        ConversationCommands::Card(c) => match c.command {
            ConversationCardCommands::Get(g) => {
                let card = match service.conversation().get_card(g.card_id.clone()).await {
                    Ok(card) => card,
                    Err(err) => {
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
                    if card.content.ends_with('\n') {
                        print!("{}", card.content);
                    } else {
                        println!("{}", card.content);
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
                let params = asset_core::application::ConversationAdapterWorkspaceUpgradeParams {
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
            ConversationAdapterCommands::Enable(e) => {
                render_adapter_toggle(&service, e.adapter_id, true, renderer).await?;
            }
            ConversationAdapterCommands::Disable(d) => {
                render_adapter_toggle(&service, d.adapter_id, false, renderer).await?;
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
        },
    }
    Ok(())
}

/// 折叠表尾 `Last sync:` 的三态（Table 展示与 JSON `meta` 同源取值）。
///
/// 判定顺序：
/// 1. `--adapter` 指向 web 适配器 → `WebScope`（展示 `—`，绝不展示 `never`）；
/// 2. 本次 `--no-sync` → `Never`（本次运行没有同步事实，作用域时间留空）；
/// 3. 否则查当前作用域最近一次成功同步时间：有 → `At`，无 → `Never`。
async fn resolve_last_sync_view(
    service: &CliService,
    adapter: Option<&str>,
    status: ConversationSyncStatus,
) -> Result<LastSyncView> {
    if let Some(adapter_id) = adapter {
        let adapters = service.list_conversation_adapters().await?;
        if is_web_scope_adapter(&adapters, adapter_id) {
            return Ok(LastSyncView::WebScope);
        }
    }
    if status == ConversationSyncStatus::Skipped {
        return Ok(LastSyncView::Never);
    }
    match service.conversation_last_sync_at(adapter).await? {
        Some(at) => Ok(LastSyncView::At(at)),
        None => Ok(LastSyncView::Never),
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
