use agent_contracts::provider::InteractionMode;
use agent_contracts::{
    DriverKind, PromptContextNote, ProviderCapabilities, ProviderError, ProviderInstanceConfig,
    ProviderInstanceId, ProviderThreadId,
};

use super::AdapterRuntime;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::GenericAcp,
    )
}

#[test]
fn rejects_config_addressed_to_another_instance() {
    let runtime =
        AdapterRuntime::new(config("alpha"), ProviderCapabilities::default()).expect("runtime");
    assert!(runtime
        .assert_instance(&ProviderInstanceId::parse("alpha").expect("instance"))
        .is_ok());
    let error = runtime
        .assert_instance(&ProviderInstanceId::parse("beta").expect("instance"))
        .expect_err("must reject");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

#[test]
fn capability_gate_returns_structured_unsupported_error() {
    let runtime =
        AdapterRuntime::new(config("alpha"), ProviderCapabilities::default()).expect("runtime");
    let error = runtime
        .require_capability(false, "active_steering")
        .expect_err("must reject");
    match error {
        ProviderError::UnsupportedCapability { capability, .. } => {
            assert_eq!(capability, "active_steering");
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn packs_prompt_with_handoff_and_context() {
    let runtime =
        AdapterRuntime::new(config("alpha"), ProviderCapabilities::default()).expect("runtime");
    let packed = runtime.pack_prompt(
        "hello",
        InteractionMode::Default,
        Some("handoff summary".to_string()),
        vec![PromptContextNote {
            key: "workspace".to_string(),
            text: "repo".to_string(),
        }],
    );
    assert!(packed.text.starts_with("handoff summary"));
    assert!(packed.text.ends_with("hello"));
    assert_eq!(packed.raw_user_input, "hello");
    assert!(packed.inline_context_len > 0);
}

#[test]
fn binding_is_scoped_to_instance() {
    let runtime =
        AdapterRuntime::new(config("alpha"), ProviderCapabilities::default()).expect("runtime");
    let binding = runtime.binding(
        ProviderThreadId::parse("provider-thread-1").expect("thread"),
        Some("native-1".to_string()),
    );
    assert_eq!(binding.instance_id, *runtime.instance_id());
    assert_eq!(binding.driver, DriverKind::GenericAcp);
    assert_eq!(binding.native_thread_id.as_deref(), Some("native-1"));
}

#[test]
fn invalid_config_is_rejected_at_construction() {
    let mut config = config("alpha");
    config.launch_args.push("bad\0arg".to_string());
    let error = AdapterRuntime::new(config, ProviderCapabilities::default())
        .err()
        .expect("must reject");
    assert!(matches!(error, ProviderError::Validation { .. }));
}
