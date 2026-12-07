use std::collections::BTreeMap;

use super::{decode, encode};

#[test]
fn decodes_missing_blob_as_empty() {
    assert!(decode(None).is_empty());
}

#[test]
fn round_trips_a_secret_map() {
    let mut secrets = BTreeMap::new();
    secrets.insert("OPENAI_API_KEY".to_string(), "sk-live".to_string());
    let bytes = encode(&secrets);
    assert_eq!(decode(Some(&bytes)), secrets);
}

#[test]
fn corrupt_blob_degrades_to_empty_instead_of_failing() {
    assert!(decode(Some(b"not json")).is_empty());
}
