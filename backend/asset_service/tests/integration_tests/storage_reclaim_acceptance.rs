//! Wave 2-P0 存储回收契约的跨切片端到端验收（Issue #218 / #226）。
//!
//! 链路 3（索引代际与漂移根目录回收）依赖 `conversations` 搜索索引存储；
//! 纯内核链路 1（主库空间紧实）与链路 2（托管备份留存）位于
//! `backend/asset_core/tests/integration_tests/storage_reclaim_acceptance.rs`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use asset_service::conversation_search::{
    cleanup_old_generations_at, conversation_search_index_hash, measure_index_disk_usage,
    reclaim_orphan_index_roots_at, write_index_owner_marker, ORPHAN_INDEX_ROOT_QUIET_TTL,
    ORPHAN_TMP_TTL,
};
use chrono::Utc;
use uuid::Uuid;

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aiw-accept-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create sandbox");
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

fn set_mtime(path: &Path, modified: SystemTime) {
    fs::File::open(path)
        .or_else(|_| fs::File::options().write(true).open(path))
        .expect("open for mtime")
        .set_modified(modified)
        .expect("set mtime");
}

#[test]
fn index_generations_and_drifted_roots_are_reclaimed_without_touching_live_data() {
    let sandbox = Sandbox::new("index");
    let db_path = sandbox.path("app.db");
    fs::write(&db_path, b"sqlite").expect("create current db");

    let base = sandbox.path("conversation-search-index");
    let owner = base.join(conversation_search_index_hash(&db_path));
    let tenant = owner.join("aaaaaaaabbbbbbbb");
    fs::create_dir_all(tenant.join("generation-active")).expect("create active generation");
    fs::create_dir_all(tenant.join("generation-previous")).expect("create previous generation");
    fs::create_dir_all(tenant.join("generation-orphan-1")).expect("create orphan 1");
    fs::create_dir_all(tenant.join("generation-orphan-2")).expect("create orphan 2");
    fs::create_dir_all(tenant.join("generation-abandoned.tmp")).expect("create stale temp");
    for (name, bytes) in [
        ("generation-active", 8_u8),
        ("generation-previous", 8),
        ("generation-orphan-1", 64),
        ("generation-orphan-2", 32),
        ("generation-abandoned.tmp", 128),
    ] {
        fs::write(
            tenant.join(name).join("payload"),
            vec![0_u8; bytes as usize],
        )
        .expect("write generation payload");
    }
    let now = SystemTime::now();
    // 代际名是 uuid，mtime 是唯一的先后信号：上一代必须比孤儿代更新。
    set_mtime(
        &tenant.join("generation-active"),
        now - Duration::from_secs(600),
    );
    set_mtime(
        &tenant.join("generation-previous"),
        now - Duration::from_secs(1200),
    );
    set_mtime(
        &tenant.join("generation-orphan-1"),
        now - Duration::from_secs(1800),
    );
    set_mtime(
        &tenant.join("generation-orphan-2"),
        now - Duration::from_secs(2400),
    );
    set_mtime(
        &tenant.join("generation-abandoned.tmp"),
        now - ORPHAN_TMP_TTL - Duration::from_secs(60),
    );

    // 漂移目录：归属标记指向一个已经消失的库。
    let drifted = base.join("0123456789abcdef");
    fs::create_dir_all(drifted.join("tenant")).expect("create drifted root");
    fs::write(drifted.join("tenant").join("payload"), vec![0_u8; 256]).expect("write drifted");
    write_index_owner_marker(&drifted, &sandbox.path("moved-away.db"), Utc::now())
        .expect("write drifted marker");

    // 另一个库仍在的索引根目录：无标记且超过静默期，也必须保留。
    let live_db = sandbox.path("second.db");
    fs::write(&live_db, b"sqlite").expect("create second db");
    let live_root = base.join(conversation_search_index_hash(&live_db));
    fs::create_dir_all(live_root.join("tenant")).expect("create live root");
    fs::write(live_root.join("tenant").join("payload"), vec![0_u8; 16]).expect("write live");
    set_mtime(
        &live_root,
        now - ORPHAN_INDEX_ROOT_QUIET_TTL - Duration::from_secs(86_400),
    );

    let usage_before =
        measure_index_disk_usage(&tenant, Some("generation-active"), None).expect("measure before");
    println!(
        "[index] before: active={} total={} orphans={}",
        usage_before.active_size_bytes,
        usage_before.total_disk_bytes,
        usage_before.orphan_generation_count
    );
    assert_eq!(usage_before.orphan_generation_count, 3);

    let generations = cleanup_old_generations_at(&tenant, "generation-active", now);
    println!(
        "[index] generations removed {} dirs / {} bytes, previous kept = {:?}, protected temps = {}",
        generations.removed_generations,
        generations.removed_bytes,
        generations.retained_previous,
        generations.protected_temporary_generations
    );
    assert_eq!(generations.removed_generations, 3);
    assert_eq!(
        generations.retained_previous.as_deref(),
        Some("generation-previous")
    );
    assert!(!tenant.join("generation-orphan-1").exists());
    assert!(!tenant.join("generation-orphan-2").exists());
    assert!(!tenant.join("generation-abandoned.tmp").exists());
    assert!(tenant.join("generation-active").exists());
    assert!(tenant.join("generation-previous").exists());

    let roots = reclaim_orphan_index_roots_at(&base, &db_path, now);
    println!(
        "[index] roots removed {} / {} bytes, retained {}, skipped {}",
        roots.removed_roots.len(),
        roots.removed_bytes,
        roots.retained_roots,
        roots.skipped_roots
    );
    assert_eq!(roots.removed_roots, vec!["0123456789abcdef".to_string()]);
    assert!(!drifted.exists());
    assert!(
        live_root.exists(),
        "live sibling database root must survive"
    );
    assert!(owner.exists(), "the current database root must survive");

    let usage_after =
        measure_index_disk_usage(&tenant, Some("generation-active"), None).expect("measure after");
    assert_eq!(usage_after.orphan_generation_count, 0);
    assert!(usage_after.total_disk_bytes < usage_before.total_disk_bytes);
}
