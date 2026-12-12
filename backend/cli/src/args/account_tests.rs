//! `aiwc account` 参数层的语法事实守卫（#420）。
//!
//! 只断言「参数解析出的语义」与「help 文本里看得见的名字」，不触碰任何业务 I/O。

use super::*;
use clap::{CommandFactory, Parser};

#[derive(Parser, Debug)]
struct Harness {
    #[command(subcommand)]
    command: AccountCommand,
}

#[test]
fn list_scope_defaults_to_the_historical_unified_surface() {
    let parsed = Harness::try_parse_from(["acc", "list"]).expect("parse `account list`");
    match parsed.command {
        AccountCommand::List(args) => {
            assert_eq!(args.scope, AccountScopeArg::Unified);
            assert!(args.engine.is_none());
            assert!(args.state.is_none());
        }
        other => panic!("expected list, got {other:?}"),
    }
}

#[test]
fn list_keeps_every_legacy_web_filter_and_accepts_the_agent_filters() {
    let parsed = Harness::try_parse_from([
        "acc",
        "ls",
        "--domain",
        "acp",
        "--provider",
        "claude",
        "--site",
        "chatgpt-web",
        "--status",
        "needs_reauth",
        "--scope",
        "agent",
        "--engine",
        "codex",
        "--state",
        "disabled",
    ])
    .expect("parse the full filter set");
    match parsed.command {
        AccountCommand::List(args) => {
            assert_eq!(args.domain, Some(AccountDomainArg::Acp));
            assert_eq!(args.provider.as_deref(), Some("claude"));
            assert_eq!(args.site.as_deref(), Some("chatgpt-web"));
            assert_eq!(args.status, Some(AccountStatusArg::NeedsReauth));
            assert_eq!(args.scope, AccountScopeArg::Agent);
            assert_eq!(args.engine.as_deref(), Some("codex"));
            assert_eq!(args.state, Some(AccountStateArg::Disabled));
            assert!(!args.state.unwrap().matches(true));
            assert!(args.state.unwrap().matches(false));
        }
        other => panic!("expected list, got {other:?}"),
    }
}

#[test]
fn quota_refresh_is_opt_in() {
    let cached = Harness::try_parse_from(["acc", "quota", "codex-work"]).expect("parse quota");
    match cached.command {
        AccountCommand::Quota(args) => assert!(!args.refresh),
        other => panic!("expected quota, got {other:?}"),
    }

    let refreshed = Harness::try_parse_from(["acc", "quota", "codex-work", "--refresh"])
        .expect("parse refresh");
    match refreshed.command {
        AccountCommand::Quota(args) => assert!(args.refresh),
        other => panic!("expected quota, got {other:?}"),
    }
}

#[test]
fn import_preview_and_apply_are_both_plain_switches() {
    let preview =
        Harness::try_parse_from(["acc", "import", "--preview"]).expect("parse import --preview");
    match preview.command {
        AccountCommand::Import(args) => {
            assert!(args.preview);
            assert!(!args.apply);
            assert!(!args.yes);
            assert!(args.source.is_none());
        }
        other => panic!("expected import, got {other:?}"),
    }

    let apply =
        Harness::try_parse_from(["acc", "import", "--apply", "--yes", "--source", "/tmp/x"])
            .expect("parse import --apply");
    match apply.command {
        AccountCommand::Import(args) => {
            assert!(!args.preview);
            assert!(args.apply);
            assert!(args.yes);
            assert_eq!(args.source.as_deref(), Some("/tmp/x"));
        }
        other => panic!("expected import, got {other:?}"),
    }
}

#[test]
fn every_new_leaf_is_visible_in_the_account_command_tree() {
    let root = crate::args::CliArgs::command();
    let account = root
        .get_subcommands()
        .find(|sub| sub.get_name() == "account")
        .expect("account domain");
    let names = account
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect::<Vec<_>>();
    for expected in ["list", "verify", "show", "probe", "quota", "import"] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing `account {expected}` in {names:?}"
        );
    }
}
