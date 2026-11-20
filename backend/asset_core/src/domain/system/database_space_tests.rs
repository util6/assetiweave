use super::*;

#[test]
fn freelist_ratio_matches_deleted_page_share() {
    assert_eq!(freelist_ratio(75, 100), 0.75);
    assert_eq!(freelist_ratio(0, 100), 0.0);
}

#[test]
fn freelist_ratio_is_zero_for_empty_database() {
    assert_eq!(freelist_ratio(0, 0), 0.0);
    // 禁止除零产生 NaN / inf。
    assert!(freelist_ratio(3, 0).is_finite());
}

#[test]
fn health_from_pragmas_derives_ratio_from_raw_counts() {
    let health = DatabaseSpaceHealth::from_pragmas(4096, 200, 50, 819_200, 0, "wal");

    assert_eq!(health.page_size, 4096);
    assert_eq!(health.page_count, 200);
    assert_eq!(health.freelist_count, 50);
    assert_eq!(health.freelist_ratio, 0.25);
    assert_eq!(health.database_bytes, 819_200);
    assert_eq!(health.auto_vacuum_mode, 0);
    assert_eq!(health.journal_mode, "wal");
}

#[test]
fn vacuum_mode_serializes_to_contract_strings() {
    for (mode, expected) in [
        (DatabaseSpaceVacuumMode::Full, "\"full\""),
        (DatabaseSpaceVacuumMode::Incremental, "\"incremental\""),
        (DatabaseSpaceVacuumMode::Skipped, "\"skipped\""),
    ] {
        assert_eq!(serde_json::to_string(&mode).unwrap(), expected);
    }
}

#[test]
fn reclaim_report_serializes_contract_field_names() {
    let report = DatabaseSpaceReclaimReport {
        mode_before: 0,
        mode_after: 2,
        pages_before: 100,
        pages_after: 40,
        freelist_before: 60,
        freelist_after: 0,
        bytes_before: 409_600,
        bytes_after: 163_840,
        vacuum_mode: DatabaseSpaceVacuumMode::Full,
        degraded: false,
        degraded_reason: None,
        duration_ms: 12,
    };

    let value = serde_json::to_value(&report).unwrap();
    for field in [
        "mode_before",
        "mode_after",
        "pages_before",
        "pages_after",
        "freelist_before",
        "freelist_after",
        "bytes_before",
        "bytes_after",
        "vacuum_mode",
        "degraded",
        "degraded_reason",
        "duration_ms",
    ] {
        assert!(value.get(field).is_some(), "missing field {field}");
    }
    assert_eq!(value["vacuum_mode"], "full");
}
