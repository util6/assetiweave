/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useConversationsController } from "./useConversationsController";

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

afterEach(cleanup);

function Fixture({ recordKind }: { recordKind: "session" | "web" }) {
  const controller = useConversationsController({ recordKind });

  return (
    <>
      <output data-testid="view">{controller.sessionView}</output>
      <output data-testid="output-root">{controller.outputRoot}</output>
      <output data-testid="selected-turn-count">
        {controller.selectedTurnIds.size}
      </output>
      <output data-testid="selection">
        {[
          controller.selectedAppId,
          controller.selectedProjectKey,
          controller.selectedSessionId,
          controller.selectedTurnId,
        ].join("/")}
      </output>
      <button onClick={() => controller.openSession("session-1")} type="button">
        Open session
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
        onClick={() => controller.toggleTurnSelection("turn-1", true)}
        type="button"
      >
        Select turn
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
});
