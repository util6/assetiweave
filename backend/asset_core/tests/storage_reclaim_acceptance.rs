//! Wave 2-P0 存储回收契约的端到端验收（Issue #218 / #226）。
//!
//! 三条链路都在**真实文件**上跑，断言的是字节级效果而不是模拟调用：
//! 1. 主库空间紧实：`freelist` 归零、库体积真实变小；
//! 2. 托管备份留存：只淘汰自己产的备份，外部 `.bak_*` 原样保留；
//! 3. 索引代际与漂移目录回收：孤儿代与漂移根目录真的从磁盘上消失，
//!    而活跃代、上一代、仍在使用的其它库索引一个都不能少。
//!
//! 用 `cargo test -p asset_core --test storage_reclaim_acceptance -- --nocapture`
//! 可以看到每一步的真实字节数字。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use asset_core::domain::system::database_space::DatabaseSpaceVacuumMode;
use asset_core::infrastructure::backup::{
    apply_backup_retention, backup_database_to_directories, BackupRetentionPolicy,
    DatabaseBackupTarget, DEFAULT_MAX_MANAGED_FILES,
};
use asset_core::infrastructure::search::conversation::gc::{
    cleanup_old_generations_at, reclaim_orphan_index_roots_at, ORPHAN_INDEX_ROOT_QUIET_TTL,
    ORPHAN_TMP_TTL,
};
use asset_core::infrastructure::search::conversation::storage::measure_index_disk_usage;
use asset_core::infrastructure::search::conversation::{
    conversation_search_index_hash, write_index_owner_marker,
};
use asset_core::infrastructure::sqlite_space::{
    read_database_space_health, reclaim_database_space, DatabaseSpaceReclaimOptions,
    AUTO_VACUUM_INCREMENTAL,
};
use chrono::Utc;
use rusqlite::{params, Connection};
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

/// 造一个真实碎片化的库：写满再删，留下大量空闲页。
fn seed_fragmented_database(db_path: &Path, rows: usize) -> i64 {
    let conn = Connection::open(db_path).expect("open source db");
    conn.execute_batch(
        "PRAGMA auto_vacuum = NONE;
         PRAGMA journal_mode = WAL;
         CREATE TABLE payloads (id INTEGER PRIMARY KEY, body BLOB NOT NULL);",
    )
    .expect("seed schema");
    {
        let mut statement = conn
            .prepare("INSERT INTO payloads (body) VALUES (?1)")
            .expect("prepare insert");
        let chunk = vec![0x5au8; 4096];
        for _ in 0..rows {
            statement
                .execute(params![chunk.as_slice()])
                .expect("insert payload");
        }
    }
    conn.execute("DELETE FROM payloads WHERE id > 1", [])
        .expect("fragment table");
    drop(conn);
    i64::try_from(fs::metadata(db_path).expect("source metadata").len()).unwrap_or(i64::MAX)
}

#[tokio::test]
async fn main_database_reclaim_releases_real_bytes() {
    let sandbox = Sandbox::new("db");
    let db_path = sandbox.path("app.db");
    let fragmented_bytes = seed_fragmented_database(&db_path, 400);

    let before = read_database_space_health(&db_path).expect("health before");
    assert!(
        before.freelist_ratio > 0.5,
        "fixture must be visibly bloated, got {}",
        before.freelist_ratio
    );
    assert_eq!(before.auto_vacuum_mode, 0);

    let report = reclaim_database_space(&db_path, &DatabaseSpaceReclaimOptions::default())
        .await
        .expect("reclaim space");

    println!(
        "[db] pages {} -> {}, freelist {} -> {}, bytes {} -> {} ({} freed, {} ms), mode {} -> {}",
        report.pages_before,
        report.pages_after,
        report.freelist_before,
        report.freelist_after,
        report.bytes_before,
        report.bytes_after,
        report.bytes_before - report.bytes_after,
        report.duration_ms,
        report.mode_before,
        report.mode_after
    );

    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Full);
    assert_eq!(report.mode_after, AUTO_VACUUM_INCREMENTAL);
    assert_eq!(report.freelist_after, 0);
    assert!(!report.degraded);
    assert!(
        report.bytes_after * 2 < fragmented_bytes,
        "reclaim should at least halve a heavily fragmented database: {} -> {}",
        fragmented_bytes,
        report.bytes_after
    );

    // 第二次只做渐进回收：不再有全量重写。
    let second = reclaim_database_space(&db_path, &DatabaseSpaceReclaimOptions::default())
        .await
        .expect("second reclaim");
    assert_ne!(second.vacuum_mode, DatabaseSpaceVacuumMode::Full);
    assert!(!second.degraded);
}

#[test]
fn backup_snapshot_degrades_visibly_and_retention_protects_foreign_files() {
    let sandbox = Sandbox::new("backup");
    let db_path = sandbox.path("app.db");
    seed_fragmented_database(&db_path, 200);

    let target_dir = sandbox.path("backups");
    fs::create_dir_all(&target_dir).expect("create backup dir");
    let now = SystemTime::now();
    for index in 0..12 {
        let path = target_dir.join(format!(
            "assetiweave-app-20250101-{index:06}-{index:08x}.db"
        ));
        fs::write(&path, vec![0_u8; 32]).expect("write managed backup");
        set_mtime(&path, now - Duration::from_secs(3600 * (index as u64 + 1)));
    }
    let manual = target_dir.join("app.db.bak_1793541197");
    fs::write(&manual, vec![0_u8; 16]).expect("write manual backup");

    let report = backup_database_to_directories(&db_path, std::slice::from_ref(&target_dir))
        .expect("backup database");
    assert_eq!(report.targets.len(), 1);
    assert!(!report.degraded, "healthy VACUUM INTO must not degrade");

    let target: &DatabaseBackupTarget = &report.targets[0];
    assert!(target.compacted);
    assert_eq!(target.degraded_reason, None);
    assert!(Path::new(&target.backup_path).is_file());

    println!(
        "[backup] created {} (compacted={}), retention removed {} files / {} bytes, kept {}",
        target.backup_path,
        target.compacted,
        target.retention.removed_files.len(),
        target.retention.removed_bytes,
        target.retention.kept_files
    );

    assert_eq!(target.retention.kept_files, DEFAULT_MAX_MANAGED_FILES);
    assert_eq!(target.retention.removed_files.len(), 3);
    assert!(
        manual.is_file(),
        "foreign .bak_* files must never be deleted"
    );
    assert_eq!(target.retention.unmanaged_files, 1);

    // 再跑一次留存：已收敛，不应继续删。
    let again = apply_backup_retention(&target_dir, &BackupRetentionPolicy::default())
        .expect("retention again");
    assert_eq!(again.removed_files.len(), 0);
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
