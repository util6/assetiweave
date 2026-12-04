//! #340 安装写路径流水线的纯函数级用例。
//!
//! 下载/解压/原子替换的失败语义与完成进度由唯一实现 `plugin_manager` 覆盖
//! （见 `artifact_tests::hash_mismatch_keeps_the_previous_version_runnable` 与
//! `artifact_tests::progress_ticks_are_byte_denominated_and_end_at_complete`）；
//! 这里只验证 asset_core 自己新增的两个行为：150ms 节流桥接与四态升级拦截。

use std::time::{Duration, Instant};

use plugin_manager::{ArtifactPhase, ArtifactProgress};

use super::{progress_tick_is_emittable, PROGRESS_THROTTLE};

fn tick(phase: ArtifactPhase, done: u64, total: u64) -> ArtifactProgress {
    ArtifactProgress::new(phase, done, total)
}

#[test]
fn progress_tick_emits_completion_immediately_even_within_throttle() {
    let now = Instant::now();
    let just_emitted = Some(now - Duration::from_millis(10));
    let complete = tick(ArtifactPhase::Complete, 100, 100);
    assert!(progress_tick_is_emittable(&complete, just_emitted, now));
}

#[test]
fn progress_tick_suppresses_rapid_cosmetic_ticks() {
    let now = Instant::now();
    let just_emitted = Some(now - Duration::from_millis(50));
    let download = tick(ArtifactPhase::Downloading, 10, 100);
    assert!(!progress_tick_is_emittable(&download, just_emitted, now));
}

#[test]
fn progress_tick_emits_after_throttle_window() {
    let now = Instant::now();
    let stale = Some(now - PROGRESS_THROTTLE - Duration::from_millis(1));
    let download = tick(ArtifactPhase::Downloading, 40, 100);
    assert!(progress_tick_is_emittable(&download, stale, now));
}

#[test]
fn progress_tick_emits_when_nothing_was_sent_yet() {
    let now = Instant::now();
    let download = tick(ArtifactPhase::Downloading, 0, 100);
    assert!(progress_tick_is_emittable(&download, None, now));
}

#[test]
fn ahead_of_remote_update_is_blocked() {
    use crate::backend::application::conversations::conversation_script_catalog::catalog_install::conversation_update_blocked;

    // 本地 2.0.0 领先目录 1.5.0 → “更新”必须被拦截。
    assert!(conversation_update_blocked(Some("2.0.0"), "1.5.0"));
    // 正常前进更新 / 未安装：不拦截。
    assert!(!conversation_update_blocked(Some("1.0.0"), "2.0.0"));
    assert!(!conversation_update_blocked(None, "2.0.0"));
    // 同版本不算 AheadOfRemote。
    assert!(!conversation_update_blocked(Some("1.0.0"), "1.0.0"));
}
