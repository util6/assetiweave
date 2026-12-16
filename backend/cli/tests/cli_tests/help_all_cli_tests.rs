//! `aiwc --help-all` 的 CLI 级守卫：零副作用、别名解析、二态渲染与错误退出码。

use assert_cmd::Command;
use serde_json::Value;

fn isolated<'a>(
    command: &'a mut Command,
    home: &std::path::Path,
    db: &std::path::Path,
) -> &'a mut Command {
    command.env("HOME", home).env("ASSETIWEAVE_DB_PATH", db)
}

#[test]
fn test_help_all_is_zero_side_effect_and_renders_markdown() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["conversation", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert!(stdout.contains("# aiwc conversation"));
    assert!(
        stdout.contains("## `aiwc conversation adapter upgrade`"),
        "域级 --help-all 必须一次展开全部叶子命令"
    );
    assert!(stdout.contains("Human options:"));
    assert!(stdout.contains("--developer"));
    assert!(
        !db.exists(),
        "--help-all 绝不允许创建 SQLite 数据库文件：{}",
        db.display()
    );
}

#[test]
fn test_help_all_json_envelope_alias_path_and_no_db() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["c", "ad", "up", "--help-all", "--format", "json"])
        .assert()
        .success();
    let stdout = assert.get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&stdout).expect("json envelope");

    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["scope"], "subtree");
    assert_eq!(json["data"]["path"], "conversation adapter upgrade");
    assert_eq!(json["data"]["command"]["aliases"][0], "up");
    assert_eq!(json["data"]["command"]["derived"]["supports_dry_run"], true);
    assert!(
        !db.exists(),
        "--help-all 绝不允许创建 SQLite 数据库文件：{}",
        db.display()
    );
}

#[test]
fn test_help_all_account_domain_renders_list_and_verify_leaves() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["account", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert!(stdout.contains("# aiwc account"));
    assert!(
        stdout.contains("## `aiwc account list`"),
        "account 域级 --help-all 必须展开 list 叶子"
    );
    assert!(
        stdout.contains("## `aiwc account verify`"),
        "account 域级 --help-all 必须展开 verify 叶子"
    );
    assert!(
        stdout.contains("`<ACCOUNT_ID>`"),
        "verify 的位置参数必须在 help 中可见"
    );
    assert!(
        stdout.contains("`--domain <DOMAIN>`"),
        "list 的过滤参数必须在 help 中可见"
    );
    assert!(
        !db.exists(),
        "--help-all 绝不允许创建 SQLite 数据库文件：{}",
        db.display()
    );
}

#[test]
fn test_help_all_account_alias_path_resolves_to_account_list() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["acc", "ls", "--help-all", "--format", "json"])
        .assert()
        .success();
    let stdout = assert.get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&stdout).expect("json envelope");

    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["scope"], "subtree");
    assert_eq!(json["data"]["path"], "account list");
    assert_eq!(json["data"]["command"]["aliases"][0], "ls");
    assert!(
        !db.exists(),
        "--help-all 绝不允许创建 SQLite 数据库文件：{}",
        db.display()
    );
}

#[test]
fn test_help_all_unknown_path_fails_with_nonzero_exit() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["conversation", "nope", "--help-all"])
        .assert()
        .failure()
        .code(1);
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert!(stderr.contains("unknown subcommand 'nope'"));
    assert!(!db.exists());
}

#[test]
fn test_help_all_leaf_with_required_args_does_not_validate() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["conversation", "card", "get", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("`<CARD_ID>`"));
    assert!(!db.exists());
}

#[test]
fn test_help_all_json_marks_registered_json_only_flags() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["conversation", "list", "--help-all", "--format", "json"])
        .assert()
        .success();
    let json: Value = serde_json::from_slice(&assert.get_output().stdout).expect("json envelope");
    let command = &json["data"]["command"];

    let json_only = command["json_only_options"]
        .as_array()
        .expect("json_only_options");
    let ids = json_only
        .iter()
        .map(|arg| arg["id"].as_str().unwrap_or_default())
        .collect::<Vec<_>>();
    for expected in [
        "offset",
        "unprocessed",
        "parent",
        "adapter",
        "current_project",
    ] {
        assert!(ids.contains(&expected), "`{expected}` 必须是 json_only");
    }
    assert!(json_only.iter().all(|arg| arg["json_only"] == true));

    let human = command["human_options"].as_array().expect("human_options");
    for visible in ["limit", "project", "query", "time", "no_sync"] {
        assert!(
            human
                .iter()
                .any(|arg| arg["id"] == visible && arg["json_only"] == false),
            "`{visible}` 必须留在人模式可见分栏"
        );
    }
    assert!(!db.exists());
}

#[test]
fn test_help_all_json_only_conversation_list_mutates_state() {
    // #422：`conversation list` 默认先做轻量增量同步，风险画像必须反映写状态；
    // 其余纯读命令保持 false。
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");

    let mut list_cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let list_assert = isolated(&mut list_cmd, temp.path(), &db)
        .args(["conversation", "list", "--help-all", "--format", "json"])
        .assert()
        .success();
    let list_json: Value =
        serde_json::from_slice(&list_assert.get_output().stdout).expect("json envelope");
    assert_eq!(
        list_json["data"]["command"]["derived"]["mutates_state"], true,
        "`conversation list` 的 derived.mutates_state 必须为 true"
    );

    let mut search_cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let search_assert = isolated(&mut search_cmd, temp.path(), &db)
        .args(["conversation", "search", "--help-all", "--format", "json"])
        .assert()
        .success();
    let search_json: Value =
        serde_json::from_slice(&search_assert.get_output().stdout).expect("json envelope");
    assert_eq!(
        search_json["data"]["command"]["derived"]["mutates_state"], false,
        "`conversation search` 的 derived.mutates_state 必须保持 false"
    );

    assert!(!db.exists(), "--help-all 不得创建数据库：{}", db.display());
}

#[test]
fn test_help_all_markdown_splits_json_only_flags_without_gate() {
    // `--help-all` 必须绕过 JSON 门禁：不带 `--format json` 也不得报错。
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["conversation", "list", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    let (human_section, json_section) = stdout
        .split_once("JSON-mode Options (requires `--format json`):")
        .expect("JSON-mode 分栏");
    for flag in ["--offset", "--unprocessed", "--parent", "--adapter"] {
        assert!(
            json_section.contains(flag),
            "`{flag}` 必须在 JSON-mode 分栏"
        );
        assert!(!human_section.contains(flag), "`{flag}` 不得混入人类分栏");
    }
    for flag in ["--limit", "--project", "--query", "--time"] {
        assert!(human_section.contains(flag), "`{flag}` 必须留在人类分栏");
    }
    assert!(!db.exists());
}

fn find_command<'a>(node: &'a Value, path: &str) -> Option<&'a Value> {
    if node["path"] == path {
        return Some(node);
    }
    node["subcommands"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|child| find_command(child, path))
}

fn command_args<'a>(node: &'a Value, bucket: &str, id: &str) -> &'a Value {
    node[bucket]
        .as_array()
        .unwrap_or_else(|| panic!("expected array bucket `{bucket}`"))
        .iter()
        .find(|arg| arg["id"] == id)
        .unwrap_or_else(|| panic!("missing arg `{id}` in `{bucket}` of {}", node["path"]))
}

#[test]
fn test_skill_help_all_markdown_exposes_affordance_contracts_without_db() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["skill", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert!(stdout.contains("# aiwc skill"), "{stdout}");
    for expected in [
        "## `aiwc skill list`",
        "## `aiwc skill mounts`",
        "## `aiwc skill mount`",
        "## `aiwc skill unmount`",
        "## `aiwc skill backup`",
        "## `aiwc skill delete`",
        "## `aiwc skill group list`",
        "## `aiwc skill group create`",
        "## `aiwc skill group update`",
        "## `aiwc skill group delete`",
        "## `aiwc skill group mount`",
        "## `aiwc skill group unmount`",
        "## `aiwc skill group switch`",
        "## `aiwc skill group member list`",
        "## `aiwc skill group member add`",
        "## `aiwc skill group member remove`",
        "## `aiwc skill group member set`",
        "## `aiwc skill builtin list`",
        "## `aiwc skill builtin read`",
        "## `aiwc skill read`",
        "## `aiwc skill import`",
        "## `aiwc skill search`",
        "## `aiwc skill acquire`",
        "## `aiwc skill remote list`",
        "## `aiwc skill remote check`",
    ] {
        assert!(
            stdout.contains(expected),
            "missing markdown node {expected}"
        );
    }

    // skill 域 Affordance 语义块必须出现。
    for affordance in [
        "Use this when",
        "Avoid when",
        "Examples",
        "Related skills",
        "Risk:",
        "Output:",
    ] {
        assert!(
            stdout.contains(affordance),
            "missing affordance block `{affordance}`"
        );
    }
    assert!(
        stdout.contains("aiwc skill --help-all"),
        "affordance examples must be rendered in --help-all markdown"
    );

    // 关键参数契约必须可见。
    for contract in [
        "--source",
        "--group",
        "--origin",
        "--query",
        "--issues-only",
        "--refresh",
        "--members-stdin",
        "--clear",
        "--all",
        "--dry-run",
        "--yes",
        "GROUP_REF",
        "SKILL_REF",
        "PROFILE_REF",
    ] {
        assert!(
            stdout.contains(contract),
            "missing argument contract `{contract}` in --help-all markdown"
        );
    }

    // 风险画像的派生摘要必须出现在各节点。
    assert!(stdout.contains("Derived: mutates_state=yes"));
    assert!(stdout.contains("supports_dry_run=yes"));
    assert!(stdout.contains("requires_confirmation=yes"));
    assert!(!db.exists(), "--help-all 绝不允许创建 SQLite 数据库文件");
}

#[test]
fn test_skill_help_all_json_risk_profiles_and_arg_contracts_without_db() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("app.db");
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path(), &db)
        .args(["skill", "--help-all", "--format", "json"])
        .assert()
        .success();
    let json: Value = serde_json::from_slice(&assert.get_output().stdout).expect("json envelope");

    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["scope"], "subtree");
    assert_eq!(json["data"]["path"], "skill");
    let command = &json["data"]["command"];
    assert_eq!(command["path"], "skill");

    // 每个节点都携带 skill 域 Affordance。
    for path in [
        "skill",
        "skill list",
        "skill mounts",
        "skill mount",
        "skill unmount",
        "skill backup",
        "skill delete",
        "skill group switch",
        "skill group member add",
        "skill group member list",
        "skill builtin read",
        "skill remote check",
    ] {
        let node = find_command(command, path).unwrap_or_else(|| panic!("missing {path}"));
        let affordance = &node["affordance"];
        assert!(
            !affordance["use_this_when"]
                .as_str()
                .unwrap_or("")
                .is_empty(),
            "`{path}` affordance.use_this_when missing"
        );
        assert!(
            !affordance["avoid_when"].as_str().unwrap_or("").is_empty(),
            "`{path}` affordance.avoid_when missing"
        );
        assert!(
            affordance["examples"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "`{path}` affordance.examples missing"
        );
        assert!(
            affordance["related_skills"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "`{path}` affordance.related_skills missing"
        );
        assert!(
            !affordance["risk"].as_str().unwrap_or("").is_empty(),
            "`{path}` affordance.risk missing"
        );
        assert!(
            !affordance["output"].as_str().unwrap_or("").is_empty(),
            "`{path}` affordance.output missing"
        );
    }

    // 参数契约：过滤参数、批量迁移、stdin 与门禁 flags。
    let list = find_command(command, "skill list").expect("skill list");
    let source = command_args(list, "human_options", "source");
    assert_eq!(source["long"], "--source");
    assert_eq!(source["multiple"], true);
    assert_eq!(source["json_only"], false);
    for id in ["group", "origin", "query"] {
        assert_eq!(command_args(list, "human_options", id)["json_only"], false);
    }

    let mounts = find_command(command, "skill mounts").expect("skill mounts");
    for id in ["profile", "skill", "group", "issues_only", "refresh"] {
        assert!(command_args(mounts, "human_options", id)["long"].is_string());
    }
    assert_eq!(
        command_args(mounts, "human_options", "refresh")["long"],
        "--refresh"
    );

    let member_add = find_command(command, "skill group member add").expect("member add");
    assert_eq!(
        command_args(member_add, "positionals", "group_ref")["required"],
        true
    );
    assert_eq!(
        command_args(member_add, "human_options", "members_stdin")["long"],
        "--members-stdin"
    );

    let switch = find_command(command, "skill group switch").expect("group switch");
    assert_eq!(
        command_args(switch, "human_options", "dry_run")["long"],
        "--dry-run"
    );
    assert_eq!(
        command_args(switch, "human_options", "yes")["long"],
        "--yes"
    );

    // 风险画像断言：mutates_state / supports_dry_run / requires_confirmation。
    let risk = |path: &str| {
        let node = find_command(command, path).unwrap_or_else(|| panic!("missing {path}"));
        (
            node["derived"]["mutates_state"].as_bool().unwrap(),
            node["derived"]["supports_dry_run"].as_bool().unwrap(),
            node["derived"]["requires_confirmation"].as_bool().unwrap(),
        )
    };
    for path in [
        "skill list",
        "skill builtin list",
        "skill builtin read",
        "skill read",
        "skill search",
        "skill remote list",
        "skill remote check",
        "skill group list",
        "skill group show",
        "skill group member list",
    ] {
        assert_eq!(
            risk(path),
            (false, false, false),
            "`{path}` 必须保持纯只读画像"
        );
    }
    assert_eq!(risk("skill mounts"), (true, false, false));
    assert_eq!(risk("skill mount"), (true, true, false));
    assert_eq!(risk("skill unmount"), (true, true, true));
    assert_eq!(risk("skill backup"), (true, false, false));
    assert_eq!(risk("skill delete"), (true, true, true));
    assert_eq!(risk("skill import"), (true, true, false));
    assert_eq!(risk("skill acquire"), (true, true, true));
    assert_eq!(risk("skill group create"), (true, false, false));
    assert_eq!(risk("skill group update"), (true, false, false));
    assert_eq!(risk("skill group delete"), (true, true, true));
    assert_eq!(risk("skill group mount"), (true, true, false));
    assert_eq!(risk("skill group unmount"), (true, true, true));
    assert_eq!(risk("skill group switch"), (true, true, true));
    assert_eq!(risk("skill group member add"), (true, false, false));
    assert_eq!(risk("skill group member remove"), (true, false, false));
    assert_eq!(risk("skill group member set"), (true, false, false));

    assert!(!db.exists(), "--help-all 绝不允许创建 SQLite 数据库文件");
}
