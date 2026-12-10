use super::*;

fn option(id: &str, current: &str, values: &[&str]) -> PermissionLockOption {
    PermissionLockOption {
        id: id.to_string(),
        name: id.to_string(),
        category: None,
        current_value: current.to_string(),
        values: values.iter().map(|value| value.to_string()).collect(),
    }
}

#[test]
fn auto_approve_selector_is_forced_back_to_an_advertised_approval_value() {
    let verdict = plan_permission_relock(&[option(
        "permission_mode",
        "yolo",
        &["default", "auto_edit", "yolo"],
    )]);
    assert_eq!(
        verdict,
        PermissionRelock::Relock {
            option_id: "permission_mode".to_string(),
            value: "default".to_string(),
        }
    );
}

#[test]
fn already_supervised_selector_is_left_alone() {
    assert_eq!(
        plan_permission_relock(&[option("approval_policy", "default", &["default", "yolo"])]),
        PermissionRelock::AlreadyLocked {
            option_id: "approval_policy".to_string()
        }
    );
}

#[test]
fn session_without_a_permission_selector_never_invents_a_set_config_option() {
    let options = [
        option("model", "gpt-6-sol", &["gpt-6-sol"]),
        option("reasoning_effort", "high", &["low", "high"]),
    ];
    assert_eq!(
        plan_permission_relock(&options),
        PermissionRelock::NoSelector
    );
}

#[test]
fn auto_approve_selector_without_an_approval_alternative_is_not_guessed() {
    assert_eq!(
        plan_permission_relock(&[option("permission_mode", "yolo", &["yolo", "auto"])]),
        PermissionRelock::Unrecognized
    );
}

#[test]
fn unknown_current_value_is_not_guessed() {
    assert_eq!(
        plan_permission_relock(&[option(
            "permission_mode",
            "experimental-mode-7",
            &["default", "experimental-mode-7"]
        )]),
        PermissionRelock::Unrecognized
    );
}

#[test]
fn selector_is_recognised_from_its_declared_category_too() {
    let mut candidate = option("session_config_3", "auto", &["auto", "on_request"]);
    candidate.category = Some("approval".to_string());
    assert_eq!(
        plan_permission_relock(&[candidate]),
        PermissionRelock::Relock {
            option_id: "session_config_3".to_string(),
            value: "on_request".to_string(),
        }
    );
}

#[test]
fn value_matching_ignores_case_and_separators() {
    let verdict = plan_permission_relock(&[option(
        "PermissionMode",
        "Bypass-Permissions",
        &["Default", "Bypass-Permissions"],
    )]);
    assert_eq!(
        verdict,
        PermissionRelock::Relock {
            option_id: "PermissionMode".to_string(),
            value: "Default".to_string(),
        }
    );
}
