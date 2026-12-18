pub const GET_NAVIGATION_STATE: &str = r#"
SELECT active_rail_id, active_header_tab_id, active_sub_nav_id
FROM navigation_state
WHERE id = 'default'
"#;

pub const LIST_RAIL_MENU_ITEMS: &str = r#"
SELECT id, label, label_zh, label_en, icon, scope, enabled, position
FROM rail_menu_items
ORDER BY sort_order ASC, id ASC
"#;

pub const LIST_HEADER_TAB_ITEMS: &str = r#"
SELECT id, label, label_zh, label_en, asset_kind, enabled
FROM header_tab_items
ORDER BY sort_order ASC, id ASC
"#;

pub const LIST_SUB_NAV_ITEMS: &str = r#"
SELECT parent_tab_id, id, label, label_zh, label_en, route_key, enabled
FROM sub_nav_items
ORDER BY parent_tab_id ASC, sort_order ASC, id ASC
"#;

pub const UPSERT_NAVIGATION_STATE: &str = r#"
INSERT INTO navigation_state (id, active_rail_id, active_header_tab_id, active_sub_nav_id)
VALUES ('default', ?1, ?2, ?3)
ON CONFLICT(id) DO UPDATE SET
    active_rail_id = excluded.active_rail_id,
    active_header_tab_id = excluded.active_header_tab_id,
    active_sub_nav_id = excluded.active_sub_nav_id
"#;

pub const UPSERT_RAIL_MENU_ITEM: &str = r#"
INSERT INTO rail_menu_items (id, label, label_zh, label_en, icon, scope, enabled, position, sort_order)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
ON CONFLICT(id) DO UPDATE SET
    label = excluded.label,
    label_zh = excluded.label_zh,
    label_en = excluded.label_en,
    icon = excluded.icon,
    scope = excluded.scope,
    enabled = excluded.enabled,
    position = excluded.position,
    sort_order = excluded.sort_order
"#;

pub const UPSERT_HEADER_TAB_ITEM: &str = r#"
INSERT INTO header_tab_items (id, label, label_zh, label_en, asset_kind, enabled, sort_order)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
ON CONFLICT(id) DO UPDATE SET
    label = excluded.label,
    label_zh = excluded.label_zh,
    label_en = excluded.label_en,
    asset_kind = excluded.asset_kind,
    enabled = excluded.enabled,
    sort_order = excluded.sort_order
"#;

pub const UPSERT_SUB_NAV_ITEM: &str = r#"
INSERT INTO sub_nav_items (parent_tab_id, id, label, label_zh, label_en, route_key, enabled, sort_order)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
ON CONFLICT(parent_tab_id, id) DO UPDATE SET
    label = excluded.label,
    label_zh = excluded.label_zh,
    label_en = excluded.label_en,
    route_key = excluded.route_key,
    enabled = excluded.enabled,
    sort_order = excluded.sort_order
"#;

pub const LIST_APP_SHORTCUTS: &str = r#"
SELECT id, display_icon, icon_svg, accent_color, shortcut_enabled, name, provider_id, config_json
FROM skill_mount_targets
WHERE shortcut_enabled = 1
ORDER BY shortcut_sort_order ASC, id ASC
"#;

pub const LIST_APP_SHORTCUT_SETTINGS: &str = r#"
SELECT id, name, provider_id, config_json, display_icon, icon_svg, accent_color,
       shortcut_enabled, shortcut_sort_order
FROM skill_mount_targets
ORDER BY shortcut_sort_order ASC, id ASC
"#;

pub const UPDATE_TARGET_SHORTCUT: &str = r#"
UPDATE skill_mount_targets
SET display_icon = ?2,
    icon_svg = ?3,
    accent_color = ?4,
    shortcut_enabled = ?5,
    shortcut_sort_order = ?6,
    updated_at = ?7
WHERE id = ?1
"#;
