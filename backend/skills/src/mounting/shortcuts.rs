use asset_core::contracts::shortcut_icons::AppShortcutIconSvg;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppShortcut {
    pub profile_id: String,
    pub profile_name: String,
    pub app_kind: String,
    pub display_icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_svg: Option<AppShortcutIconSvg>,
    pub accent_color: String,
    pub enabled: bool,
}
