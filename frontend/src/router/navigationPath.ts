import type { NavigationModel } from "./types";
import { normalizeNavigationModelRoutes } from "./routes";

const routeKeyToPath: Record<string, string> = {
  "skills.overview": "/skills/overview",
  "skills.sources": "/skills/sources",
  "skills.groups": "/skills/groups",
  "skills.mounts": "/skills/mounts",
  "conversations.sessions": "/conversations/sessions",
  "conversations.skill-invocations": "/conversations/skill-invocations",
  "conversations.web-records": "/conversations/web-records",
  "conversations.usage": "/conversations/usage",
  "prompts.overview": "/prompts/overview",
  "memory.recent": "/memory/recent",
  "memory.recall": "/memory/recall",
  "ai-providers.acp": "/ai-providers/acp",
  "ai-providers.api": "/ai-providers/api",
  "ai-providers.accounts": "/ai-providers/accounts",
  "ai-capabilities.bindings": "/ai-capabilities/bindings",
  "ai-capabilities.chat": "/ai-capabilities/chat",
  "ai-capabilities.team": "/ai-capabilities/team",
  // 历史路由键兼容兜底（避免旧书签/旧持久化快照落到施工占位页）
  "runtime.installed": "/ai-providers/acp",
  "runtime.market": "/ai-providers/acp",
  "runtime.bindings": "/ai-capabilities/bindings",
  "accounts.agent": "/ai-providers/accounts",
  "accounts.web": "/conversations/web-records",
  "agent.workspace": "/ai-capabilities/chat",
};

const legacyRouteRedirects: Record<string, string> = {
  "runtime.installed": "/ai-providers/acp",
  "runtime.market": "/ai-providers/acp",
  "runtime.bindings": "/ai-capabilities/bindings",
  "accounts.agent": "/ai-providers/accounts",
  "accounts.web": "/conversations/web-records",
  "agent.workspace": "/ai-capabilities/chat",
};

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

export function navigationPath(
  model: NavigationModel,
  activeSubNavId: string,
): string {
  const rawRouteKey = `${model.activeHeaderTabId}.${activeSubNavId}`;
  if (retiredRouteKeys.has(rawRouteKey)) {
    return "/under-construction";
  }
  const redirected = legacyRouteRedirects[rawRouteKey];
  if (redirected) {
    return redirected;
  }
  const normalized = normalizeNavigationModelRoutes(model);
  const routeKey = `${normalized.activeHeaderTabId}.${activeSubNavId}`;
  if (retiredRouteKeys.has(routeKey)) {
    return "/under-construction";
  }
  return routeKeyToPath[routeKey] ?? "/under-construction";
}
