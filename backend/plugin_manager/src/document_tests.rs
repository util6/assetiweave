use chrono::TimeZone;
use chrono::Utc;

use super::*;

fn at(day: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, 30, 0).unwrap()
}

fn doc(origin: RegistryDocumentOrigin) -> RegistryDocument {
    RegistryDocument::new(
        "com.assetiweave.market",
        b"{}".to_vec(),
        Some("\"abc123\"".to_string()),
        at(1),
        origin,
    )
}

#[test]
fn accessors_expose_bytes_verbatim() {
    let raw = vec![0x7b, 0xff, 0x00, 0x7d];
    let document = RegistryDocument::new(
        "com.assetiweave.market",
        raw.clone(),
        None,
        at(3),
        RegistryDocumentOrigin::Remote,
    );

    assert_eq!(document.bytes(), raw.as_slice());
    assert_eq!(document.namespace(), "com.assetiweave.market");
    assert_eq!(document.fetched_at(), at(3));
    assert_eq!(document.etag(), None);
}

#[test]
fn remote_fetch_has_no_cached_at() {
    assert_eq!(doc(RegistryDocumentOrigin::Remote).cached_at(), None);
    assert!(!doc(RegistryDocumentOrigin::Remote).is_from_disk());
}

#[test]
fn revalidated_document_reports_cache_timestamp() {
    let document = doc(RegistryDocumentOrigin::RemoteNotModified);

    assert_eq!(document.cached_at(), Some(at(1)));
    assert!(document.is_from_disk());
}

#[test]
fn offline_reuse_reports_cache_timestamp() {
    let document = doc(RegistryDocumentOrigin::CachedAfterFailure);

    assert_eq!(document.cached_at(), Some(at(1)));
    assert!(document.is_from_disk());
}

#[test]
fn local_directory_source_has_no_cache_timestamp() {
    let document = doc(RegistryDocumentOrigin::LocalDirectory);

    assert_eq!(document.cached_at(), None);
    assert!(document.is_from_disk());
}
