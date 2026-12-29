/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useConversationsController } from "./useConversationsController";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({
    startSync: vi.fn(),
    taskFor: vi.fn(() => null),
  }),
}));

vi.mock("../../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({
    rebuild: vi.fn(),
    status: null,
    task: null,
  }),
}));

vi.mock("../../store/settings/useAppSettings", async (importOriginal) => {
  const actual =
    await importOriginal<
      typeof import("../../store/settings/useAppSettings")
    >();
  return {
    ...actual,
    useAppSettings: () => ({
      settings: { id: "settings" },
      settingsError: null,
      settingsLoaded: true,
      storageInfo: {},
      updateSetting: vi.fn(),
      resetSettings: vi.fn(),
      retrySave: vi.fn(),
      setColumnLayout: vi.fn(),
      setColumnLayoutAsync: vi.fn().mockResolvedValue(undefined),
    }),
  };
});

afterEach(() => cleanup());
afterEach(() => useConversationUiStore.getState().reset());

function Fixture({ recordKind }: { recordKind: "session" | "web" }) {
  const controller = useConversationsController({ recordKind });

  return (
    <>
      <output data-testid="view">{controller.sessionView}</output>
      <output data-testid="output-root">{controller.outputRoot}</output>
      <output data-testid="selected-turn-count">
        {controller.selectedTurnIds.size}
      </output>
      <output data-testid="selected-model-tags">
        {controller.selectedModelTagIds.join(",")}
      </output>
      <output data-testid="selection">
        {[
          controller.selectedAppId,
          controller.selectedProjectKey,
          controller.selectedSessionId,
          controller.selectedTurnId,
        ].join("/")}
      </output>
      <output data-testid="return-stack">
        {JSON.stringify(controller.returnStack)}
      </output>
      <output data-testid="has-direct-push">
        {String(
          Object.prototype.hasOwnProperty.call(controller, "pushReturnOrigin"),
        )}
      </output>
      <output data-testid="visibility-overrides">
        {JSON.stringify(controller.contentVisibilityOverrides)}
      </output>
      <output data-testid="export-visibility">
        {JSON.stringify(controller.exportVisibility)}
      </output>
      <button
        onClick={() =>
          controller.setExportVisibility({ answer: true, tool: false })
        }
        type="button"
      >
        Set export draft
      </button>
      <button
        onClick={() => controller.updateContentVisibility("tool", false)}
        type="button"
      >
        Hide tool
      </button>
      <button onClick={() => controller.resetContentVisibility()} type="button">
        Reset visibility
      </button>
      <button
        onClick={() =>
          controller.focusSearchTarget(
            { blockId: "b1", turnId: "t1", sessionId: "s1" },
            "skill",
          )
        }
        type="button"
      >
        Focus hidden target
      </button>
      <button onClick={() => controller.openSession("session-1")} type="button">
        Open session
      </button>
      <button
        onClick={() =>
          controller.openJumpSession("short-id-1", {
            returnOrigin: { kind: "memory", subNavId: "recent" },
          })
        }
        type="button"
      >
        Open jump session
      </button>
      <button
        onClick={() =>
          controller.syncResolvedSessionId("canonical-session-id-1")
        }
        type="button"
      >
        Sync canonical id
      </button>
      <button
        onClick={() =>
          controller.openConversationTarget({
            appId: "app-1",
            projectKey: "project-1",
            turnId: "turn-1",
            searchTarget: null,
            sessionId: "session-1",
          })
        }
        type="button"
      >
        Open target
      </button>
      <button
        onClick={() =>
          controller.openConversationTarget(
            {
              appId: "app-1",
              projectKey: "project-1",
              turnId: "turn-1",
              searchTarget: null,
              sessionId: "session-1",
            },
            { returnOrigin: { kind: "memory", subNavId: "recent" } },
          )
        }
        type="button"
      >
        Open target from memory
      </button>
      <button
        onClick={() =>
          controller.openConversationTarget(
            {
              appId: "app-1",
              projectKey: "project-1",
              turnId: "turn-1",
              searchTarget: null,
              sessionId: "session-1",
            },
            {
              returnOrigin: { kind: "parent-session", parentSessionId: "p1" },
              returnOriginMode: "push",
            },
          )
        }
        type="button"
      >
        Open target push parent
      </button>
      <button onClick={() => controller.closeSession()} type="button">
        Close session
      </button>
      <button
        onClick={() => controller.toggleTurnSelection("turn-1", true)}
        type="button"
      >
        Select turn
      </button>
      <button
        onClick={() => controller.toggleModelTagFilter("tag-a")}
        type="button"
      >
        Toggle tag a
      </button>
      <button
        onClick={() => controller.toggleModelTagFilter("tag-b")}
        type="button"
      >
        Toggle tag b
      </button>
      <button onClick={() => controller.clearModelTagFilters()} type="button">
        Clear tags
      </button>
      <button
        onClick={() => controller.pruneModelTagFilters(["tag-a", "tag-c"])}
        type="button"
      >
        Prune tags
      </button>
    </>
  );
}

describe("useConversationsController", () => {
  it("owns session navigation and selection state", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open session" }));
    fireEvent.click(screen.getByRole("button", { name: "Select turn" }));

    expect(screen.getByTestId("view").textContent).toBe("detail");
    expect(screen.getByTestId("selected-turn-count").textContent).toBe("1");
  });

  it("centralizes app, project, session, and turn target transitions", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open target" }));

    expect(screen.getByTestId("view").textContent).toBe("detail");
    expect(screen.getByTestId("selection").textContent).toBe(
      "app-1/project-1/session-1/turn-1",
    );
  });

  it("resets record-kind-specific view state when switching to web records", () => {
    const { rerender } = render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open session" }));
    rerender(<Fixture recordKind="web" />);

    expect(screen.getByTestId("view").textContent).toBe("browser");
    expect(screen.getByTestId("output-root").textContent).toBe(
      "~/Desktop/assetiweave-web-records",
    );
    expect(screen.getByTestId("selected-turn-count").textContent).toBe("0");
  });

  it("owns model tag filter toggling and clearing", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Toggle tag a" }));
    fireEvent.click(screen.getByRole("button", { name: "Toggle tag b" }));
    expect(screen.getByTestId("selected-model-tags").textContent).toBe(
      "tag-a,tag-b",
    );

    fireEvent.click(screen.getByRole("button", { name: "Toggle tag a" }));
    expect(screen.getByTestId("selected-model-tags").textContent).toBe("tag-b");

    fireEvent.click(screen.getByRole("button", { name: "Clear tags" }));
    expect(screen.getByTestId("selected-model-tags").textContent).toBe("");
  });

  it("prunes model tag filters that no longer exist in the catalog", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Toggle tag a" }));
    fireEvent.click(screen.getByRole("button", { name: "Toggle tag b" }));
    fireEvent.click(screen.getByRole("button", { name: "Prune tags" }));

    expect(screen.getByTestId("selected-model-tags").textContent).toBe("tag-a");
  });

  it("resets model tag filters when switching record kind", () => {
    const { rerender } = render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Toggle tag a" }));
    expect(screen.getByTestId("selected-model-tags").textContent).toBe("tag-a");

    rerender(<Fixture recordKind="web" />);

    expect(screen.getByTestId("selected-model-tags").textContent).toBe("");
  });

  it("seeds a browser origin when opening a session from the list", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open session" }));

    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([{ kind: "browser" }]),
    );
  });

  it("replaces the stack with the supplied origin by default", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(
      screen.getByRole("button", { name: "Open target from memory" }),
    );

    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([{ kind: "memory", subNavId: "recent" }]),
    );
  });

  it("floors an empty stack with a browser origin before pushing", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(
      screen.getByRole("button", { name: "Open target push parent" }),
    );

    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([
        { kind: "browser" },
        { kind: "parent-session", parentSessionId: "p1" },
      ]),
    );
  });

  it("appends to an existing stack in push mode", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(
      screen.getByRole("button", { name: "Open target from memory" }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Open target push parent" }),
    );

    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([
        { kind: "memory", subNavId: "recent" },
        { kind: "parent-session", parentSessionId: "p1" },
      ]),
    );
  });

  it("leaves the return stack untouched when opening without an origin", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(
      screen.getByRole("button", { name: "Open target from memory" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Open target" }));

    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([{ kind: "memory", subNavId: "recent" }]),
    );
  });

  it("empties the return stack when closing a session", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open session" }));
    fireEvent.click(screen.getByRole("button", { name: "Close session" }));

    expect(screen.getByTestId("view").textContent).toBe("browser");
    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([]),
    );
  });

  it("keeps exactly one push path: the controller exposes no direct push", () => {
    render(<Fixture recordKind="session" />);

    // 只有 openConversationTarget / openDetachedSession + returnOriginMode:"push"
    // 能压栈，避免再出现一条生产代码从未调用的重复实现。
    expect(screen.getByTestId("has-direct-push").textContent).toBe("false");
  });

  it("stores explicit visibility overrides, lets search hits force-show, and resets back to defaults", () => {
    render(<Fixture recordKind="session" />);

    expect(screen.getByTestId("visibility-overrides").textContent).toBe("{}");

    fireEvent.click(screen.getByRole("button", { name: "Hide tool" }));
    expect(screen.getByTestId("visibility-overrides").textContent).toBe(
      JSON.stringify({ tool: false }),
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Focus hidden target" }),
    );
    expect(
      JSON.parse(screen.getByTestId("visibility-overrides").textContent ?? ""),
    ).toEqual({ skill: true, tool: false });

    fireEvent.click(screen.getByRole("button", { name: "Reset visibility" }));
    expect(screen.getByTestId("visibility-overrides").textContent).toBe("{}");
  });

  it("keeps export draft visibility isolated from browse-state overrides", () => {
    render(<Fixture recordKind="session" />);
    expect(screen.getByTestId("export-visibility").textContent).toBe("{}");

    fireEvent.click(screen.getByRole("button", { name: "Hide tool" }));
    fireEvent.click(screen.getByRole("button", { name: "Set export draft" }));

    expect(screen.getByTestId("visibility-overrides").textContent).toBe(
      JSON.stringify({ tool: false }),
    );
    expect(screen.getByTestId("export-visibility").textContent).toBe(
      JSON.stringify({ answer: true, tool: false }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Reset visibility" }));
    expect(screen.getByTestId("visibility-overrides").textContent).toBe("{}");
    expect(screen.getByTestId("export-visibility").textContent).toBe(
      JSON.stringify({ answer: true, tool: false }),
    );
  });

  it("opens a detached jump session without clearing selectedTurnId and syncs the resolved canonical id", () => {
    render(<Fixture recordKind="session" />);

    fireEvent.click(screen.getByRole("button", { name: "Open target" }));
    expect(screen.getByTestId("selection").textContent).toBe(
      "app-1/project-1/session-1/turn-1",
    );

    fireEvent.click(screen.getByRole("button", { name: "Open jump session" }));
    expect(screen.getByTestId("view").textContent).toBe("detail");
    expect(screen.getByTestId("selection").textContent).toBe(
      "app-1/project-1/short-id-1/turn-1",
    );
    expect(
      useConversationUiStore.getState().slices.session.detachedSessionId,
    ).toBe("short-id-1");
    expect(screen.getByTestId("return-stack").textContent).toBe(
      JSON.stringify([{ kind: "memory", subNavId: "recent" }]),
    );

    fireEvent.click(screen.getByRole("button", { name: "Sync canonical id" }));
    expect(screen.getByTestId("selection").textContent).toBe(
      "app-1/project-1/canonical-session-id-1/turn-1",
    );
    expect(
      useConversationUiStore.getState().slices.session.detachedSessionId,
    ).toBe("canonical-session-id-1");
  });
});
