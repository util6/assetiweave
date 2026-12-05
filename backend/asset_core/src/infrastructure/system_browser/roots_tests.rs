use super::{browser_data_roots_for, BrowserDataRoot};
use crate::backend::infrastructure::host_paths::HostPlatform;
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;
use std::path::{Path, PathBuf};

fn root_for(roots: &[BrowserDataRoot], engine: BrowserEngine) -> &Path {
    &roots
        .iter()
        .find(|root| root.engine == engine)
        .expect("root")
        .user_data_dir
}

#[test]
fn macos_roots_point_at_google_and_microsoft_application_support() {
    let roots = browser_data_roots_for(HostPlatform::Macos, Path::new("/Users/fixture"), None);
    assert_eq!(roots.len(), 2);
    assert_eq!(
        root_for(&roots, BrowserEngine::Chrome),
        Path::new("/Users/fixture/Library/Application Support/Google/Chrome")
    );
    assert_eq!(
        root_for(&roots, BrowserEngine::Edge),
        Path::new("/Users/fixture/Library/Application Support/Microsoft Edge")
    );
}

#[test]
fn windows_roots_use_local_app_data_user_data_directories() {
    let roots = browser_data_roots_for(
        HostPlatform::Windows,
        Path::new("C:/Users/fixture"),
        Some(Path::new("C:/Users/fixture/AppData/Local")),
    );
    assert_eq!(roots.len(), 2);
    assert_eq!(
        root_for(&roots, BrowserEngine::Chrome),
        Path::new("C:/Users/fixture/AppData/Local/Google/Chrome/User Data")
    );
    assert_eq!(
        root_for(&roots, BrowserEngine::Edge),
        Path::new("C:/Users/fixture/AppData/Local/Microsoft/Edge/User Data")
    );
}

#[test]
fn windows_roots_fall_back_to_home_app_data_when_local_app_data_is_unknown() {
    let roots = browser_data_roots_for(HostPlatform::Windows, Path::new("C:/Users/fixture"), None);
    assert_eq!(
        root_for(&roots, BrowserEngine::Chrome),
        Path::new("C:/Users/fixture/AppData/Local/Google/Chrome/User Data")
    );
}

#[test]
fn linux_roots_use_xdg_config_directories() {
    let roots = browser_data_roots_for(HostPlatform::Linux, Path::new("/home/fixture"), None);
    assert_eq!(
        root_for(&roots, BrowserEngine::Chrome),
        Path::new("/home/fixture/.config/google-chrome")
    );
    assert_eq!(
        root_for(&roots, BrowserEngine::Edge),
        Path::new("/home/fixture/.config/microsoft-edge")
    );
}

#[test]
fn root_exposes_local_state_and_profile_paths() {
    let root = BrowserDataRoot {
        engine: BrowserEngine::Chrome,
        user_data_dir: PathBuf::from("/tmp/chrome"),
    };
    assert_eq!(
        root.local_state_path(),
        PathBuf::from("/tmp/chrome/Local State")
    );
    assert_eq!(
        root.profile_dir("Profile 1"),
        PathBuf::from("/tmp/chrome/Profile 1")
    );
}

#[test]
fn roots_always_cover_both_supported_engines() {
    for platform in [
        HostPlatform::Macos,
        HostPlatform::Windows,
        HostPlatform::Linux,
    ] {
        let roots = browser_data_roots_for(platform, Path::new("/home/fixture"), None);
        let engines: Vec<BrowserEngine> = roots.iter().map(|root| root.engine).collect();
        assert_eq!(engines, BrowserEngine::ALL.to_vec());
    }
}
