use super::*;

#[test]
fn default_profiles_root_lives_under_app_home() {
    let env_guard =
        crate::backend::infrastructure::runtime::test_env::ScopedTestEnv::acquire_blocking();
    let home =
        std::env::temp_dir().join(format!("assetiweave-browser-home-{}", uuid::Uuid::new_v4()));
    env_guard.set_assetiweave_home(&home);

    let root = default_profiles_root().expect("应用 home 应可解析");
    assert_eq!(
        root.file_name().and_then(|name| name.to_str()),
        Some("web-profiles")
    );
    assert_eq!(
        root.parent(),
        Some(
            crate::backend::infrastructure::path_utils::app_home_dir()
                .expect("应用 home 应可解析")
                .as_path()
        )
    );
}
