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
