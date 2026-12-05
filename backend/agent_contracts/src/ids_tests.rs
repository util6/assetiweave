use super::*;

#[test]
fn provider_instance_id_validates_slug_rules() {
    assert!(ProviderInstanceId::parse("codex").is_ok());
    assert!(ProviderInstanceId::parse("antigravity_work-1").is_ok());
    assert_eq!(
        ProviderInstanceId::parse("  claude-personal  ")
            .expect("trimmed valid slug")
            .as_str(),
        "claude-personal"
    );

    assert!(ProviderInstanceId::parse("").is_err());
    assert!(ProviderInstanceId::parse("   ").is_err());
    assert!(ProviderInstanceId::parse("123invalid").is_err());
    assert!(ProviderInstanceId::parse("bad/slug").is_err());
    assert!(ProviderInstanceId::parse("a".repeat(65)).is_err());
}

#[test]
fn entity_ids_trim_and_reject_blank_or_nul() {
    let tid = ThreadId::parse("  thread-123  ").expect("valid thread id");
    assert_eq!(tid.as_str(), "thread-123");
    assert!(ThreadId::parse("   ").is_err());
    assert!(CommandId::parse("cmd\0bad").is_err());
    assert!(EnvironmentId::parse("x".repeat(257)).is_err());
}

#[test]
fn driver_kind_normalizes_builtins_and_preserves_custom_extensions() {
    assert_eq!(
        DriverKind::parse("antigravity").expect("antigravity"),
        DriverKind::Antigravity
    );
    assert_eq!(
        DriverKind::parse("claudeAgent").expect("claude alias"),
        DriverKind::Claude
    );
    assert_eq!(
        DriverKind::parse("acpRegistry").expect("generic acp alias"),
        DriverKind::GenericAcp
    );

    let custom = DriverKind::parse("pi_agent").expect("custom driver");
    assert_eq!(custom, DriverKind::Custom("pi_agent".to_string()));
    assert!(!custom.is_builtin());

    let encoded = serde_json::to_string(&custom).expect("serialize custom driver");
    assert_eq!(encoded, "\"pi_agent\"");
    let decoded: DriverKind = serde_json::from_str(&encoded).expect("deserialize custom driver");
    assert_eq!(decoded, custom);
}

#[test]
fn portable_path_validates_syntax_and_recognizes_anchors() {
    let anchored = PortablePath::parse("~/.assetiweave/instances/a").expect("valid anchored path");
    assert!(anchored.is_anchored());

    let config_anchored = PortablePath::parse("@config/agent").expect("valid config anchor");
    assert!(config_anchored.is_anchored());

    let windows_slashes =
        PortablePath::parse("C:\\Users\\alice\\data").expect("normalizes slashes");
    assert_eq!(windows_slashes.as_str(), "C:/Users/alice/data");
    assert!(!windows_slashes.is_anchored());

    assert!(PortablePath::parse("   ").is_err());
    assert!(PortablePath::parse("bad\0path").is_err());
}
