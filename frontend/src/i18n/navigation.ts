import type {
  HeaderTabItem,
  LocalizedNavigationLabels,
  RailMenuItem,
  SubNavItem,
} from "../router/types";
import type { Translator } from "./I18nProvider";
import type { Locale, TranslationKey } from "./messages";

const railLabelKeys: Partial<Record<string, TranslationKey>> = {
  home: "nav.rail.home",
  dashboard: "nav.rail.dashboard",
  routes: "nav.rail.routes",
  knowledge: "nav.rail.knowledge",
  sources: "nav.rail.sources",
  commands: "nav.rail.commands",
  automation: "nav.rail.automation",
  catalog: "nav.rail.catalog",
  apps: "nav.rail.apps",
  security: "nav.rail.security",
  docs: "nav.rail.docs",
  logs: "nav.rail.logs",
  tasks: "nav.rail.tasks",
  settings: "nav.rail.settings",
};

const railDefaultLabels: Partial<Record<string, string[]>> = {
  home: ["Launchpad", "启动台"],
  dashboard: ["Overview", "运行概览"],
  routes: ["Routes", "路由"],
  knowledge: ["Knowledge Assets", "知识资产"],
  sources: ["Source Management", "来源管理", "Source 管理"],
  commands: ["Commands", "命令"],
  automation: ["Automation", "自动化"],
  catalog: ["Asset Catalog", "资产目录"],
  apps: ["App Management", "应用管理", "App 管理"],
  security: ["Security Policies", "安全策略"],
  docs: ["Docs", "文档"],
  logs: ["Logs", "日志"],
  tasks: ["Task Center", "任务中心", "任务"],
  settings: ["Settings", "设置"],
};

const headerLabelKeys: Partial<Record<string, TranslationKey>> = {
  skills: "nav.header.skills",
  mcp: "nav.header.mcp",
  prompts: "nav.header.prompts",
  conversations: "nav.header.conversations",
  memory: "nav.header.memory",
  "ai-providers": "nav.header.aiProviders",
  "ai-capabilities": "nav.header.aiCapabilities",
};

const headerDefaultLabels: Partial<Record<string, string[]>> = {
  skills: ["Skills", "技能"],
  mcp: ["MCP"],
  prompts: ["Prompts", "提示词"],
  conversations: ["Conversations", "对话记录"],
  memory: ["Memory", "记忆"],
  "ai-providers": ["AI Providers", "AI 接入"],
  "ai-capabilities": ["AI Capabilities", "AI 能力"],
};

const subNavLabelKeys: Partial<Record<string, TranslationKey>> = {
  "skills.overview": "nav.sub.skills.overview",
  "skills.groups": "nav.sub.skills.groups",
  "skills.sources": "nav.sub.skills.sources",
  "skills.mounts": "nav.sub.skills.mounts",
  "mcp.overview": "nav.sub.mcp.overview",
  "mcp.servers": "nav.sub.mcp.servers",
  "mcp.configs": "nav.sub.mcp.configs",
  "prompts.overview": "nav.sub.prompts.overview",
  "conversations.sessions": "nav.sub.conversations.sessions",
  "conversations.skill-invocations": "nav.sub.conversations.skillInvocations",
  "conversations.web-records": "nav.sub.conversations.webRecords",
  "conversations.usage": "nav.sub.conversations.usage",
  "memory.recent": "nav.sub.memory.recent",
  "memory.recall": "nav.sub.memory.recall",
  "ai-providers.acp": "nav.sub.aiProviders.acp",
  "ai-providers.api": "nav.sub.aiProviders.api",
  "ai-providers.accounts": "nav.sub.aiProviders.accounts",
  "ai-capabilities.bindings": "nav.sub.aiCapabilities.bindings",
  "ai-capabilities.chat": "nav.sub.aiCapabilities.chat",
  "ai-capabilities.team": "nav.sub.aiCapabilities.team",
};

const subNavDefaultLabels: Partial<Record<string, string[]>> = {
  "skills.overview": ["Catalog Overview", "目录总览"],
  "skills.groups": ["Groups", "分组管理"],
  "skills.sources": ["Skill Sources", "技能源管理", "Skill 源管理"],
  "skills.mounts": ["Mounts", "挂载管理"],
  "mcp.overview": ["Service Overview", "服务总览"],
  "mcp.servers": ["Servers", "服务管理", "Server 管理"],
  "mcp.configs": ["Config Projection", "配置投影"],
  "prompts.overview": ["Prompt Overview", "提示词总览", "Prompt 总览"],
  "conversations.sessions": ["Sessions", "Session 浏览"],
  "conversations.skill-invocations": ["Skill Invocations", "Skill 调用"],
  "conversations.web-records": ["Web Records", "网页记录浏览"],
  "conversations.usage": ["Token Usage", "用量统计", "Token 用量"],
  "memory.recent": ["Recent", "近期"],
  "memory.recall": ["Recall", "深度回忆"],
  "ai-providers.acp": ["ACP"],
  "ai-providers.api": ["API"],
  "ai-providers.accounts": ["Accounts", "账号凭证"],
  "ai-capabilities.bindings": ["Routing", "能力路由"],
  "ai-capabilities.chat": ["Single Chat", "智能体单聊"],
  "ai-capabilities.team": ["Team Chat", "团队协作"],
};

export function railLabel(item: RailMenuItem, t: Translator, locale: Locale) {
  return translateByKey(
    railLabelKeys[item.id],
    item.label,
    item.labels,
    t,
    locale,
    railDefaultLabels[item.id],
  );
}

export function headerTabLabel(
  item: HeaderTabItem,
  t: Translator,
  locale: Locale,
) {
  return translateByKey(
    headerLabelKeys[item.id],
    item.label,
    item.labels,
    t,
    locale,
    headerDefaultLabels[item.id],
  );
}

export function subNavLabel(item: SubNavItem, t: Translator, locale: Locale) {
  return translateByKey(
    subNavLabelKeys[item.routeKey],
    item.label,
    item.labels,
    t,
    locale,
    subNavDefaultLabels[item.routeKey],
  );
}

function translateByKey(
  key: TranslationKey | undefined,
  fallback: string,
  labels: LocalizedNavigationLabels | undefined,
  t: Translator,
  locale: Locale,
  defaultLabels: string[] = [],
) {
  const localizedLabel = labels?.[locale]?.trim();
  if (localizedLabel) {
    return localizedLabel;
  }

  if (!key) {
    return fallback;
  }

  return isDefaultLabel(fallback, defaultLabels) ? t(key) : fallback;
}

function isDefaultLabel(label: string, defaultLabels: string[]) {
  return defaultLabels.includes(label.trim());
}
