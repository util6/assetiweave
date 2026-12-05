//! Read-only brand identity registry shared with the frontend build guard.
//!
//! The registry JSON is embedded at compile time so the backend and the
//! frontend build guard consume the exact same single source of truth without
//! touching the filesystem at runtime. Only metadata fields are deserialized;
//! SVG bodies are owned by the frontend build.

use serde::Deserialize;
use std::sync::OnceLock;

const APP_REGISTRY_JSON: &str = include_str!("../../../../builtin-assets/app-registry.json");

#[derive(Debug, Deserialize)]
struct RegistryFile {
    apps: Vec<RawApp>,
}

#[derive(Debug, Deserialize)]
struct RawApp {
    id: String,
    display_name: String,
    #[serde(default)]
    aliases: Vec<String>,
    accent_color: String,
    default_profile: bool,
    default_shortcut_enabled: bool,
}

struct AppEntry {
    id: String,
    display_name: String,
    aliases: Vec<String>,
    accent_color: String,
    default_profile: bool,
    default_shortcut_enabled: bool,
    shortcut_icon: String,
}

struct AppRegistry {
    apps: Vec<AppEntry>,
}

static REGISTRY: OnceLock<AppRegistry> = OnceLock::new();

fn registry() -> &'static AppRegistry {
    REGISTRY.get_or_init(|| {
        let file: RegistryFile = serde_json::from_str(APP_REGISTRY_JSON)
            .expect("embedded app registry JSON must deserialize");
        AppRegistry {
            apps: file
                .apps
                .into_iter()
                .map(|app| AppEntry {
                    shortcut_icon: format!("app:{}", app.id),
                    id: app.id,
                    display_name: app.display_name,
                    aliases: app.aliases,
                    accent_color: app.accent_color,
                    default_profile: app.default_profile,
                    default_shortcut_enabled: app.default_shortcut_enabled,
                })
                .collect(),
        }
    })
}

fn normalized(value: &str) -> String {
    value.trim().to_lowercase().replace('_', "-")
}

fn find_app(value: &str) -> Option<&'static AppEntry> {
    let key = normalized(value);
    registry().apps.iter().find(|app| {
        normalized(&app.id) == key || app.aliases.iter().any(|alias| normalized(alias) == key)
    })
}

/// Default target Profile brand ids, derived from `default_profile: true`.
pub fn default_profile_ids() -> Vec<&'static str> {
    registry()
        .apps
        .iter()
        .filter(|app| app.default_profile)
        .map(|app| app.id.as_str())
        .collect()
}

pub fn is_default_profile_id(profile_id: &str) -> bool {
    registry()
        .apps
        .iter()
        .any(|app| app.default_profile && app.id == profile_id)
}

/// Default shortcut seed rows as `(profile_id, display_icon, accent_color, enabled)`.
pub fn default_app_shortcuts() -> Vec<(&'static str, &'static str, &'static str, bool)> {
    registry()
        .apps
        .iter()
        .filter(|app| app.default_profile)
        .map(|app| {
            (
                app.id.as_str(),
                app.shortcut_icon.as_str(),
                app.accent_color.as_str(),
                app.default_shortcut_enabled,
            )
        })
        .collect()
}

/// Normalize a brand identity (canonical id or alias) to its canonical id.
pub fn normalize_app_kind(value: &str) -> Option<&'static str> {
    find_app(value).map(|app| app.id.as_str())
}

/// Normalize a brand identity and return its canonical display name.
pub fn display_name(value: &str) -> Option<&'static str> {
    find_app(value).map(|app| app.display_name.as_str())
}

#[cfg(test)]
#[path = "app_registry_tests.rs"]
mod tests;
