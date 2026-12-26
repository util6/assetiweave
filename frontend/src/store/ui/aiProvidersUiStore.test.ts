import { afterEach, describe, expect, it } from "vitest";
import { useAiProvidersUiStore } from "./aiProvidersUiStore";

afterEach(() => {
  useAiProvidersUiStore.getState().reset();
});

describe("aiProvidersUiStore", () => {
  it("preserves filters, selections, collapsed groups, and scroll offsets across updates and resets cleanly", () => {
    const store = useAiProvidersUiStore.getState();

    store.setAcpStatusFilter("all");
    store.setAcpDistribution("npx");
    store.setAcpUpdatesOnly(true);
    store.setAcpQuery("gemini");
    store.setAcpSelectedId("gemini");
    store.setAcpSelectedAccount("opencode", "oc-1");
    store.setAcpListScrollTop(120);
    store.setAcpDetailScrollTop(240);

    store.setApiQuery("openai");
    store.setApiStatus("probed");
    store.setApiViewMode("list");
    store.setApiScrollTop(80);

    store.setAccountsBrand("claude");
    store.setAccountsQuery("work");
    store.setAccountsStatus("attention");
    store.setAccountsViewMode("list");
    store.toggleAccountsBrandCollapsed("claude");
    store.setAccountsScrollTop(160);

    const next = useAiProvidersUiStore.getState();
    expect(next.acp).toEqual({
      statusFilter: "all",
      distribution: "npx",
      updatesOnly: true,
      query: "gemini",
      selectedId: "gemini",
      selectedAccountByDriver: { opencode: "oc-1" },
      listScrollTop: 120,
      detailScrollTop: 240,
    });
    expect(next.api).toEqual({
      query: "openai",
      status: "probed",
      viewMode: "list",
      focusInstanceId: null,
      scrollTop: 80,
    });
    expect(next.accounts).toEqual({
      brand: "claude",
      query: "work",
      status: "attention",
      viewMode: "list",
      collapsed: { claude: true },
      focusInstanceId: null,
      scrollTop: 160,
    });

    next.reset();
    expect(useAiProvidersUiStore.getState().acp.statusFilter).toBe("installed");
    expect(useAiProvidersUiStore.getState().api.viewMode).toBe("grid");
    expect(useAiProvidersUiStore.getState().accounts.collapsed).toEqual({});
  });

  it("applies cross-tab deep links without wiping unrelated filters", () => {
    const store = useAiProvidersUiStore.getState();
    store.setAcpQuery("keep-me");
    store.applyAcpDeepLink({ statusFilter: "installed", focusEngine: "codex" });
    expect(useAiProvidersUiStore.getState().acp.query).toBe("keep-me");
    expect(useAiProvidersUiStore.getState().acp.selectedId).toBe("codex");

    store.setAccountsQuery("team");
    store.applyAccountsDeepLink({ brand: "opencode", instanceId: "oc-2" });
    expect(useAiProvidersUiStore.getState().accounts.query).toBe("team");
    expect(useAiProvidersUiStore.getState().accounts.brand).toBe("opencode");
    expect(useAiProvidersUiStore.getState().accounts.focusInstanceId).toBe(
      "oc-2",
    );
  });
});
