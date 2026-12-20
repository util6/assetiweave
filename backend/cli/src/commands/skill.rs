use super::skill_group;
use crate::args::asset::AssetCommands;
use crate::args::skill::{
    SkillBuiltinCommands, SkillCommands, SkillGroupCommands, SkillRemoteCommands,
};
use crate::args::{asset::AssetArgs, skill::SkillArgs, OutputFormat};
use crate::error::CliError;
use crate::render::core::CommandOutput;
use crate::render::{self, OutputRenderer};
use crate::service::skill::SkillListQuery;
use crate::service::skill_mounts::SkillMountsQuery;
use crate::service::CliService;
use anyhow::Result;

pub async fn handle_skill(
    args: SkillArgs,
    service: Option<&CliService>,
    renderer: &OutputRenderer,
) -> Result<()> {
    let format = renderer.format();
    match args.command {
        SkillCommands::Builtin(b) => match b.command {
            SkillBuiltinCommands::List => {
                let skills = asset_core::application::list_builtin_skills();
                render::render_builtin_skills(&skills, format);
                return Ok(());
            }
            SkillBuiltinCommands::Read(r) => {
                return handle_skill_read(&r.name);
            }
        },
        SkillCommands::Read(r) => {
            return handle_skill_read(&r.name);
        }
        _ => {}
    }

    let service = service.expect("service must be bootstrapped for non-static skill command");
    match args.command {
        SkillCommands::Builtin(_) | SkillCommands::Read(_) => unreachable!(),
        SkillCommands::List(list) => {
            let query = SkillListQuery {
                sources: list.source,
                group: list.group,
                origin: list.origin.map(|filter| filter.source_origin()),
                query: list.query,
            };
            let view = service.list_skill_view(query).await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Mount(m) => {
            let view = service
                .mount_skills(m.skill_refs, m.profile, m.dry_run)
                .await?;
            if let Some(err) = view.failure_error() {
                return Err(err.into());
            }
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Unmount(u) => {
            let view = service
                .unmount_skills(u.skill_refs, u.profile, u.all, u.yes, u.dry_run)
                .await?;
            if let Some(err) = view.failure_error() {
                return Err(err.into());
            }
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Mounts(m) => {
            let view = service
                .list_skill_mounts_view(SkillMountsQuery {
                    profile_refs: m.profile,
                    skill_refs: m.skill,
                    group_refs: m.group,
                    issues_only: m.issues_only,
                    refresh: m.refresh,
                })
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Backup(b) => {
            let view = service.backup_skills(b.skill_refs).await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Import(i) => {
            let res = service.import_skill(i.from, i.name, i.dry_run).await?;
            render::render_json_value(&res);
        }
        SkillCommands::Delete(d) => {
            let view = service
                .delete_skill(d.asset_ref, d.profile, d.dry_run, d.yes, d.unmount)
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Group(g) => match g.command {
            SkillGroupCommands::List(list) => {
                skill_group::handle_group_list(list, service, renderer).await?
            }
            SkillGroupCommands::Show(show) => {
                skill_group::handle_group_show(show, service, renderer).await?
            }
            SkillGroupCommands::Create(create) => {
                skill_group::handle_group_create(create, service, renderer).await?
            }
            SkillGroupCommands::Update(update) => {
                skill_group::handle_group_update(update, service, renderer).await?
            }
            SkillGroupCommands::Delete(delete) => {
                skill_group::handle_group_delete(delete, service, renderer).await?
            }
            SkillGroupCommands::Mount(m) => {
                let view = service
                    .mount_skill_groups(m.group_refs, m.profile, m.dry_run)
                    .await?;
                if let Some(err) = view.failure_error() {
                    return Err(err.into());
                }
                renderer.emit(CommandOutput::structured(view))?;
            }
            SkillGroupCommands::Unmount(u) => {
                let view = service
                    .unmount_skill_groups(u.group_refs, u.profile, u.yes, u.dry_run)
                    .await?;
                if let Some(err) = view.failure_error() {
                    return Err(err.into());
                }
                renderer.emit(CommandOutput::structured(view))?;
            }
            SkillGroupCommands::Switch(s) => {
                skill_group::handle_group_switch(s, service, renderer).await?
            }
            SkillGroupCommands::Member(member) => {
                skill_group::handle_group_member(member, service, renderer).await?
            }
        },
        SkillCommands::Search(s) => {
            let res = service.search_skills(s.query, s.provider, s.limit).await?;
            render::render_json_value(&res);
        }
        SkillCommands::Acquire(a) => {
            let params = asset_core::application::SkillAcquireParams {
                url: a.url,
                branch: a.branch,
                path: a.path,
                name: a.name,
                dry_run: a.dry_run,
                yes: a.yes,
            };
            let res = service.acquire_skill(params).await?;
            render::render_json_value(&res);
        }
        SkillCommands::Remote(r) => match r.command {
            SkillRemoteCommands::List => {
                let res = service.list_skill_remote_sources().await?;
                render::render_json_value(&res);
            }
            SkillRemoteCommands::Check => {
                let res = service.check_skill_remote_sources(None).await?;
                render::render_json_value(&res);
            }
        },
        SkillCommands::Reconcile(r) => {
            let view = service.reconcile_skills(r.target, r.dry_run).await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Doctor => {
            let view = service.doctor_skills().await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
        SkillCommands::Rehydrate(r) => {
            let mode = if r.lock_sha {
                asset_core::domain::RehydrateMode::CommitSha
            } else {
                r.mode.into_domain()
            };
            let view = service
                .rehydrate_skills(r.source, mode, !r.no_reconcile, r.dry_run)
                .await?;
            renderer.emit(CommandOutput::structured(view))?;
        }
    }
    Ok(())
}

pub async fn handle_asset(
    args: AssetArgs,
    service: &CliService,
    format: OutputFormat,
) -> Result<()> {
    match args.command {
        AssetCommands::List(l) => {
            let assets = service.list_assets(l.kind).await?;
            render::render_assets(&assets, format);
        }
    }
    Ok(())
}

fn handle_skill_read(name: &str) -> Result<()> {
    let markdown = asset_core::application::get_builtin_skill_markdown(name)
        .ok_or_else(|| CliError::skill_not_found(name))?;
    if markdown.ends_with('\n') {
        print!("{}", markdown);
    } else {
        println!("{}", markdown);
    }
    Ok(())
}
