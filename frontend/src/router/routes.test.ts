import { describe, expect, it } from "vitest";
import { fallbackNavigationModel } from "../mock/catalog";
import { normalizeNavigationModelRoutes } from "./routes";
import { createAppRouter } from "./createAppRouter";

describe("app route resolution", () => {
  it("keeps every implemented route on the router", () => {
    const router = createAppRouter();
    const routePaths = Object.keys(router.routesByPath);
    expect(routePaths).toContain("/skills/overview");
    expect(routePaths).toContain("/skills/sources");
    expect(routePaths).toContain("/skills/groups");
    expect(routePaths).toContain("/skills/mounts");
    expect(routePaths).toContain("/conversations/sessions");
    expect(routePaths).toContain("/conversations/web-records");
    expect(routePaths).toContain("/conversations/usage");
    expect(routePaths).toContain("/prompts/overview");
    expect(routePaths).toContain("/memory/recent");
    expect(routePaths).toContain("/memory/recall");
    expect(routePaths).toContain("/ai-providers/acp");
    expect(routePaths).toContain("/ai-providers/api");
    expect(routePaths).toContain("/ai-providers/accounts");
    expect(routePaths).toContain("/ai-capabilities/bindings");
    expect(routePaths).toContain("/ai-capabilities/chat");
    expect(routePaths).toContain("/ai-capabilities/team");
    expect(routePaths).toContain("/under-construction");
  });

  it("migrates retired accounts, agent, and runtime tabs to ai-providers and ai-capabilities", () => {
    const cases: [string, string, string, string][] = [
      ["runtime", "installed", "ai-providers", "acp"],
      ["runtime", "market", "ai-providers", "acp"],
      ["runtime", "bindings", "ai-capabilities", "bindings"],
      ["accounts", "agent", "ai-providers", "accounts"],
      ["accounts", "web", "conversations", "web-records"],
      ["agent", "workspace", "ai-capabilities", "chat"],
      ["team", "overview", "ai-capabilities", "team"],
    ];

    for (const [oldTab, oldSub, nextTab, nextSub] of cases) {
      const normalized = normalizeNavigationModelRoutes({
        ...fallbackNavigationModel,
        activeHeaderTabId: oldTab,
        activeSubNavId: oldSub,
        headerTabs: [
          ...fallbackNavigationModel.headerTabs.filter(
            (tab) => tab.id !== "ai-providers" && tab.id !== "ai-capabilities",
          ),
          { id: "accounts", label: "Accounts", enabled: true },
          { id: "agent", label: "Agent", enabled: true },
          { id: "runtime", label: "Runtime", enabled: true },
          { id: "team", label: "Team", enabled: false },
        ],
      });

      expect(normalized.activeHeaderTabId).toBe(nextTab);
      expect(normalized.activeSubNavId).toBe(nextSub);
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain(
        "accounts",
      );
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain("agent");
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain(
        "runtime",
      );
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain("team");
    }
  });

  it("normalizes retired conversation sub-navigation entries to the sessions tab", () => {
    const normalized = normalizeNavigationModelRoutes({
      ...fallbackNavigationModel,
      activeHeaderTabId: "conversations",
      activeSubNavId: "adapters",
      subNavItems: {
        ...fallbackNavigationModel.subNavItems,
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
            id: "sources",
            label: "Sources",
            routeKey: "conversations.sources",
            enabled: true,
          },
          {
            id: "adapters",
            label: "Adapters",
            routeKey: "conversations.adapters",
            enabled: true,
          },
        ],
      },
    });

    expect(normalized.activeSubNavId).toBe("sessions");
    expect(
      normalized.subNavItems.conversations.map((item) => item.routeKey),
    ).toEqual([
      "conversations.sessions",
      "conversations.web-records",
      "conversations.skill-invocations",
    ]);
  });

  it("retires rules, profiles, and unimplemented prompt sub-tabs while keeping mcp intact", () => {
    const cases: [string, string, string, string][] = [
      ["rules", "overview", "skills", "overview"],
      ["rules", "policies", "skills", "overview"],
      ["profiles", "plans", "skills", "overview"],
      ["prompts", "templates", "prompts", "overview"],
      ["prompts", "targets", "prompts", "overview"],
    ];

    for (const [oldTab, oldSub, nextTab, nextSub] of cases) {
      const normalized = normalizeNavigationModelRoutes({
        ...fallbackNavigationModel,
        activeHeaderTabId: oldTab,
        activeSubNavId: oldSub,
        headerTabs: [
          ...fallbackNavigationModel.headerTabs,
          { id: "rules", label: "Rules", assetKind: "rule", enabled: true },
          {
            id: "profiles",
            label: "Profiles",
            assetKind: "profile",
            enabled: true,
          },
        ],
        subNavItems: {
          ...fallbackNavigationModel.subNavItems,
          rules: [
            {
              id: "overview",
              label: "Rule Overview",
              routeKey: "rules.overview",
              enabled: true,
            },
          ],
          profiles: [
            {
              id: "plans",
              label: "Deployment Plans",
              routeKey: "profiles.plans",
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
        },
      });

      expect(normalized.activeHeaderTabId).toBe(nextTab);
      expect(normalized.activeSubNavId).toBe(nextSub);
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain("rules");
      expect(normalized.headerTabs.map((tab) => tab.id)).not.toContain(
        "profiles",
      );
      expect(normalized.headerTabs.map((tab) => tab.id)).toContain("mcp");
      expect(normalized.subNavItems.mcp.map((item) => item.routeKey)).toEqual([
        "mcp.overview",
        "mcp.servers",
        "mcp.configs",
      ]);
      expect(
        normalized.subNavItems.prompts.map((item) => item.routeKey),
      ).toEqual(["prompts.overview"]);
      expect(normalized.subNavItems.rules).toBeUndefined();
      expect(normalized.subNavItems.profiles).toBeUndefined();
    }
  });
});
