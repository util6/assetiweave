//! `Last sync:` 折叠的降级契约（#422 review A1）。
//!
//! 核心不变量：**读失败永不把 `conversation list` 拖成非零退出码**。
//! spec #422 要求「无论何种同步状态，均继续执行会话列表查询并以退出码 0 正常返回」，
//! 而游标表读失败（`SQLITE_BUSY`、锁竞争）在真机上完全可能发生。
//!
//! 这里测的是 [`fold_last_sync_view`] 这一层纯函数内核——它已经把所有 `Result`
//! 吃掉，`resolve_last_sync_view` 按输出格式决定打印到 stderr（Table）还是写日志（JSON）。
//! 因为返回类型里**没有** `Err` 分支，调用点也就不可能再写出 `?`。

use super::*;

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
    let (view, notice) = fold_last_sync_view(Err("database is locked".to_string()));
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
fn healthy_scope_reports_the_recorded_time_without_noise() {
    let (view, notice) = fold_last_sync_view(Ok(Some("2026-12-11T01:20:03+00:00".to_string())));
    assert_eq!(
        view,
        LastSyncView::At("2026-12-11T01:20:03+00:00".to_string())
    );
    assert_eq!(notice, None);

    let (never, notice) = fold_last_sync_view(Ok(None));
    assert_eq!(never, LastSyncView::Never);
    assert_eq!(notice, None);
}
