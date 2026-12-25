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
      id: "ai-providers",
      label: "AI 接入",
      labels: { zh: "AI 接入", en: "AI Providers" },
      enabled: true,
    },
    {
      id: "ai-capabilities",
      label: "AI 能力",
      labels: { zh: "AI 能力", en: "AI Capabilities" },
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
    "ai-providers": [
      {
        id: "acp",
        label: "ACP",
        labels: { zh: "ACP", en: "ACP" },
        routeKey: "ai-providers.acp",
        enabled: true,
      },
      {
        id: "api",
        label: "API",
        labels: { zh: "API", en: "API" },
        routeKey: "ai-providers.api",
        enabled: true,
      },
      {
        id: "accounts",
        label: "账号凭证",
        labels: { zh: "账号凭证", en: "Accounts" },
        routeKey: "ai-providers.accounts",
        enabled: true,
      },
    ],
    "ai-capabilities": [
      {
        id: "bindings",
        label: "能力路由",
        labels: { zh: "能力路由", en: "Routing" },
        routeKey: "ai-capabilities.bindings",
        enabled: true,
      },
      {
        id: "chat",
        label: "智能体单聊",
        labels: { zh: "智能体单聊", en: "Single Chat" },
        routeKey: "ai-capabilities.chat",
        enabled: true,
      },
      {
        id: "team",
        label: "团队协作",
        labels: { zh: "团队协作", en: "Team Chat" },
        routeKey: "ai-capabilities.team",
        enabled: true,
      },
    ],
  },
};
