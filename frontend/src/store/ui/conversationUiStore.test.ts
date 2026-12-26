import { afterEach, describe, expect, it } from "vitest";
import { useConversationUiStore } from "./conversationUiStore";
import { resetWorkspaceUiStores } from "./resetWorkspaceUiStores";

afterEach(() => useConversationUiStore.getState().reset());

describe("conversationUiStore", () => {
  it("keeps session and web record slots independent", () => {
    const store = useConversationUiStore.getState();
    store.updateSlice("session", (slice) => ({
      ...slice,
      selectedAppId: "codex",
      selectedQuestionId: "turn-1",
      selectedSessionId: "session-1",
      sessionView: "detail",
    }));

    expect(useConversationUiStore.getState().slices.session.selectedAppId).toBe(
      "codex",
    );
    expect(
      useConversationUiStore.getState().slices.web.selectedAppId,
    ).toBeNull();
    expect(useConversationUiStore.getState().slices.web.sessionView).toBe(
      "browser",
    );
  });

  it("restores selections and filters after a component unmount", () => {
    const store = useConversationUiStore.getState();
    store.updateSlice("web", (slice) => ({
      ...slice,
      query: "claude",
      selectedWebSourceId: "src-1",
      sessionSortBy: "title",
      sessionSortDirection: "asc",
    }));
    store.setBrowserScrollTop("web", 512);

    const restored = useConversationUiStore.getState().slices.web;
    expect(restored.query).toBe("claude");
    expect(restored.selectedWebSourceId).toBe("src-1");
    expect(restored.sessionSortBy).toBe("title");
    expect(restored.sessionSortDirection).toBe("asc");
    expect(restored.browserScrollTop).toBe(512);
  });

  it("pushes and pops return origins in LIFO order, nulling the empty stack", () => {
    const store = useConversationUiStore.getState();

    store.pushReturnOrigin("session", { kind: "memory", subNavId: "recent" });
    store.pushReturnOrigin("session", {
      kind: "parent-session",
      parentSessionId: "parent-1",
    });

    expect(store.popReturnOrigin("session")).toEqual({
      kind: "parent-session",
      parentSessionId: "parent-1",
    });
    expect(store.popReturnOrigin("session")).toEqual({
      kind: "memory",
      subNavId: "recent",
    });
    // 空栈压入会自动补底 browser，因此逐级弹完后仍有地板可回。
    expect(store.popReturnOrigin("session")).toEqual({ kind: "browser" });
    expect(store.popReturnOrigin("session")).toBeNull();
    expect(store.popReturnOrigin("session")).toBeNull();
  });

  it("preserves multi-layer stack order across nested origins", () => {
    const store = useConversationUiStore.getState();

    store.setReturnStack("session", [{ kind: "memory", subNavId: "recall" }]);
    store.pushReturnOrigin("session", {
      kind: "parent-session",
      parentSessionId: "parent-1",
      parentTurnIndex: 2,
    });

    expect(
      useConversationUiStore.getState().slices.session.returnStack,
    ).toEqual([
      { kind: "memory", subNavId: "recall" },
      {
        kind: "parent-session",
        parentSessionId: "parent-1",
        parentTurnIndex: 2,
      },
    ]);
  });

  it("keeps return stacks isolated per record kind", () => {
    const store = useConversationUiStore.getState();

    store.pushReturnOrigin("web", { kind: "memory", subNavId: "recall" });

    expect(
      useConversationUiStore.getState().slices.session.returnStack,
    ).toEqual([]);
    expect(useConversationUiStore.getState().slices.web.returnStack).toEqual([
      { kind: "browser" },
      { kind: "memory", subNavId: "recall" },
    ]);
  });

  it("clears only memory origins from both slots while preserving order", () => {
    const store = useConversationUiStore.getState();
    store.setReturnStack("session", [
      { kind: "memory", subNavId: "recent" },
      { kind: "browser" },
      { kind: "memory", subNavId: "recall" },
      { kind: "parent-session", parentSessionId: "p1" },
    ]);
    store.setReturnStack("web", [
      { kind: "search-dialog", recordKind: "web", activeHitKey: "k" },
      { kind: "memory", subNavId: "recent" },
    ]);

    store.clearCrossPageReturnOrigins();

    expect(
      useConversationUiStore.getState().slices.session.returnStack,
    ).toEqual([
      { kind: "browser" },
      { kind: "parent-session", parentSessionId: "p1" },
    ]);
    expect(useConversationUiStore.getState().slices.web.returnStack).toEqual([
      { kind: "search-dialog", recordKind: "web", activeHitKey: "k" },
    ]);
  });

  it("clears return stacks when the workspace UI stores reset for a tenant switch", () => {
    const store = useConversationUiStore.getState();
    store.setReturnStack("session", [{ kind: "browser" }]);
    store.setReturnStack("web", [
      { kind: "parent-session", parentSessionId: "p1" },
    ]);

    resetWorkspaceUiStores();

    const { slices } = useConversationUiStore.getState();
    expect(slices.session.returnStack).toEqual([]);
    expect(slices.web.returnStack).toEqual([]);
  });

  it("resets every slot back to the pristine defaults", () => {
    const store = useConversationUiStore.getState();
    store.updateSlice("session", (slice) => ({
      ...slice,
      contentVisibility: { ...slice.contentVisibility, tool: false },
      selectedSessionId: "session-1",
      sessionView: "detail",
    }));
    store.setBrowserScrollTop("session", 200);
    store.reset();

    const { slices } = useConversationUiStore.getState();
    expect(slices.session.selectedSessionId).toBeNull();
    expect(slices.session.sessionView).toBe("browser");
    expect(slices.session.browserScrollTop).toBe(0);
    // 缺省集合为空：有效可见性由全局默认配置 + 当前窗口显式覆写叠加派生。
    expect(slices.session.contentVisibility).toEqual({});
  });

  it("persists model tag filters, skill filters, and SkillInvocationsPage filters across remounts", () => {
    const store = useConversationUiStore.getState();
    store.updateSlice("session", (slice) => ({
      ...slice,
      selectedModelTagIds: ["tag-a"],
      selectedSkillIds: ["sk-1"],
    }));
    store.setSkillInvocationsQuery("retro");
    store.setSkillInvocationsSessionQuery("spec");
    store.setSkillInvocationsFilter("needs_remapping");
    store.setSkillInvocationsListScrollTop(180);
    store.setSkillInvocationsSessionsScrollTop(360);

    const state = useConversationUiStore.getState();
    expect(state.slices.session.selectedModelTagIds).toEqual(["tag-a"]);
    expect(state.slices.session.selectedSkillIds).toEqual(["sk-1"]);
    expect(state.skillInvocationsQuery).toBe("retro");
    expect(state.skillInvocationsSessionQuery).toBe("spec");
    expect(state.skillInvocationsFilter).toBe("needs_remapping");
    expect(state.skillInvocationsListScrollTop).toBe(180);
    expect(state.skillInvocationsSessionsScrollTop).toBe(360);

    state.reset();
    const afterReset = useConversationUiStore.getState();
    expect(afterReset.slices.session.selectedModelTagIds).toEqual([]);
    expect(afterReset.slices.session.selectedSkillIds).toEqual([]);
    expect(afterReset.skillInvocationsQuery).toBe("");
    expect(afterReset.skillInvocationsSessionQuery).toBe("");
    expect(afterReset.skillInvocationsFilter).toBe("all");
    expect(afterReset.skillInvocationsListScrollTop).toBe(0);
    expect(afterReset.skillInvocationsSessionsScrollTop).toBe(0);
  });
});
