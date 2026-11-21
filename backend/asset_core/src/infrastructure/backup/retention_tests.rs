use super::*;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!("aiw-retention-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    /// 写入一份托管备份，`age` 越小越新。
    fn managed(&self, index: usize, bytes: usize, age: Duration) -> PathBuf {
        let path = self.root.join(format!(
            "assetiweave-app-20260101-0000{:02}-{:08x}.db",
            index, index as u32
        ));
        fs::write(&path, vec![0_u8; bytes]).expect("write managed backup");
        set_age(&path, age);
        path
    }

    fn unmanaged(&self, name: &str, bytes: usize) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, vec![0_u8; bytes]).expect("write unmanaged file");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

fn set_age(path: &Path, age: Duration) {
    let modified = SystemTime::now()
        .checked_sub(age)
        .expect("subtract age from now");
    fs::File::options()
        .write(true)
        .open(path)
        .expect("open backup file")
        .set_modified(modified)
        .expect("set backup mtime");
}

const HOUR: Duration = Duration::from_secs(60 * 60);

#[test]
fn retention_keeps_the_newest_managed_backups_and_evicts_the_rest() {
    let fixture = Fixture::new("count");
    let paths = (0..15)
        .map(|index| fixture.managed(index, 8, HOUR * (index as u32 + 1)))
        .collect::<Vec<_>>();

    let report = apply_backup_retention(&fixture.root, &BackupRetentionPolicy::default())
        .expect("apply retention");

    assert_eq!(report.kept_files, DEFAULT_MAX_MANAGED_FILES);
    assert_eq!(report.removed_files.len(), 5);
    assert_eq!(report.removed_bytes, 40);
    assert_eq!(report.kept_bytes, 80);
    // 最新 10 份保留，最旧 5 份被淘汰。
    for path in &paths[..10] {
        assert!(path.exists(), "{} should be kept", path.display());
    }
    for path in &paths[10..] {
        assert!(!path.exists(), "{} should be evicted", path.display());
    }
}

#[test]
fn retention_never_deletes_files_it_did_not_create() {
    let fixture = Fixture::new("unmanaged");
    fixture.managed(0, 8, HOUR);
    let manual = fixture.unmanaged("app.db.bak_20200101", 24);
    let notes = fixture.unmanaged("notes.txt", 4);
    let in_flight = fixture.unmanaged("assetiweave-app-20260101-999999-deadbeef.db.tmp", 16);

    let report = apply_backup_retention(&fixture.root, &BackupRetentionPolicy::default())
        .expect("apply retention");

    assert!(manual.exists(), "manual backups are never deleted");
    assert!(notes.exists());
    assert!(in_flight.exists(), "in-flight temp files are never deleted");
    assert_eq!(report.unmanaged_files, 3);
    assert_eq!(report.unmanaged_bytes, 44);
    assert_eq!(report.unmanaged_examples.len(), 3);
    assert_eq!(report.removed_files.len(), 0);
}

#[test]
fn retention_keeps_the_latest_backup_even_when_it_exceeds_the_byte_cap() {
    let fixture = Fixture::new("bytes");
    let newest = fixture.managed(0, 1024, HOUR);
    fixture.managed(1, 8, 2 * HOUR);

    let policy = BackupRetentionPolicy {
        max_managed_files: 10,
        max_managed_bytes: 16,
    };
    let report = apply_backup_retention(&fixture.root, &policy).expect("apply retention");

    assert!(newest.exists(), "the newest backup is never deleted");
    assert_eq!(report.kept_files, 1);
    assert_eq!(report.kept_bytes, 1024);
    assert_eq!(report.removed_files.len(), 1);
}

#[test]
fn retention_trims_by_total_bytes_while_under_the_count_cap() {
    let fixture = Fixture::new("byte-trim");
    let newest = fixture.managed(0, 40, HOUR);
    let middle = fixture.managed(1, 40, 2 * HOUR);
    let oldest = fixture.managed(2, 40, 3 * HOUR);

    let policy = BackupRetentionPolicy {
        max_managed_files: 10,
        max_managed_bytes: 100,
    };
    let report = apply_backup_retention(&fixture.root, &policy).expect("apply retention");

    assert!(newest.exists());
    assert!(middle.exists());
    assert!(!oldest.exists());
    assert_eq!(report.kept_files, 2);
    assert_eq!(report.kept_bytes, 80);
    assert_eq!(report.removed_bytes, 40);
}

#[test]
fn retention_on_a_missing_directory_is_a_no_op() {
    let fixture = Fixture::new("missing");
    let missing = fixture.root.join("absent");

    let report = apply_backup_retention(&missing, &BackupRetentionPolicy::default())
        .expect("apply retention on missing directory");

    assert_eq!(report, BackupRetentionReport::default());
}

#[test]
fn retention_on_an_empty_directory_reports_zeroes() {
    let fixture = Fixture::new("empty");

    let report = apply_backup_retention(&fixture.root, &BackupRetentionPolicy::default())
        .expect("apply retention on empty directory");

    assert_eq!(report, BackupRetentionReport::default());
    assert!(!report.removed_anything());
}

#[test]
fn retention_is_idempotent() {
    let fixture = Fixture::new("idempotent");
    for index in 0..12 {
        fixture.managed(index, 8, HOUR * (index as u32 + 1));
    }

    let first = apply_backup_retention(&fixture.root, &BackupRetentionPolicy::default())
        .expect("first retention");
    let second = apply_backup_retention(&fixture.root, &BackupRetentionPolicy::default())
        .expect("second retention");

    assert_eq!(first.removed_files.len(), 2);
    assert_eq!(second.removed_files.len(), 0);
    assert_eq!(second.kept_files, DEFAULT_MAX_MANAGED_FILES);
}

#[test]
fn retention_policy_defaults_match_the_documented_contract() {
    let policy = BackupRetentionPolicy::default();
    assert_eq!(policy.max_managed_files, 10);
    assert_eq!(policy.max_managed_bytes, 5 * 1024 * 1024 * 1024);
}
