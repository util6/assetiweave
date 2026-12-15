//! `aiwc conversation adapter upgrade` 的 CLI 级契约（#325）。
//!
//! 守护三件事：
//! 1. `adapter register` 命令壳已彻底移除，脚本不会误用旧入口；
//! 2. 人类模式默认输出精简摘要/表格，不再倾倒完整包对象；
//! 3. `--format json` 的条目里已剥离 `package` / `adapter` / `validation` /
//!    `preflight` 四个巨型对象，但保留规范字段。

use assert_cmd::Command;
use serde_json::Value;

fn isolated<'a>(command: &'a mut Command, home: &std::path::Path) -> &'a mut Command {
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
}

/// 会被 `AdapterUpgradeViewModel` 从每个条目里剥掉的巨型对象。
const STRIPPED_KEYS: [&str; 4] = ["package", "adapter", "validation", "preflight"];

#[test]
fn test_adapter_register_command_is_gone() {
    let temp = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path())
        .args(["conversation", "adapter", "register", "codex"])
        .assert()
        .failure();
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains("register"),
        "未知子命令的报错必须点名 register，实际 stderr：{stderr}"
    );
}

#[test]
fn test_adapter_upgrade_json_strips_giant_objects() {
    let temp = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path())
        .args([
            "conversation",
            "adapter",
            "upgrade",
            "--developer",
            "--dry-run",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|err| panic!("不是合法 JSON：{err}\n{stdout}"));

    assert_eq!(envelope["ok"], Value::Bool(true), "必须使用标准信封");
    let data = &envelope["data"];
    assert_eq!(data["dry_run"], Value::Bool(true));
    assert_eq!(data["developer"], Value::Bool(true));
    assert!(data["summary"].is_object(), "顶层必须带 summary 统计");
    assert!(data["upgraded"].is_array(), "upgraded 必须是数组");

    for item in data["upgraded"].as_array().unwrap() {
        for key in STRIPPED_KEYS {
            assert!(
                item.get(key).is_none(),
                "JSON 条目不允许再携带巨型对象 `{key}`：{item}"
            );
        }
        assert!(
            item.get("adapter_id").and_then(Value::as_str).is_some(),
            "规范字段 adapter_id 必须保留：{item}"
        );
        assert!(
            item.get("status").and_then(Value::as_str).is_some(),
            "规范字段 status 必须保留：{item}"
        );
    }
}

#[test]
fn test_adapter_upgrade_table_mode_is_compact() {
    let temp = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    let assert = isolated(&mut cmd, temp.path())
        .args([
            "conversation",
            "adapter",
            "upgrade",
            "--developer",
            "--dry-run",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    // 默认人类模式绝不能再把包对象当 pretty JSON 打出来。
    for key in STRIPPED_KEYS {
        assert!(
            !stdout.contains(&format!("\"{key}\"")),
            "table 模式不应输出 `{key}` 字段：\n{stdout}"
        );
    }
    assert!(
        !stdout.contains("\"ok\": true"),
        "table 模式不应输出 JSON 信封：\n{stdout}"
    );
    assert!(
        stdout.contains("Adapter upgrade (")
            || stdout.contains("already up to date")
            || stdout.contains("No conversation adapter packages"),
        "table 模式必须给出摘要行或空态提示：\n{stdout}"
    );
}
