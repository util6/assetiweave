use super::{
    engine_from_bundle_id, engine_from_desktop_entry, engine_from_prog_id, parse_mimeapps_defaults,
};
use crate::backend::infrastructure::system_browser::engine::BrowserEngine;

#[test]
fn launch_services_bundle_ids_map_to_supported_engines() {
    assert_eq!(
        engine_from_bundle_id("com.google.chrome"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(
        engine_from_bundle_id("com.microsoft.edgemac"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(
        engine_from_bundle_id("COM.MICROSOFT.EDGEMAC.BETA"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(engine_from_bundle_id("com.apple.safari"), None);
    assert_eq!(engine_from_bundle_id(""), None);
}

#[test]
fn windows_prog_ids_map_to_supported_engines() {
    assert_eq!(
        engine_from_prog_id("ChromeHTML"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(engine_from_prog_id("MSEdgeHTM"), Some(BrowserEngine::Edge));
    assert_eq!(
        engine_from_prog_id("MSEdgeDHTML"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(engine_from_prog_id("FirefoxURL"), None);
}

#[test]
fn desktop_entries_map_to_supported_engines() {
    assert_eq!(
        engine_from_desktop_entry("google-chrome.desktop"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(
        engine_from_desktop_entry("microsoft-edge.desktop"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(engine_from_desktop_entry("firefox.desktop"), None);
    assert_eq!(engine_from_desktop_entry("  "), None);
}

#[test]
fn mimeapps_defaults_pick_the_http_handler_only_from_the_default_section() {
    let text = "\
[Default Applications]
x-scheme-handler/https=google-chrome.desktop
x-scheme-handler/http=google-chrome.desktop
text/html=google-chrome.desktop

[Added Associations]
x-scheme-handler/https=microsoft-edge.desktop
";
    assert_eq!(parse_mimeapps_defaults(text), Some(BrowserEngine::Chrome));

    let edge_first = "\
[Default Applications]
x-scheme-handler/http=microsoft-edge.desktop;google-chrome.desktop
";
    assert_eq!(
        parse_mimeapps_defaults(edge_first),
        Some(BrowserEngine::Edge)
    );
}

#[test]
fn mimeapps_without_a_default_handler_yields_none() {
    let text = "\
[Added Associations]
x-scheme-handler/https=google-chrome.desktop
";
    assert_eq!(parse_mimeapps_defaults(text), None);
    assert_eq!(parse_mimeapps_defaults(""), None);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_plist_handler_is_parsed_without_touching_launch_services() {
    use std::path::PathBuf;

    let dir = std::env::temp_dir().join(format!(
        "assetiweave-launchservices-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create dir");
    let path = dir.join("com.apple.launchservices.secure.plist");
    std::fs::write(
        &path,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>LSHandlers</key>
  <array>
    <dict>
      <key>LSHandlerURLScheme</key>
      <string>https</string>
      <key>LSHandlerRoleAll</key>
      <string>com.microsoft.edgemac</string>
    </dict>
  </array>
</dict>
</plist>
"#,
    )
    .expect("write plist");

    assert_eq!(super::detect_macos(&path), Some(BrowserEngine::Edge));
    assert_eq!(
        super::detect_macos(&PathBuf::from("/nonexistent/plist")),
        None
    );

    std::fs::remove_dir_all(&dir).ok();
}
