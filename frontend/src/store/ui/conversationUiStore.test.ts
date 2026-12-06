import { afterEach, describe, expect, it } from "vitest";
import { useConversationUiStore } from "./conversationUiStore";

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
    // 缺省集合只保留 `Answer` 骨架；未出现的键语义为「可见」。
    expect(slices.session.contentVisibility).toEqual({ answer: true });
  });
});
