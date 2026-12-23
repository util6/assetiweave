//! Default workbench navigation model (owned by the composition root).

use asset_core::contracts::{HeaderTabItem, NavigationModel, RailMenuItem, SubNavItem};
use std::collections::BTreeMap;

pub fn default_navigation_model() -> NavigationModel {
    NavigationModel {
        active_rail_id: "catalog".to_string(),
        active_header_tab_id: "skills".to_string(),
        active_sub_nav_id: "overview".to_string(),
        rail_items: vec![
            rail_item("logs", "日志", "file-text", "global", "secondary"),
            rail_item("settings", "设置", "settings", "settings", "secondary"),
        ],
        header_tabs: vec![
            header_tab("skills", "Skills", Some("skill")),
            header_tab("mcp", "MCP", Some("mcp")),
            header_tab("prompts", "Prompts", Some("prompt")),
            header_tab("rules", "Rules", Some("rule")),
            header_tab("profiles", "Profiles", Some("profile")),
            header_tab("conversations", "Conversations", None),
            header_tab("memory", "Memory", None),
            header_tab("runtime", "运行时管理", None),
        ],
        sub_nav_items: BTreeMap::from([
            (
                "skills".to_string(),
                vec![
                    sub_nav("overview", "目录总览", "skills.overview"),
                    sub_nav("groups", "分组管理", "skills.groups"),
                    sub_nav("sources", "Skill 源管理", "skills.sources"),
                    sub_nav("mounts", "挂载管理", "skills.mounts"),
                ],
            ),
            (
                "mcp".to_string(),
                vec![
                    sub_nav("overview", "服务总览", "mcp.overview"),
                    sub_nav("servers", "Server 管理", "mcp.servers"),
                    sub_nav("configs", "配置投影", "mcp.configs"),
                ],
            ),
            (
                "prompts".to_string(),
                vec![
                    sub_nav("overview", "Prompt 总览", "prompts.overview"),
                    sub_nav("templates", "模板管理", "prompts.templates"),
                    sub_nav("targets", "目标 App", "prompts.targets"),
                ],
            ),
            (
                "rules".to_string(),
                vec![
                    sub_nav("overview", "规则总览", "rules.overview"),
                    sub_nav("policies", "启用策略", "rules.policies"),
                    sub_nav("conflicts", "冲突检测", "rules.conflicts"),
                ],
            ),
            (
                "profiles".to_string(),
                vec![
                    sub_nav("overview", "App 总览", "profiles.overview"),
                    sub_nav("templates", "Profile 模板", "profiles.templates"),
                    sub_nav("plans", "部署计划", "profiles.plans"),
                ],
            ),
            (
                "conversations".to_string(),
                vec![
                    sub_nav("sessions", "Session 浏览", "conversations.sessions"),
                    sub_nav("web-records", "网页记录浏览", "conversations.web-records"),
                    sub_nav("usage", "用量统计", "conversations.usage"),
                ],
            ),
            (
                "memory".to_string(),
                vec![
                    sub_nav("recent", "近期", "memory.recent"),
                    sub_nav("recall", "深度回忆", "memory.recall"),
                ],
            ),
            (
                // ACP 运行时是一级业务域，与对话 Adapter 市场各自独立（#379）。
                "runtime".to_string(),
                vec![sub_nav(
                    "installed",
                    "已装运行时与模型",
                    "runtime.installed",
                )],
            ),
        ]),
    }
}

fn rail_item(id: &str, label: &str, icon: &str, scope: &str, position: &str) -> RailMenuItem {
    RailMenuItem {
        id: id.to_string(),
        label: label.to_string(),
        labels: None,
        icon: icon.to_string(),
        scope: scope.to_string(),
        enabled: true,
        position: position.to_string(),
    }
}

fn header_tab(id: &str, label: &str, asset_kind: Option<&str>) -> HeaderTabItem {
    HeaderTabItem {
        id: id.to_string(),
        label: label.to_string(),
        labels: None,
        asset_kind: asset_kind.map(str::to_string),
        enabled: true,
    }
}

fn sub_nav(id: &str, label: &str, route_key: &str) -> SubNavItem {
    SubNavItem {
        id: id.to_string(),
        label: label.to_string(),
        labels: None,
        route_key: route_key.to_string(),
        enabled: true,
    }
}
