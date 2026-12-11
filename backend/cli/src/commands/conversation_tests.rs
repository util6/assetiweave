//! `Last sync:` 折叠的降级契约（#422 review A1）。
//!
//! 核心不变量：**读失败永不把 `conversation list` 拖成非零退出码**。
//! spec #422 要求「无论何种同步状态，均继续执行会话列表查询并以退出码 0 正常返回」，
//! 而游标表 / 适配器表读失败（`SQLITE_BUSY`、锁竞争）在真机上完全可能发生。
//!
//! 这里测的是 [`fold_last_sync_view`] 这一层纯函数内核——它已经把所有 `Result`
//! 吃掉，`resolve_last_sync_view` 只负责把通知打到 stderr。因为返回类型里
//! **没有** `Err` 分支，调用点也就不可能再写出 `?`。

use super::*;

fn adapter(
    id: &str,
    capabilities: &[&str],
) -> asset_core::domain::conversations::ConversationAdapter {
    let mut value = serde_json::json!({
        "id": id,
        "name": id,
        "kind": "external",
        "version": "1.0.0",
        "enabled": true,
        "manifest_path": null,
        "executable_path": null,
        "content_hash": null,
        "trusted_hash": null,
        "trust_state": "trusted",
        "protocol_version": 1,
        "capabilities": capabilities,
        "input_kinds": ["directory"],
        "card_contract_version": null,
        "card_kinds": [],
        "projection_version": 1,
        "app_kind": null,
        "created_at": "2026-01-01T00:00:00+00:00",
        "updated_at": "2026-01-01T00:00:00+00:00"
    });
    serde_json::from_value(value.take()).expect("adapter fixture deserializes")
}

fn assert_single_line_notice(notice: &str) {
    assert!(!notice.contains('\n'), "notice must be one line: {notice}");
    assert!(!notice.contains('\r'), "notice must not carry CR: {notice}");
    assert!(
        !notice.contains("Hint:"),
        "notice must not carry next-step guidance: {notice}"
    );
}

#[test]
fn cursor_read_failure_degrades_to_never_instead_of_failing_the_list() {
    let (view, notice) =
        fold_last_sync_view(None, Ok(Vec::new()), Err("database is locked".to_string()));
    assert_eq!(
        view,
        LastSyncView::Never,
        "读游标失败只能降级成 Never，绝不能是 Err"
    );
    let notice = notice.expect("a degraded read must leave an observable trace");
    assert_single_line_notice(&notice);
    assert!(notice.contains("last sync time"), "{notice}");
    assert!(notice.contains("database is locked"), "{notice}");
}

#[test]
fn adapter_read_failure_assumes_a_non_web_scope_and_keeps_the_history() {
    let (view, notice) = fold_last_sync_view(
        Some("codex"),
        Err("database is locked".to_string()),
        Ok(Some("2026-12-11T01:20:03+00:00".to_string())),
    );
    assert_eq!(
        view,
        LastSyncView::At("2026-12-11T01:20:03+00:00".to_string()),
        "判不出 web 作用域时应按非 web 继续读历史时间，而不是放弃"
    );
    let notice = notice.expect("the degraded scope decision must leave a trace");
    assert_single_line_notice(&notice);
    assert!(notice.contains("adapters"), "{notice}");
}

#[test]
fn both_reads_failing_still_yields_one_single_line_notice() {
    let (view, notice) = fold_last_sync_view(
        Some("codex"),
        Err("adapters unavailable".to_string()),
        Err("cursors unavailable".to_string()),
    );
    assert_eq!(view, LastSyncView::Never);
    let notice = notice.expect("two failures still produce one notice");
    assert_single_line_notice(&notice);
    assert!(notice.contains("adapters unavailable"), "{notice}");
    assert!(notice.contains("cursors unavailable"), "{notice}");
}

#[test]
fn web_scope_short_circuits_before_reading_the_cursor_table() {
    let (view, notice) = fold_last_sync_view(
        Some("qwen-web"),
        Ok(vec![adapter("qwen-web", &["read_session", "web_records"])]),
        Err("must not be read".to_string()),
    );
    assert_eq!(view, LastSyncView::WebScope);
    assert_eq!(notice, None, "web 作用域是正常态，不该告警");
}

#[test]
fn healthy_scope_reports_the_recorded_time_without_noise() {
    let (view, notice) = fold_last_sync_view(
        Some("codex"),
        Ok(vec![adapter("codex", &["read_session"])]),
        Ok(Some("2026-12-11T01:20:03+00:00".to_string())),
    );
    assert_eq!(
        view,
        LastSyncView::At("2026-12-11T01:20:03+00:00".to_string())
    );
    assert_eq!(notice, None);

    let (never, notice) = fold_last_sync_view(None, Ok(Vec::new()), Ok(None));
    assert_eq!(never, LastSyncView::Never);
    assert_eq!(notice, None);
}
