//! `aiwc provider` 参数树解析契约（#381）。
//!
//! 只断言公开的 clap 语法面：默认值、枚举约束、别名与自描述元信息。
//! 业务语义（写库 / 下载）由 `commands` 与 `view_models` 的测试覆盖。

use crate::args::provider::{
    ProviderCommands, ProviderKindFilter, ProviderMarketCommands, RuntimeDistribution,
};
use crate::args::{CliArgs, Commands};
use clap::{CommandFactory, Parser};

fn parse(raw: &[&str]) -> CliArgs {
    let mut argv = vec!["aiwc"];
    argv.extend_from_slice(raw);
    CliArgs::try_parse_from(argv).expect("argument tree parses")
}

fn provider(raw: &[&str]) -> ProviderCommands {
    let mut args = vec!["provider"];
    args.extend_from_slice(raw);
    match parse(&args).command {
        Some(Commands::Provider(provider)) => provider.command,
        other => panic!("expected provider command, got {other:?}"),
    }
}

#[test]
fn list_defaults_to_no_filters() {
    match provider(&["list"]) {
        ProviderCommands::List(list) => {
            assert_eq!(list.kind, None);
            assert!(!list.enabled);
        }
        other => panic!("expected list, got {other:?}"),
    }
}

#[test]
fn list_parses_kind_and_enabled_filters() {
    match provider(&["list", "--kind", "acp", "--enabled"]) {
        ProviderCommands::List(list) => {
            assert_eq!(list.kind, Some(ProviderKindFilter::Acp));
            assert!(list.enabled);
        }
        other => panic!("expected list, got {other:?}"),
    }
}

#[test]
fn list_rejects_an_unknown_kind() {
    let mut argv = vec!["aiwc", "provider", "list", "--kind", "plugin"];
    assert!(CliArgs::try_parse_from(std::mem::take(&mut argv)).is_err());
}

#[test]
fn install_defaults_to_auto_and_previews() {
    match provider(&["install", "mock-acp"]) {
        ProviderCommands::Install(install) => {
            assert_eq!(install.id, "mock-acp");
            assert_eq!(install.distribution, RuntimeDistribution::Auto);
            assert_eq!(install.version, None);
            assert!(!install.dry_run);
            assert!(!install.yes);
            assert_eq!(install.preview_token, None);
        }
        other => panic!("expected install, got {other:?}"),
    }
}

#[test]
fn install_parses_the_full_plan_surface() {
    match provider(&[
        "install",
        "mock-acp",
        "--distribution",
        "binary",
        "--version",
        "2.0.0",
        "--yes",
        "--preview-token",
        "abc123",
    ]) {
        ProviderCommands::Install(install) => {
            assert_eq!(install.distribution, RuntimeDistribution::Binary);
            assert_eq!(install.version.as_deref(), Some("2.0.0"));
            assert!(install.yes);
            assert_eq!(install.preview_token.as_deref(), Some("abc123"));
        }
        other => panic!("expected install, got {other:?}"),
    }
}

#[test]
fn upgrade_reuses_the_install_surface() {
    match provider(&["upgrade", "mock-acp", "--dry-run"]) {
        ProviderCommands::Upgrade(upgrade) => {
            assert!(upgrade.dry_run);
            assert!(!upgrade.yes);
        }
        other => panic!("expected upgrade, got {other:?}"),
    }
}

#[test]
fn uninstall_previews_by_default() {
    match provider(&["uninstall", "mock-acp"]) {
        ProviderCommands::Uninstall(uninstall) => {
            assert!(!uninstall.yes);
            assert!(!uninstall.dry_run);
        }
        other => panic!("expected uninstall, got {other:?}"),
    }
}

#[test]
fn market_list_parses_query_distribution_and_offline() {
    match provider(&[
        "market",
        "list",
        "--query",
        "code",
        "--distribution",
        "npx",
        "--offline",
    ]) {
        ProviderCommands::Market(market) => match market.command {
            ProviderMarketCommands::List(list) => {
                assert_eq!(list.query.as_deref(), Some("code"));
                assert!(list.offline);
                assert!(list.distribution.is_some());
            }
            other => panic!("expected market list, got {other:?}"),
        },
        other => panic!("expected market, got {other:?}"),
    }
}

#[test]
fn market_refresh_needs_an_explicit_confirmation_flag() {
    match provider(&["market", "refresh"]) {
        ProviderCommands::Market(market) => match market.command {
            ProviderMarketCommands::Refresh(refresh) => assert!(!refresh.yes),
            other => panic!("expected market refresh, got {other:?}"),
        },
        other => panic!("expected market, got {other:?}"),
    }
}

#[test]
fn check_accepts_an_optional_id_and_deep_mode() {
    match provider(&["check", "--deep"]) {
        ProviderCommands::Check(check) => {
            assert_eq!(check.id, None);
            assert!(check.deep);
        }
        other => panic!("expected check, got {other:?}"),
    }
    match provider(&["check", "claude"]) {
        ProviderCommands::Check(check) => assert_eq!(check.id.as_deref(), Some("claude")),
        other => panic!("expected check, got {other:?}"),
    }
}

#[test]
fn models_requires_an_instance_id() {
    match provider(&["models", "claude", "--refresh"]) {
        ProviderCommands::Models(models) => {
            assert_eq!(models.id, "claude");
            assert!(models.refresh);
        }
        other => panic!("expected models, got {other:?}"),
    }
    assert!(CliArgs::try_parse_from(["aiwc", "provider", "models"]).is_err());
}

#[test]
fn aliases_resolve_to_the_same_subcommands() {
    assert!(matches!(provider(&["ls"]), ProviderCommands::List(_)));
    assert!(matches!(
        provider(&["up", "mock-acp"]),
        ProviderCommands::Upgrade(_)
    ));
    assert!(matches!(
        provider(&["rm", "mock-acp"]),
        ProviderCommands::Uninstall(_)
    ));
}

#[test]
fn every_provider_subcommand_self_describes() {
    let root = CliArgs::command();
    let provider = root
        .get_subcommands()
        .find(|command| command.get_name() == "provider")
        .expect("provider command exists");
    for sub in provider.get_subcommands() {
        let about = sub.get_about().map(|about| about.to_string());
        assert!(
            about.as_deref().is_some_and(|text| !text.trim().is_empty()),
            "`aiwc provider {}` must carry an about line",
            sub.get_name()
        );
        assert!(
            sub.get_after_long_help()
                .map(|text| text.to_string())
                .is_some_and(|text| text.contains("Affordance")),
            "`aiwc provider {}` must carry affordance guidance",
            sub.get_name()
        );
    }
}
