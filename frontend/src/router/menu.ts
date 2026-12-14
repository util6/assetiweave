import type { NavigationModel } from "./types";

export const navigationModel: NavigationModel = {
  activeRailId: "catalog",
  activeHeaderTabId: "skills",
  activeSubNavId: "recent",
  railItems: [
    {
      id: "tasks",
      label: "Tasks",
      icon: "tasks",
      scope: "global",
      enabled: true,
      position: "secondary",
    },
    {
      id: "logs",
      label: "Logs",
      icon: "file-text",
      scope: "global",
      enabled: true,
      position: "secondary",
    },
    {
      id: "settings",
      label: "Settings",
      icon: "settings",
      scope: "settings",
      enabled: true,
      position: "secondary",
    },
  ],
  headerTabs: [
    { id: "skills", label: "Skills", assetKind: "skill", enabled: true },
    { id: "mcp", label: "MCP", assetKind: "mcp", enabled: true },
    { id: "prompts", label: "Prompts", assetKind: "prompt", enabled: true },
    { id: "rules", label: "Rules", assetKind: "rule", enabled: true },
    { id: "profiles", label: "Profiles", assetKind: "profile", enabled: true },
    { id: "conversations", label: "Conversations", enabled: true },
    { id: "memory", label: "Memory", enabled: true },
    {
      id: "accounts",
      label: "Accounts",
      labels: { zh: "账号", en: "Accounts" },
      enabled: true,
    },
    {
      id: "agent",
      label: "Agent",
      labels: { zh: "智能体工作台", en: "Agent Workspace" },
      enabled: true,
    },
    {
      id: "runtime",
      label: "Runtime",
      labels: { zh: "运行时管理", en: "Runtime" },
      enabled: true,
    },
  ],
  subNavItems: {
    skills: [
      {
        id: "overview",
        label: "Catalog Overview",
        routeKey: "skills.overview",
        enabled: true,
      },
      {
        id: "groups",
        label: "Groups",
        routeKey: "skills.groups",
        enabled: true,
      },
      {
        id: "sources",
        label: "Skill Sources",
        routeKey: "skills.sources",
        enabled: true,
      },
      {
        id: "mounts",
        label: "Mounts",
        routeKey: "skills.mounts",
        enabled: true,
      },
    ],
    mcp: [
      {
        id: "overview",
        label: "Service Overview",
        routeKey: "mcp.overview",
        enabled: true,
      },
      {
        id: "servers",
        label: "Servers",
        routeKey: "mcp.servers",
        enabled: true,
      },
      {
        id: "configs",
        label: "Config Projection",
        routeKey: "mcp.configs",
        enabled: true,
      },
    ],
    prompts: [
      {
        id: "overview",
        label: "Prompt Overview",
        routeKey: "prompts.overview",
        enabled: true,
      },
      {
        id: "templates",
        label: "Templates",
        routeKey: "prompts.templates",
        enabled: true,
      },
      {
        id: "targets",
        label: "Target Apps",
        routeKey: "prompts.targets",
        enabled: true,
      },
    ],
    rules: [
      {
        id: "overview",
        label: "Rule Overview",
        routeKey: "rules.overview",
        enabled: true,
      },
      {
        id: "policies",
        label: "Policies",
        routeKey: "rules.policies",
        enabled: true,
      },
      {
        id: "conflicts",
        label: "Conflict Detection",
        routeKey: "rules.conflicts",
        enabled: true,
      },
    ],
    profiles: [
      {
        id: "overview",
        label: "App Overview",
        routeKey: "profiles.overview",
        enabled: true,
      },
      {
        id: "templates",
        label: "Profile Templates",
        routeKey: "profiles.templates",
        enabled: true,
      },
      {
        id: "plans",
        label: "Deployment Plans",
        routeKey: "profiles.plans",
        enabled: true,
      },
    ],
    conversations: [
      {
        id: "sessions",
        label: "Sessions",
        routeKey: "conversations.sessions",
        enabled: true,
      },
      {
        id: "web-records",
        label: "Web Records",
        routeKey: "conversations.web-records",
        enabled: true,
      },
      {
        id: "usage",
        label: "Token Usage",
        labels: { zh: "用量统计", en: "Token Usage" },
        routeKey: "conversations.usage",
        enabled: true,
      },
    ],
    memory: [
      {
        id: "recent",
        label: "Recent",
        routeKey: "memory.recent",
        enabled: true,
      },
      {
        id: "recall",
        label: "Recall",
        routeKey: "memory.recall",
        enabled: true,
      },
    ],
    accounts: [
      {
        id: "agent",
        label: "Agent Accounts & Credentials",
        labels: { zh: "Agent 账号与凭证", en: "Agent Accounts & Credentials" },
        routeKey: "accounts.agent",
        enabled: true,
      },
      {
        id: "web",
        label: "Web Sync Accounts",
        labels: { zh: "网页同步账号", en: "Web Sync Accounts" },
        routeKey: "accounts.web",
        enabled: true,
      },
    ],
    agent: [
      {
        id: "workspace",
        label: "Workspace",
        labels: { zh: "会话与协同", en: "Workspace" },
        routeKey: "agent.workspace",
        enabled: true,
      },
    ],
    runtime: [
      {
        id: "installed",
        label: "Installed Runtimes & Models",
        labels: { zh: "已装运行时与模型", en: "Installed Runtimes & Models" },
        routeKey: "runtime.installed",
        enabled: true,
      },
      {
        id: "market",
        label: "ACP Market",
        labels: { zh: "ACP 市场", en: "ACP Market" },
        routeKey: "runtime.market",
        enabled: true,
      },
      {
        id: "bindings",
        label: "AI Business Bindings",
        labels: { zh: "AI 业务绑定", en: "AI Business Bindings" },
        routeKey: "runtime.bindings",
        enabled: true,
      },
    ],
  },
};
