//! `aiwc skill group` 生命周期与成员编排命令处理（#468）。
//!
//! 处理器只负责读取可选 stdin、组装服务输入并发射结构化双模式输出；
//! 持久化与同名冲突检测全部由 `AppService` / `CliService` 完成。
#![allow(clippy::result_large_err)]

use crate::args::skill::{
    SkillGroupCreateArgs, SkillGroupDeleteArgs, SkillGroupListArgs, SkillGroupMemberAddArgs,
    SkillGroupMemberArgs, SkillGroupMemberCommands, SkillGroupMemberRemoveArgs,
    SkillGroupMemberSetArgs, SkillGroupRuleArgs, SkillGroupShowArgs, SkillGroupSwitchArgs,
    SkillGroupUpdateArgs,
};
use crate::error::CliError;
use crate::render::core::CommandOutput;
use crate::render::OutputRenderer;
use crate::service::skill_group::{
    SkillGroupCreateInput, SkillGroupMemberAddInput, SkillGroupMemberRemoveInput,
    SkillGroupMemberSetInput, SkillGroupRulesInput, SkillGroupRulesPatchInput,
    SkillGroupUpdateInput,
};
use crate::service::CliService;
use anyhow::Result;

pub async fn handle_group_list(
    args: SkillGroupListArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .list_skill_group_views(args.profile.as_deref())
        .await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_show(
    args: SkillGroupShowArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service.show_skill_group_view(&args.group_ref).await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_create(
    args: SkillGroupCreateArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let stdin_text = read_stdin_text(args.members_stdin)?;
    let input = SkillGroupCreateInput {
        name: args.name,
        description: args.description,
        color: args.color,
        enabled: resolve_enabled(args.enabled, args.disabled),
        rules: rules_input(args.rules),
        members: args.members,
        members_stdin: stdin_text,
    };
    let view = service.create_skill_group_view(input).await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_update(
    args: SkillGroupUpdateArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let rules_provided = args.rules.is_provided();
    if args.clear_rules && rules_provided {
        return Err(CliError::new(
            "INVALID_PARAMETER",
            "cannot combine --clear-rules with --source/--glob/--name-contains",
        )
        .with_hint("omit rule flags when clearing dynamic rules")
        .into());
    }
    let rules = if args.clear_rules {
        Some(SkillGroupRulesPatchInput {
            clear: true,
            ..SkillGroupRulesPatchInput::default()
        })
    } else if rules_provided {
        let rules = args.rules;
        Some(SkillGroupRulesPatchInput {
            clear: false,
            source_refs: (!rules.sources.is_empty()).then_some(rules.sources),
            globs: (!rules.globs.is_empty()).then_some(rules.globs),
            name_contains: rules.name_contains,
        })
    } else {
        None
    };
    let input = SkillGroupUpdateInput {
        group_ref: args.group_ref,
        name: args.name,
        description: args.description,
        color: args.color,
        enabled: resolve_enabled(args.enabled, args.disabled),
        rules,
    };
    let view = service.update_skill_group_view(input).await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_delete(
    args: SkillGroupDeleteArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .delete_skill_group_view(&args.group_ref, args.dry_run, args.yes)
        .await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_switch(
    args: SkillGroupSwitchArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .switch_skill_group(args.group_refs, &args.profile, args.dry_run, args.yes)
        .await?;
    if let Some(err) = view.failure_error() {
        return Err(err.into());
    }
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

pub async fn handle_group_member(
    args: SkillGroupMemberArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    match args.command {
        SkillGroupMemberCommands::List(list) => handle_group_show(list, service, renderer).await,
        SkillGroupMemberCommands::Add(add) => handle_member_add(add, service, renderer).await,
        SkillGroupMemberCommands::Remove(remove) => {
            handle_member_remove(remove, service, renderer).await
        }
        SkillGroupMemberCommands::Set(set) => handle_member_set(set, service, renderer).await,
    }
}

async fn handle_member_add(
    args: SkillGroupMemberAddArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .add_skill_group_members_view(SkillGroupMemberAddInput {
            group_ref: args.group_ref,
            refs: args.skill_refs,
            stdin_text: read_stdin_text(args.members_stdin)?,
        })
        .await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

async fn handle_member_remove(
    args: SkillGroupMemberRemoveArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .remove_skill_group_members_view(SkillGroupMemberRemoveInput {
            group_ref: args.group_ref,
            refs: args.skill_refs,
            stdin_text: read_stdin_text(args.members_stdin)?,
        })
        .await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

async fn handle_member_set(
    args: SkillGroupMemberSetArgs,
    service: &CliService,
    renderer: &OutputRenderer,
) -> Result<()> {
    let view = service
        .set_skill_group_members_view(SkillGroupMemberSetInput {
            group_ref: args.group_ref,
            refs: args.skill_refs,
            stdin_text: read_stdin_text(args.members_stdin)?,
            clear: args.clear,
        })
        .await?;
    renderer.emit(CommandOutput::structured(view))?;
    Ok(())
}

fn resolve_enabled(enabled: bool, disabled: bool) -> Option<bool> {
    match (enabled, disabled) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

fn rules_input(rules: SkillGroupRuleArgs) -> SkillGroupRulesInput {
    SkillGroupRulesInput {
        source_refs: rules.sources,
        globs: rules.globs,
        name_contains: rules.name_contains,
    }
}

fn read_stdin_text(should_read: bool) -> Result<Option<String>, CliError> {
    if !should_read {
        return Ok(None);
    }
    let mut buffer = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer).map_err(|err| {
        CliError::new(
            "INVALID_PARAMETER",
            format!("failed to read --members-stdin: {err}"),
        )
        .with_hint("pipe skill references via stdin")
    })?;
    Ok(Some(buffer))
}
