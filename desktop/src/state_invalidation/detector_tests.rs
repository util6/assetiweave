use super::{Observation, RevisionDetector};
use crate::backend::domain::{StateDomain, StateRevisions};

fn snapshot(entries: &[(StateDomain, i64)]) -> StateRevisions {
    let mut revisions = StateRevisions::new();
    for (domain, revision) in entries {
        revisions.set(*domain, *revision);
    }
    revisions
}

#[test]
fn first_observation_adopts_the_baseline_without_reporting() {
    let mut detector = RevisionDetector::new();
    let observation = detector.observe("tenant-a", &snapshot(&[(StateDomain::Conversations, 7)]));

    assert_eq!(observation, Observation::Initialized);
    assert!(observation.advanced_domains().is_empty());
    assert_eq!(detector.tenant_id(), Some("tenant-a"));
    assert_eq!(detector.baseline().revision(StateDomain::Conversations), 7);
}

#[test]
fn only_the_advanced_domain_is_reported() {
    let mut detector = RevisionDetector::new();
    detector.observe("tenant-a", &snapshot(&[(StateDomain::Conversations, 3)]));
    let observation = detector.observe("tenant-a", &snapshot(&[(StateDomain::Conversations, 4)]));

    assert_eq!(
        observation.advanced_domains(),
        &[StateDomain::Conversations],
        "a conversation bump must not drag adapters or settings along"
    );
}

#[test]
fn the_same_revision_is_never_reported_twice() {
    let mut detector = RevisionDetector::new();
    detector.observe("tenant-a", &snapshot(&[(StateDomain::Conversations, 1)]));
    let observed = snapshot(&[(StateDomain::Conversations, 2)]);

    assert_eq!(
        detector.observe("tenant-a", &observed),
        Observation::Advanced(vec![StateDomain::Conversations])
    );
    assert_eq!(
        detector.observe("tenant-a", &observed),
        Observation::Unchanged
    );
    assert_eq!(
        detector.observe("tenant-a", &observed),
        Observation::Unchanged
    );
}

#[test]
fn several_domains_advance_as_a_single_aggregated_observation() {
    let mut detector = RevisionDetector::new();
    detector.observe("tenant-a", &snapshot(&[]));
    let observation = detector.observe(
        "tenant-a",
        &snapshot(&[
            (StateDomain::Adapters, 2),
            (StateDomain::Settings, 1),
            (StateDomain::Conversations, 0),
        ]),
    );

    assert_eq!(
        observation.advanced_domains(),
        &[StateDomain::Adapters, StateDomain::Settings],
        "reported in the stable domain order so the payload is deterministic"
    );
}

#[test]
fn tenant_switch_resets_the_baseline_and_emits_nothing() {
    let mut detector = RevisionDetector::new();
    detector.observe(
        "tenant-a",
        &snapshot(&[(StateDomain::Conversations, 9), (StateDomain::Adapters, 9)]),
    );

    let observation = detector.observe(
        "tenant-b",
        &snapshot(&[(StateDomain::Conversations, 1), (StateDomain::Settings, 4)]),
    );

    assert_eq!(observation, Observation::TenantChanged);
    assert!(observation.advanced_domains().is_empty());
    assert_eq!(detector.tenant_id(), Some("tenant-b"));
    assert_eq!(detector.baseline().revision(StateDomain::Conversations), 1);

    // Switching back re-adopts tenant A rather than diffing against tenant B.
    assert_eq!(
        detector.observe(
            "tenant-a",
            &snapshot(&[(StateDomain::Conversations, 9), (StateDomain::Adapters, 9)])
        ),
        Observation::TenantChanged
    );
}

#[test]
fn a_backwards_history_resets_the_baseline_silently() {
    let mut detector = RevisionDetector::new();
    detector.observe(
        "tenant-a",
        &snapshot(&[(StateDomain::Conversations, 5), (StateDomain::Adapters, 5)]),
    );

    let observation = detector.observe(
        "tenant-a",
        &snapshot(&[(StateDomain::Conversations, 1), (StateDomain::Adapters, 0)]),
    );

    assert_eq!(observation, Observation::BaselineReset);
    assert!(observation.advanced_domains().is_empty());
    assert_eq!(detector.baseline().revision(StateDomain::Conversations), 1);

    // Converged again: the next real bump is reported exactly once.
    assert_eq!(
        detector
            .observe(
                "tenant-a",
                &snapshot(&[(StateDomain::Conversations, 2), (StateDomain::Adapters, 0)])
            )
            .advanced_domains(),
        &[StateDomain::Conversations]
    );
}
