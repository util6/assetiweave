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
