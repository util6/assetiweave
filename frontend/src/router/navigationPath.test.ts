import { describe, expect, it } from "vitest";
import { fallbackNavigationModel } from "../mock/catalog";
import { navigationPath } from "./navigationPath";

describe("navigationPath", () => {
  it("maps skills tabs to their route paths", () => {
    expect(navigationPath(fallbackNavigationModel, "overview")).toBe(
      "/skills/overview",
    );
    expect(navigationPath(fallbackNavigationModel, "sources")).toBe(
      "/skills/sources",
    );
    expect(navigationPath(fallbackNavigationModel, "groups")).toBe(
      "/skills/groups",
    );
    expect(navigationPath(fallbackNavigationModel, "mounts")).toBe(
      "/skills/mounts",
    );
  });

  it("maps conversations tabs to their route paths", () => {
    const model = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "conversations",
    };
    expect(navigationPath(model, "sessions")).toBe("/conversations/sessions");
    expect(navigationPath(model, "web-records")).toBe(
      "/conversations/web-records",
    );
  });

  it("maps prompts overview tab to its route path", () => {
    const model = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "prompts",
    };
    expect(navigationPath(model, "overview")).toBe("/prompts/overview");
  });

  it("maps memory tabs to their route paths", () => {
    const model = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "memory",
    };
    expect(navigationPath(model, "recent")).toBe("/memory/recent");
    expect(navigationPath(model, "recall")).toBe("/memory/recall");
  });

  it("maps ai-providers and ai-capabilities sub pages to their route paths", () => {
    const providersModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "ai-providers",
    };
    expect(navigationPath(providersModel, "acp")).toBe("/ai-providers/acp");
    expect(navigationPath(providersModel, "api")).toBe("/ai-providers/api");
    expect(navigationPath(providersModel, "accounts")).toBe(
      "/ai-providers/accounts",
    );

    const capabilitiesModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "ai-capabilities",
    };
    expect(navigationPath(capabilitiesModel, "bindings")).toBe(
      "/ai-capabilities/bindings",
    );
    expect(navigationPath(capabilitiesModel, "chat")).toBe(
      "/ai-capabilities/chat",
    );
    expect(navigationPath(capabilitiesModel, "team")).toBe(
      "/ai-capabilities/team",
    );
  });

  it("redirects legacy runtime, accounts, and agent route keys to their new M-to-N destinations", () => {
    const runtimeModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "runtime",
    };
    expect(navigationPath(runtimeModel, "installed")).toBe("/ai-providers/acp");
    expect(navigationPath(runtimeModel, "market")).toBe("/ai-providers/acp");
    expect(navigationPath(runtimeModel, "bindings")).toBe(
      "/ai-capabilities/bindings",
    );

    const accountsModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "accounts",
    };
    expect(navigationPath(accountsModel, "agent")).toBe(
      "/ai-providers/accounts",
    );
    expect(navigationPath(accountsModel, "web")).toBe(
      "/conversations/web-records",
    );

    const agentModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "agent",
    };
    expect(navigationPath(agentModel, "workspace")).toBe(
      "/ai-capabilities/chat",
    );
  });

  it("routes retired conversation tabs and unimplemented tabs to /under-construction", () => {
    const model = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "conversations",
    };
    expect(navigationPath(model, "sources")).toBe("/under-construction");
    expect(navigationPath(model, "adapters")).toBe("/under-construction");

    const mcpModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "mcp",
    };
    expect(navigationPath(mcpModel, "servers")).toBe("/under-construction");

    const rulesModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "rules",
    };
    expect(navigationPath(rulesModel, "overview")).toBe("/under-construction");
    expect(navigationPath(rulesModel, "policies")).toBe("/under-construction");
    expect(navigationPath(rulesModel, "conflicts")).toBe("/under-construction");

    const profilesModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "profiles",
    };
    expect(navigationPath(profilesModel, "overview")).toBe(
      "/under-construction",
    );
    expect(navigationPath(profilesModel, "templates")).toBe(
      "/under-construction",
    );
    expect(navigationPath(profilesModel, "plans")).toBe("/under-construction");

    const promptsModel = {
      ...fallbackNavigationModel,
      activeHeaderTabId: "prompts",
    };
    expect(navigationPath(promptsModel, "templates")).toBe(
      "/under-construction",
    );
    expect(navigationPath(promptsModel, "targets")).toBe("/under-construction");
  });
});
