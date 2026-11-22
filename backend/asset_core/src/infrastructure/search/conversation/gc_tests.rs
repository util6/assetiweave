use super::*;
use crate::backend::infrastructure::search::conversation::ownership::{
    write_index_owner_marker, INDEX_OWNER_SCHEMA_VERSION,
};
use crate::backend::infrastructure::search::conversation::storage::conversation_search_index_hash;
use chrono::Utc;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use uuid::Uuid;

const HOUR: Duration = Duration::from_secs(60 * 60);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aiw-index-gc-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    fn index_root(&self) -> PathBuf {
        self.root.join("conversation-search-index")
    }

    fn database_path(&self) -> PathBuf {
        self.root.join("app.db")
    }

    /// 建一个代际目录，写入指定字节数，并把目录 mtime 拨到 `age` 之前。
    fn generation(&self, name: &str, bytes: usize, age: Duration) -> PathBuf {
        let path = self.index_root().join(name);
        fs::create_dir_all(&path).expect("create generation");
        fs::write(path.join("documents.bin"), vec![0_u8; bytes]).expect("write payload");
        set_directory_age(&path, age);
        path
    }

    fn sibling(&self, name: &str, age: Duration) -> PathBuf {
        let path = self.index_root().join(name);
        fs::create_dir_all(path.join("tenant")).expect("create sibling root");
        fs::write(path.join("tenant").join("payload.bin"), vec![0_u8; 32]).expect("write sibling");
        set_directory_age(&path, age);
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

fn set_directory_age(path: &Path, age: Duration) {
    let modified = SystemTime::now()
        .checked_sub(age)
        .expect("subtract age from now");
    let handle = fs::File::open(path).expect("open directory handle");
    handle
        .set_modified(modified)
        .expect("set directory modification time");
}

#[test]
fn cleanup_keeps_active_and_previous_generation_only() {
    let fixture = Fixture::new("previous");
    let oldest = fixture.generation("generation-oldest", 16, 3 * HOUR);
    let previous = fixture.generation("generation-previous", 16, 2 * HOUR);
    let active = fixture.generation("generation-active", 16, HOUR);

    let report = cleanup_old_generations(&fixture.index_root(), "generation-active");

    assert_eq!(
        report.retained_previous.as_deref(),
        Some("generation-previous")
    );
    assert_eq!(report.removed_generations, 1);
    assert!(!oldest.exists());
    assert!(previous.exists());
    assert!(active.exists());
    assert_eq!(report.removed_bytes, 16);
}

#[test]
fn cleanup_removes_stale_temporary_generations_but_protects_fresh_ones() {
    let fixture = Fixture::new("tmp");
    let active = fixture.generation("generation-active", 8, HOUR);
    let previous = fixture.generation("generation-previous", 8, 2 * HOUR);
    let stale = fixture.generation("generation-stale.tmp", 64, 25 * HOUR);
    let fresh = fixture.generation("generation-fresh.tmp", 32, HOUR);

    let report = cleanup_old_generations(&fixture.index_root(), "generation-active");

    assert!(
        !stale.exists(),
        "temporary generation older than the TTL must be reclaimed"
    );
    assert!(
        fresh.exists(),
        "temporary generation inside the grace TTL must survive"
    );
    assert!(active.exists());
    assert!(previous.exists());
    assert_eq!(report.removed_generations, 1);
    assert_eq!(report.removed_bytes, 64);
    assert_eq!(report.protected_temporary_generations, 1);
}

#[test]
fn cleanup_never_removes_the_active_generation_even_when_it_is_the_oldest() {
    let fixture = Fixture::new("active-oldest");
    let active = fixture.generation("generation-active", 8, 10 * HOUR);
    fixture.generation("generation-newer", 8, HOUR);

    let report = cleanup_old_generations(&fixture.index_root(), "generation-active");

    assert!(active.exists());
    assert_eq!(
        report.retained_previous.as_deref(),
        Some("generation-newer")
    );
    assert_eq!(report.removed_generations, 0);
}

#[test]
fn cleanup_is_idempotent_once_the_tree_is_converged() {
    let fixture = Fixture::new("idempotent");
    fixture.generation("generation-a", 8, 3 * HOUR);
    fixture.generation("generation-b", 8, 2 * HOUR);
    fixture.generation("generation-c", 8, HOUR);

    let first = cleanup_old_generations(&fixture.index_root(), "generation-c");
    assert_eq!(first.removed_generations, 1);

    let second = cleanup_old_generations(&fixture.index_root(), "generation-c");
    assert_eq!(second.removed_generations, 0);
    assert_eq!(second.removed_bytes, 0);
    assert_eq!(second.retained_previous.as_deref(), Some("generation-b"));
}

#[test]
fn cleanup_on_a_missing_root_is_a_no_op() {
    let fixture = Fixture::new("missing-root");
    let report = cleanup_old_generations(&fixture.index_root(), "generation-any");
    assert_eq!(report, GenerationCleanupReport::default());
}

#[test]
fn temporary_only_cleanup_never_touches_published_generations() {
    let fixture = Fixture::new("temporary-only");
    let published = fixture.generation("generation-published", 8, 40 * 24 * HOUR);
    let stale = fixture.generation("generation-stale.tmp", 24, 26 * HOUR);

    let report =
        cleanup_orphan_temporary_generations(&fixture.index_root(), None, SystemTime::now());

    assert!(
        published.exists(),
        "published generations must survive a failure-path cleanup"
    );
    assert!(!stale.exists());
    assert_eq!(report.removed_generations, 1);
    assert_eq!(report.removed_bytes, 24);
}

#[test]
fn reclaim_removes_a_root_whose_database_is_gone() {
    let fixture = Fixture::new("drift-dead");
    let drifted = fixture.sibling("0123456789abcdef", HOUR);
    let missing_db = fixture.root.join("moved-away.db");
    write_index_owner_marker(&drifted, &missing_db, Utc::now()).expect("write marker");

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert_eq!(report.removed_roots, vec!["0123456789abcdef".to_string()]);
    assert!(!drifted.exists());
    assert!(report.removed_bytes >= 32);
}

#[test]
fn reclaim_keeps_a_root_whose_database_still_exists() {
    let fixture = Fixture::new("drift-alive");
    let alive_db = fixture.root.join("other.db");
    fs::write(&alive_db, b"sqlite").expect("create other database");
    let alive_root = fixture.sibling("fedcba9876543210", 400 * 24 * HOUR);
    write_index_owner_marker(&alive_root, &alive_db, Utc::now()).expect("write marker");

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(
        alive_root.exists(),
        "sibling with a live database must survive"
    );
    assert!(report.removed_roots.is_empty());
    assert_eq!(report.retained_roots, 1);
}

#[test]
fn reclaim_protects_unmarked_roots_inside_the_quiet_period() {
    let fixture = Fixture::new("quiet-inside");
    let fresh = fixture.sibling("aaaaaaaaaaaaaaaa", HOUR);

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(fresh.exists());
    assert!(report.removed_roots.is_empty());
}

#[test]
fn reclaim_removes_unmarked_roots_past_the_quiet_period() {
    let fixture = Fixture::new("quiet-past");
    let stale = fixture.sibling(
        "bbbbbbbbbbbbbbbb",
        ORPHAN_INDEX_ROOT_QUIET_TTL + Duration::from_secs(24 * 60 * 60),
    );

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(!stale.exists());
    assert_eq!(report.removed_roots, vec!["bbbbbbbbbbbbbbbb".to_string()]);
}

#[test]
fn reclaim_never_removes_the_current_database_root_even_without_a_marker() {
    let fixture = Fixture::new("current");
    let current = index_root_owner_directory(&fixture.database_path());
    fs::create_dir_all(current.join("tenant")).expect("create current root");
    set_directory_age(
        &current,
        ORPHAN_INDEX_ROOT_QUIET_TTL + Duration::from_secs(24 * 60 * 60),
    );

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(current.exists());
    assert!(report.removed_roots.is_empty());
}

#[test]
fn reclaim_keeps_unmarked_roots_that_match_a_live_sibling_database() {
    // 存量索引目录没有 owner.json；只要同级库文件还在，就算闲置超期也必须保留。
    let fixture = Fixture::new("live-sibling");
    let other_db = fixture.root.join("other.db");
    fs::write(&other_db, b"sqlite").expect("create other database");
    let hash = conversation_search_index_hash(&other_db);
    let live_root = fixture.index_root().join(&hash);
    fs::create_dir_all(live_root.join("tenant")).expect("create live root");
    fs::write(live_root.join("tenant").join("payload.bin"), vec![0_u8; 16])
        .expect("write live root payload");
    set_directory_age(
        &live_root,
        ORPHAN_INDEX_ROOT_QUIET_TTL + Duration::from_secs(24 * 60 * 60),
    );

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(
        live_root.exists(),
        "an unmarked root belonging to a live sibling database must survive"
    );
    assert!(report.removed_roots.is_empty());
}

#[test]
fn reclaim_skips_directories_that_are_not_hash_roots() {
    let fixture = Fixture::new("non-hash");
    let not_hash = fixture.sibling("not-a-hash-root", 400 * 24 * HOUR);

    let report = reclaim_orphan_index_roots(&fixture.index_root(), &fixture.database_path());

    assert!(not_hash.exists());
    assert_eq!(report.retained_roots, 1);
}

#[test]
fn owner_marker_schema_version_is_pinned_by_the_gc_contract() {
    // 巡检只信任当前 schema，一旦版本演进，旧目录自动退回静默期兜底。
    assert_eq!(INDEX_OWNER_SCHEMA_VERSION, 1);
}
