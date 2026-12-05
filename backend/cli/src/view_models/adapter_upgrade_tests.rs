//! `AdapterUpgradeViewModel` 的二态渲染单测（内存 writer）。

use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer};
use serde_json::{json, Value};

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn diff(added: u64, modified: u64, removed: u64) -> Value {
    json!({
        "added": [], "modified": [], "removed": [],
        "added_count": added,
        "modified_count": modified,
        "removed_count": removed,
        "identical": added + modified + removed == 0,
        "truncated": false,
        "overflow_count": 0,
        "summary_limit": 10
    })
}

/// 构造一条「后端风格」条目：默认带四个巨型对象，验证渲染前会被剥离。
fn item(adapter_id: &str, status: &str, version: &str, previous: Option<&str>) -> Value {
    json!({
        "adapter_id": adapter_id,
        "package_id": format!("com.example.{adapter_id}"),
        "status": status,
        "upgraded": status == "upgraded",
        "installed": status == "installed",
        "skipped": status == "unchanged" || status == "preview",
        "reason": if status == "unchanged" { Value::String("unchanged".into()) } else { Value::Null },
        "version": version,
        "previous_version": previous,
        "activated_version": previous.map(|_| version.to_string()),
        "content_hash": HASH,
        "activated_hash": previous.map(|_| HASH.to_string()),
        "source_dir": "/tmp/src",
        "managed_dir": "/tmp/managed",
        "snapshot_path": "/tmp/managed/packages/x/versions/v",
        "cleanup_warning": Value::Null,
        "dry_run": status == "preview",
        "file_diff": diff(1, 2, 0),
        "package": { "huge": true },
        "adapter": { "huge": true },
        "validation": { "huge": true },
        "preflight": { "huge": true }
    })
}

fn payload(items: Vec<Value>) -> Value {
    let total = items.len();
    let count_status = |status: &str| {
        items
            .iter()
            .filter(|item| item.get("status").and_then(Value::as_str) == Some(status))
            .count()
    };
    let upgraded = count_status("upgraded");
    let installed = count_status("installed");
    let unchanged = count_status("unchanged");
    // 后端 summary 的 skipped 计数按条目 `skipped` 布尔聚合（dry-run 与未写盘项均置真）。
    let skipped = items
        .iter()
        .filter(|item| item.get("skipped").and_then(Value::as_bool) == Some(true))
        .count();
    json!({
        "dry_run": false,
        "developer": false,
        "developer_synced": false,
        "source_root": "/repo/builtin-assets/adapters",
        "managed_root": "/home/.aiwc/conversation-adapters",
        "upgraded": items,
        "summary": {
            "total": total,
            "upgraded": upgraded,
            "installed": installed,
            "unchanged": unchanged,
            "skipped": skipped,
            "actionable": total - unchanged
        }
    })
}

fn emit_text(value: &Value) -> String {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let model = AdapterUpgradeViewModel::from_value(value);
    let mut buf: Vec<u8> = Vec::new();
    renderer
        .emit_to(CommandOutput::structured(model), &mut buf)
        .expect("emit");
    String::from_utf8(buf).expect("utf8")
}

fn emit_json(value: &Value) -> Value {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let model = AdapterUpgradeViewModel::from_value(value);
    let mut buf: Vec<u8> = Vec::new();
    renderer
        .emit_to(CommandOutput::structured(model), &mut buf)
        .expect("emit");
    serde_json::from_slice(&buf).expect("json")
}

#[test]
fn all_unchanged_prints_single_line_without_table() {
    let value = payload(vec![
        item("alpha", "unchanged", "1.0.0", Some("1.0.0")),
        item("beta", "unchanged", "0.2.0", Some("0.2.0")),
    ]);
    let text = emit_text(&value);

    assert!(text.contains("All 2 adapter(s) are already up to date."));
    assert!(!text.contains("Status"), "全未变更不应画表: {text}");
    assert!(!text.contains("Unchanged ("), "全未变更不应折叠: {text}");
    assert!(text.contains("Hint: run 'aiwc conversation adapter inspect"));
    assert!(!text.contains('\u{1b}'), "无色上下文不应有 ANSI");
}

#[test]
fn partial_upgrade_draws_compact_table_and_folds_unchanged() {
    let value = payload(vec![
        item("alpha", "upgraded", "2.0.0", Some("1.0.0")),
        item("beta", "unchanged", "0.2.0", Some("0.2.0")),
        item("gamma", "unchanged", "0.3.0", Some("0.3.0")),
    ]);
    let text = emit_text(&value);

    assert!(
        text.contains("Adapter upgrade (user): 1 upgraded, 2 unchanged"),
        "{text}"
    );
    assert!(text.contains("Status"));
    assert!(text.contains("alpha"));
    assert!(text.contains("1.0.0 -> 2.0.0"), "{text}");
    // 12 位短哈希
    assert!(text.contains("0123456789ab"));
    assert!(!text.contains(HASH), "应只给 12 位短哈希: {text}");
    // 变更文件数来自 file_diff（+1 ~2 -0）
    assert!(text.contains("3 file(s) changed (+1 ~2 -0)"), "{text}");
    assert!(text.contains("Unchanged (2): beta, gamma"), "{text}");
}

#[test]
fn summary_line_prefers_backend_summary_when_present() {
    // 非 dry-run 下摘要计数应直接复用后端聚合的 summary，而非重新遍历条目。
    let mut value = payload(vec![
        item("alpha", "upgraded", "2.0.0", Some("1.0.0")),
        item("beta", "unchanged", "0.2.0", Some("0.2.0")),
    ]);
    value["summary"]["upgraded"] = json!(7);
    value["summary"]["installed"] = json!(3);
    value["summary"]["unchanged"] = json!(2);
    let text = emit_text(&value);

    assert!(
        text.contains("Adapter upgrade (user): 7 upgraded, 3 installed, 2 unchanged"),
        "{text}"
    );
}

#[test]
fn fresh_install_shows_single_version_without_arrow() {
    let value = payload(vec![item("delta", "installed", "0.1.0", None)]);
    let text = emit_text(&value);

    assert!(text.contains("1 installed"), "{text}");
    assert!(text.contains("delta"));
    assert!(text.contains("0.1.0"));
    assert!(!text.contains(" -> "), "首次安装没有旧版本: {text}");
}

#[test]
fn dry_run_flags_mode_and_counts_preview_as_pending_upgrade() {
    let mut value = payload(vec![
        item("alpha", "preview", "2.0.0", Some("1.0.0")),
        item("beta", "unchanged", "0.2.0", Some("0.2.0")),
    ]);
    value["dry_run"] = json!(true);
    value["developer"] = json!(true);
    let text = emit_text(&value);

    assert!(
        text.contains("Adapter upgrade (developer, dry-run)"),
        "{text}"
    );
    assert!(text.contains("1 upgraded"), "{text}");
    assert!(text.contains("1 unchanged"), "{text}");
    assert!(text.contains("preview"), "{text}");
}

#[test]
fn cleanup_warning_renders_in_note_column() {
    let mut upgraded = item("alpha", "upgraded", "2.0.0", Some("1.0.0"));
    upgraded["cleanup_warning"] = json!("failed to remove old revision");
    let value = payload(vec![upgraded]);
    let text = emit_text(&value);

    assert!(
        text.contains("cleanup warning: failed to remove old revision"),
        "{text}"
    );
}

#[test]
fn empty_upgraded_prints_prompt_and_hint() {
    let value = payload(Vec::new());
    let text = emit_text(&value);

    assert!(text.contains("No conversation adapter packages were found to upgrade."));
    assert!(text.contains("Hint: run 'aiwc conversation adapter inspect"));
}

#[test]
fn json_strips_giant_objects_and_pins_output_contract() {
    let value = payload(vec![item("alpha", "upgraded", "2.0.0", Some("1.0.0"))]);
    let emitted = emit_json(&value);
    let data = &emitted["data"];

    // 顶层只保留契约规定的 5 个键。
    let top: Vec<&String> = data.as_object().unwrap().keys().collect();
    assert_eq!(top.len(), 5, "顶层键应恰好是 5 个: {top:?}");
    for key in [
        "dry_run",
        "developer",
        "developer_synced",
        "summary",
        "upgraded",
    ] {
        assert!(data.get(key).is_some(), "缺少顶层键 {key}");
    }
    assert!(data.get("source_root").is_none());
    assert!(data.get("managed_root").is_none());

    let item = &data["upgraded"][0];
    for giant in ["package", "adapter", "validation", "preflight"] {
        assert!(item.get(giant).is_none(), "应剥离巨型对象 {giant}");
    }
    // 规范字段与结构化 file_diff 必须保留。
    for field in [
        "adapter_id",
        "package_id",
        "status",
        "upgraded",
        "installed",
        "skipped",
        "reason",
        "version",
        "previous_version",
        "activated_version",
        "content_hash",
        "activated_hash",
        "source_dir",
        "managed_dir",
        "snapshot_path",
        "cleanup_warning",
        "file_diff",
    ] {
        assert!(item.get(field).is_some(), "条目应保留字段 {field}");
    }
    assert_eq!(item["file_diff"]["summary_limit"], json!(10));
    assert_eq!(data["summary"]["total"], json!(1));
}
