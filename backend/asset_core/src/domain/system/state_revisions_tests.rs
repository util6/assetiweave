use super::*;

#[test]
fn domain_identifiers_are_stable_and_round_trip() {
    let expected = [
        (StateDomain::Conversations, "conversations"),
        (StateDomain::Adapters, "adapters"),
        (StateDomain::Accounts, "accounts"),
        (StateDomain::AssetSources, "asset_sources"),
        (StateDomain::Settings, "settings"),
        (StateDomain::Tenants, "tenants"),
    ];
    assert_eq!(StateDomain::ALL.len(), expected.len());
    for (domain, identifier) in expected {
        assert_eq!(domain.as_str(), identifier);
        assert_eq!(StateDomain::parse(identifier), Some(domain));
    }
}

#[test]
fn unknown_persisted_identifiers_are_rejected() {
    assert_eq!(StateDomain::parse("conversation"), None);
    assert_eq!(StateDomain::parse(""), None);
    assert_eq!(StateDomain::parse("TASKS"), None);
}

#[test]
fn snapshot_reports_missing_domains_as_zero() {
    let mut revisions = StateRevisions::new();
    revisions.set(StateDomain::Adapters, 7);

    assert_eq!(revisions.revision(StateDomain::Adapters), 7);
    assert_eq!(revisions.revision(StateDomain::Conversations), 0);
    assert_eq!(revisions.entries().count(), 6);
    assert_eq!(
        revisions.entries().collect::<Vec<_>>(),
        vec![
            (StateDomain::Conversations, 0),
            (StateDomain::Adapters, 7),
            (StateDomain::Accounts, 0),
            (StateDomain::AssetSources, 0),
            (StateDomain::Settings, 0),
            (StateDomain::Tenants, 0),
        ]
    );
}

#[test]
fn snapshot_rejects_negative_revisions() {
    let mut revisions = StateRevisions::new();
    revisions.set(StateDomain::Settings, -3);
    assert_eq!(revisions.revision(StateDomain::Settings), 0);
}
