use crate::args::conversation::{
    ConversationAdapterCommands, ConversationArgs, ConversationCardCommands, ConversationCommands,
    ConversationDataCommands,
};
use crate::error::CliError;
use crate::render::{
    self, CommandOutput, ConversationSessionsViewModel, LastSyncView, OutputRenderer,
};
use crate::service::conversation_presync::adapter_is_web_scope;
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
            let last_sync = resolve_last_sync_view(&service, l.adapter.as_deref()).await;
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
/// `last_sync_at` 的语义是「当前作用域内最近一次**成功** session 同步的记录时间」，
/// 与本次是否执行同步**无关**——所以 `--no-sync` 也要照常读它，否则用户昨天同步过、
/// 今天为了翻页加 `--no-sync` 就会看到假的 `never`。
///
/// **永不失败**：适配器表或游标表读失败（`SQLITE_BUSY` / 锁竞争）时降级为
/// [`LastSyncView::Never`] 并往 stderr 打一行提示，绝不把整条 `list` 拖成 exit 1——
/// spec #422 要求「无论何种同步状态，均继续执行会话列表查询并以退出码 0 正常返回」。
async fn resolve_last_sync_view(service: &CliService, adapter: Option<&str>) -> LastSyncView {
    let adapters = match adapter {
        // 只有带 `--adapter` 时才需要适配器表（判定 web 作用域）；省掉一次无谓查询。
        Some(_) => service
            .list_conversation_adapters()
            .await
            .map_err(|error| format!("{error:#}")),
        None => Ok(Vec::new()),
    };
    let last_sync = service
        .conversation_last_sync_at(adapter)
        .await
        .map_err(|error| format!("{error:#}"));

    let (view, notice) = fold_last_sync_view(adapter, adapters, last_sync);
    if let Some(notice) = notice {
        eprintln!("Warning: {notice}");
    }
    view
}

/// [`resolve_last_sync_view`] 的纯函数内核（便于单测：不碰 IO，直接喂 `Result`）。
///
/// 判定顺序：
/// 1. `--adapter` 指向 web 适配器 → `WebScope`（展示 `—`，绝不展示 `never`）；
/// 2. 否则看当前作用域最近一次成功同步时间：有 → `At`，无 → `Never`。
///
/// 任一读取失败都不返回错误，只降级 + 提示：
/// - 适配器表读失败 → 无法判定 web 作用域，按「非 web」继续；
/// - 游标读失败 → `Never`（`Last sync: never` 会误导，所以提示里点名是读失败）。
fn fold_last_sync_view(
    adapter: Option<&str>,
    adapters: Result<Vec<asset_core::domain::conversations::ConversationAdapter>, String>,
    last_sync: Result<Option<String>, String>,
) -> (LastSyncView, Option<String>) {
    let mut notice: Option<String> = None;
    if let Some(adapter_id) = adapter {
        match adapters {
            Ok(adapters) => {
                if adapter_is_web_scope(&adapters, adapter_id) {
                    return (LastSyncView::WebScope, None);
                }
            }
            Err(error) => {
                notice = Some(one_line(format!(
                    "could not read conversation adapters ({error}); assuming a non-web scope for the Last sync line"
                )));
            }
        }
    }
    match last_sync {
        Ok(Some(at)) => (LastSyncView::At(at), notice),
        Ok(None) => (LastSyncView::Never, notice),
        Err(error) => {
            let read_failure = one_line(format!("could not read the last sync time ({error})"));
            let combined = match notice {
                Some(notice) => Some(one_line(format!("{notice}; {read_failure}"))),
                None => Some(read_failure),
            };
            (LastSyncView::Never, combined)
        }
    }
}

/// 把可能带换行的错误文本折成一行（stderr 上的一条提示必须是单行）。
fn one_line(text: String) -> String {
    crate::text::single_line_truncated(&text, 200, "…")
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

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;
