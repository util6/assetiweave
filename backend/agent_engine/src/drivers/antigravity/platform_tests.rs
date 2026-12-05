use super::*;

#[test]
fn executable_names_include_the_agy_cli_everywhere() {
    for platform in [
        AntigravityPlatform::MacOs,
        AntigravityPlatform::Linux,
        AntigravityPlatform::Windows,
    ] {
        assert_eq!(
            platform.executable_names().contains(&"agy"),
            !platform.is_windows()
        );
        assert!(platform
            .executable_names()
            .iter()
            .any(|name| name.starts_with("antigravity")));
    }
    assert_eq!(
        AntigravityPlatform::Windows.managed_executable_name(),
        "agy.exe"
    );
    assert_eq!(
        AntigravityPlatform::MacOs.managed_executable_name(),
        "antigravity"
    );
}

#[test]
fn temp_variables_match_the_host_contract() {
    assert_eq!(AntigravityPlatform::MacOs.temp_env_var(), "TMPDIR");
    assert_eq!(AntigravityPlatform::MacOs.temp_env_alias(), None);
    assert_eq!(AntigravityPlatform::Windows.temp_env_var(), "TEMP");
    assert_eq!(AntigravityPlatform::Windows.temp_env_alias(), Some("TMP"));
}

#[test]
fn browser_suppression_is_a_real_command_on_unix() {
    assert_eq!(
        AntigravityPlatform::MacOs.browser_suppression_command(),
        "/usr/bin/true"
    );
    assert!(AntigravityPlatform::Windows
        .browser_suppression_command()
        .starts_with("cmd "));
}

#[test]
fn ca_bundle_candidates_are_linux_only() {
    assert!(!AntigravityPlatform::Linux.ca_bundle_candidates().is_empty());
    assert!(AntigravityPlatform::MacOs.ca_bundle_candidates().is_empty());
    assert!(AntigravityPlatform::Windows
        .ca_bundle_candidates()
        .is_empty());
}
