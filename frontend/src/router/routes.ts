import type { HeaderTabItem, NavigationModel, SubNavItem } from "./types";

export type AppRouteId =
  | "catalog"
  | "conversations"
  | "conversations-skill-invocations"
  | "conversations-usage"
  | "prompts-overview"
  | "web-records"
  | "sources"
  | "skill-groups"
  | "skill-mounts"
  | "memory"
  | "ai-providers"
  | "ai-capabilities"
  | "under-construction";

const retiredRouteKeys = new Set([
  "conversations.sources",
  "conversations.adapters",
  "prompts.templates",
  "prompts.targets",
  "rules.overview",
  "rules.policies",
  "rules.conflicts",
  "profiles.overview",
  "profiles.templates",
  "profiles.plans",
]);

const retiredHeaderTabs = new Set([
  "accounts",
  "agent",
  "runtime",
  "team",
  "rules",
  "profiles",
]);

const canonicalM2nHeaderTabs: HeaderTabItem[] = [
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
];

const canonicalM2nSubNavItems: Record<string, SubNavItem[]> = {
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
  conversations: [
    {
      id: "skill-invocations",
      label: "Skill Invocations",
      labels: { zh: "Skill 调用", en: "Skill Invocations" },
      routeKey: "conversations.skill-invocations",
      enabled: true,
    },
  ],
};

function migrateLegacyActiveRoute(
  headerTabId: string,
  subNavId: string,
): [string, string] {
  if (headerTabId === "runtime") {
    return subNavId === "bindings"
      ? ["ai-capabilities", "bindings"]
      : ["ai-providers", "acp"];
  }
  if (headerTabId === "accounts") {
    return subNavId === "web"
      ? ["conversations", "web-records"]
      : ["ai-providers", "accounts"];
  }
  if (headerTabId === "agent") {
    return ["ai-capabilities", "chat"];
  }
  if (headerTabId === "team") {
    return ["ai-capabilities", "team"];
  }
  if (headerTabId === "rules" || headerTabId === "profiles") {
    return ["skills", "overview"];
  }
  if (
    headerTabId === "prompts" &&
    (subNavId === "templates" || subNavId === "targets")
  ) {
    return ["prompts", "overview"];
  }
  return [headerTabId, subNavId];
}

export function normalizeNavigationModelRoutes(
  navigationModel: NavigationModel,
): NavigationModel {
  let changed = false;

  const [migratedTabId, migratedSubNavId] = migrateLegacyActiveRoute(
    navigationModel.activeHeaderTabId,
    navigationModel.activeSubNavId,
  );
  if (
    migratedTabId !== navigationModel.activeHeaderTabId ||
    migratedSubNavId !== navigationModel.activeSubNavId
  ) {
    changed = true;
  }

  const headerTabs = navigationModel.headerTabs.filter((tab) => {
    if (retiredHeaderTabs.has(tab.id)) {
      changed = true;
      return false;
    }
    return true;
  });

  for (const canonicalTab of canonicalM2nHeaderTabs) {
    if (!headerTabs.some((tab) => tab.id === canonicalTab.id)) {
      headerTabs.push(canonicalTab);
      changed = true;
    }
  }

  const subNavItems: Record<string, SubNavItem[]> = {};
  for (const [parentId, items] of Object.entries(navigationModel.subNavItems)) {
    if (retiredHeaderTabs.has(parentId)) {
      changed = true;
      continue;
    }
    const activeItems = items.filter(
      (item) => !retiredRouteKeys.has(item.routeKey),
    );
    if (activeItems.length !== items.length) {
      changed = true;
    }
    subNavItems[parentId] = activeItems;
  }

  for (const [parentId, defaults] of Object.entries(canonicalM2nSubNavItems)) {
    const existing = subNavItems[parentId] ? [...subNavItems[parentId]] : [];
    for (const defaultItem of defaults) {
      if (!existing.some((item) => item.id === defaultItem.id)) {
        existing.push(defaultItem);
        changed = true;
      }
    }
    subNavItems[parentId] = existing;
  }

  const activeItems = subNavItems[migratedTabId] ?? [];
  const activeSubNavStillVisible = activeItems.some(
    (item) => item.id === migratedSubNavId && item.enabled,
  );
  const activeSubNavId = activeSubNavStillVisible
    ? migratedSubNavId
    : (activeItems.find((item) => item.enabled)?.id ?? migratedSubNavId);

  if (!changed && activeSubNavId === navigationModel.activeSubNavId) {
    return navigationModel;
  }

  return {
    ...navigationModel,
    activeHeaderTabId: migratedTabId,
    activeSubNavId,
    headerTabs,
    subNavItems,
  };
}
