use super::{StateInvalidatedPayload, PLUGIN_CONFIG_DOMAINS, STATE_INVALIDATED_EVENT};
use crate::backend::domain::StateDomain;

#[test]
fn event_name_never_collides_with_the_task_track() {
    assert_eq!(STATE_INVALIDATED_EVENT, "state-invalidated");
    assert!(
        !STATE_INVALIDATED_EVENT.contains("task-updated"),
        "ADR-0017 guard scans for the task-updated literal; this event must never match it"
    );
}

#[test]
fn payload_serializes_with_camel_case_tenant_id() {
    let payload = StateInvalidatedPayload::from_state_domains(
        "tenant-a",
        &[StateDomain::Conversations, StateDomain::Settings],
    )
    .expect("non-empty domains");

    assert_eq!(
        serde_json::to_string(&payload).expect("serialize"),
        r#"{"tenantId":"tenant-a","domains":["conversations","settings"]}"#
    );
}

#[test]
fn empty_domain_lists_never_produce_a_payload() {
    assert_eq!(
        StateInvalidatedPayload::from_state_domains("tenant-a", &[]),
        None
    );
}

#[test]
fn duplicate_domains_collapse_to_one_token() {
    let payload = StateInvalidatedPayload::from_state_domains(
        "tenant-a",
        &[StateDomain::Adapters, StateDomain::Adapters],
    )
    .expect("non-empty domains");

    assert_eq!(payload.domains, vec!["adapters".to_string()]);
}

#[test]
fn plugin_config_changes_report_plugins_and_adapters_together() {
    let payload = StateInvalidatedPayload::for_plugin_config("tenant-a");

    assert_eq!(payload.tenant_id, "tenant-a");
    assert_eq!(payload.domains, PLUGIN_CONFIG_DOMAINS);
    assert_eq!(
        serde_json::to_string(&payload).expect("serialize"),
        r#"{"tenantId":"tenant-a","domains":["plugins","adapters"]}"#
    );
}
