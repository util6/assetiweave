use super::*;
use agent_contracts::DriverKind;

#[test]
fn runtime_source_roundtrips_wire_values() {
    assert_eq!(RuntimeSource::SystemPath.as_str(), "system_path");
    assert_eq!(
        RuntimeSource::parse("managed"),
        Some(RuntimeSource::Managed)
    );
    assert_eq!(RuntimeSource::parse("nope"), None);
}

#[test]
fn instance_record_preserves_timestamps_and_ids() {
    let now = Utc::now();
    let config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("codex-work").expect("id"),
        DriverKind::Codex,
    );
    let record = ProviderInstanceRecord::new(config, now);
    assert_eq!(record.instance_id().as_str(), "codex-work");
    assert_eq!(record.driver(), &DriverKind::Codex);
    assert_eq!(record.created_at, now);
    assert_eq!(record.updated_at, now);
}
