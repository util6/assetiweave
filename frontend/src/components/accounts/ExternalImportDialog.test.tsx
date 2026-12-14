// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type {
  AccountImportAdapterView,
  AccountImportItemView,
  AccountImportPreviewView,
} from "../../types/accountImport";
import { ExternalImportDialog } from "./ExternalImportDialog";

const listAccountImportAdapters = vi.fn();
const previewAccountImport = vi.fn();
const applyAccountImport = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  listAccountImportAdapters: () => listAccountImportAdapters(),
  previewAccountImport: (adapterId: string, path?: string | null) =>
    previewAccountImport(adapterId, path),
  applyAccountImport: (
    adapterId: string,
    path?: string | null,
    selectedInstanceIds?: string[] | null,
    autoProbe?: boolean,
  ) => applyAccountImport(adapterId, path, selectedInstanceIds, autoProbe),
}));

vi.mock("../../store/notifications/notificationStore", () => ({
  notify: {
    success: vi.fn(),
    warning: vi.fn(),
    error: vi.fn(),
  },
}));

const ADAPTER: AccountImportAdapterView = {
  adapterId: "cockpit_tools",
  displayName: "Cockpit Tools",
  summary: "从本机已有的 Cockpit Tools 数据目录只读导入账号凭证",
  supportedDrivers: ["codex", "claude"],
  readOnly: true,
  quotaObservations: false,
  totpEntries: false,
  detected: true,
  root: "/tmp/cockpit",
  rootOrigin: "default_directory",
  detail: "Cockpit Tools 数据根（default_directory）",
};

function item(
  instanceId: string,
  driver: string,
  status: AccountImportItemView["status"],
): AccountImportItemView {
  return {
    instanceId,
    driver,
    sourceKind: driver,
    displayName: instanceId,
    accountIdentifier: `${instanceId}@example.com`,
    region: null,
    planLabel: null,
    source: `${driver}:/tmp/index.json`,
    status,
    message: null,
  };
}

const ITEMS: AccountImportItemView[] = [
  item("acc_one", "codex", "new"),
  item("acc_two", "codex", "already_up_to_date"),
  item("claude_one", "claude", "refreshable"),
  item("claude_two", "claude", "conflict"),
];

function previewOf(items: AccountImportItemView[]): AccountImportPreviewView {
  return {
    adapterId: "cockpit_tools",
    items,
    unreadable: [],
    newCount: items.filter((entry) => entry.status === "new").length,
    refreshableCount: items.filter((entry) => entry.status === "refreshable")
      .length,
    alreadyUpToDateCount: items.filter(
      (entry) => entry.status === "already_up_to_date",
    ).length,
    conflictCount: items.filter((entry) => entry.status === "conflict").length,
    root: "/tmp/cockpit",
    rootOrigin: "default_directory",
  };
}

function renderDialog() {
  return render(
    <ExternalImportDialog onClose={vi.fn()} onImported={vi.fn()} />,
  );
}

async function chooseAdapter() {
  fireEvent.click(await screen.findByRole("button", { name: /Cockpit Tools/ }));
  await screen.findByRole("heading", { name: "codex" });
}

beforeEach(() => {
  listAccountImportAdapters.mockResolvedValue([ADAPTER]);
  previewAccountImport.mockResolvedValue(previewOf(ITEMS));
  applyAccountImport.mockResolvedValue({
    imported: ["acc_one"],
    refreshed: [],
    probed: [],
    skipped: 0,
    failed: [],
  });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("ExternalImportDialog two-step wizard", () => {
  it("stays on the source picker even when only one adapter is registered", async () => {
    renderDialog();

    expect(await screen.findByText("Cockpit Tools")).toBeTruthy();
    // A single registered source is a build fact, not a user choice: the step is never
    // skipped, and nothing is read before the user picks.
    expect(previewAccountImport).not.toHaveBeenCalled();
    expect(screen.queryByRole("heading", { name: "codex" })).toBeNull();
  });

  it("shows each source's supported engines and probe state", async () => {
    renderDialog();

    expect(await screen.findByText("Cockpit Tools")).toBeTruthy();
    expect(screen.getByText("已探测到数据根")).toBeTruthy();
    expect(screen.getByText("codex")).toBeTruthy();
    expect(screen.getByText("claude")).toBeTruthy();
    expect(screen.getByText("只读")).toBeTruthy();
  });

  it("says so honestly when the store is absent on this machine", async () => {
    listAccountImportAdapters.mockResolvedValue([
      { ...ADAPTER, detected: false, root: null },
    ]);
    renderDialog();

    expect(await screen.findByText("本机未发现")).toBeTruthy();
  });

  it("previews only after the user picks a source", async () => {
    renderDialog();
    await chooseAdapter();

    await waitFor(() => {
      expect(previewAccountImport).toHaveBeenCalledWith("cockpit_tools", null);
    });
  });

  it("groups candidates by engine", async () => {
    renderDialog();
    await chooseAdapter();

    expect(screen.getByRole("heading", { name: "codex" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "claude" })).toBeTruthy();
  });

  it("ticks only the actionable candidates by default", async () => {
    renderDialog();
    await chooseAdapter();

    const boxes = screen.getAllByRole("checkbox") as HTMLInputElement[];
    const ticked = boxes.filter((box) => box.checked).map((box) => box.value);
    // `already_up_to_date` and `conflict` are skipped by an apply, so they start unticked.
    expect(boxes.filter((box) => box.checked)).toHaveLength(2);
    expect(screen.getByRole("button", { name: /导入 2 个账号/ })).toBeTruthy();
  });

  it("disables the checkbox of a candidate an apply cannot act on", async () => {
    renderDialog();
    await chooseAdapter();

    const boxes = screen.getAllByRole("checkbox") as HTMLInputElement[];
    expect(boxes.some((box) => box.disabled)).toBe(true);
  });

  it("unticks a candidate the user clicks", async () => {
    renderDialog();
    await chooseAdapter();

    const boxes = screen.getAllByRole("checkbox") as HTMLInputElement[];
    fireEvent.click(boxes[0]!);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /导入 1 个账号/ }),
      ).toBeTruthy();
    });
  });

  it("selects and then clears a whole engine group", async () => {
    renderDialog();
    await chooseAdapter();

    // codex holds one actionable candidate, already ticked; a group toggle clears it.
    fireEvent.click(screen.getAllByRole("button", { name: "反选本组" })[0]!);
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /导入 1 个账号/ }),
      ).toBeTruthy();
    });

    fireEvent.click(screen.getAllByRole("button", { name: "全选本组" })[0]!);
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /导入 2 个账号/ }),
      ).toBeTruthy();
    });
  });

  it("imports only the ticked candidates with auto-probe off by default", async () => {
    renderDialog();
    await chooseAdapter();

    fireEvent.click(screen.getByRole("button", { name: /导入 2 个账号/ }));
    await waitFor(() => {
      expect(applyAccountImport).toHaveBeenCalledWith(
        "cockpit_tools",
        null,
        expect.arrayContaining(["acc_one", "claude_one"]),
        false,
      );
    });
  });

  it("opts into probing only when the user turns the switch on", async () => {
    renderDialog();
    await chooseAdapter();

    fireEvent.click(screen.getByLabelText("导入后自动探活"));
    fireEvent.click(screen.getByRole("button", { name: /导入 2 个账号/ }));

    await waitFor(() => {
      expect(applyAccountImport).toHaveBeenCalledWith(
        "cockpit_tools",
        null,
        expect.any(Array),
        true,
      );
    });
  });

  it("re-reads the source when the directory is changed", async () => {
    renderDialog();
    await chooseAdapter();

    fireEvent.change(screen.getByPlaceholderText("~/.cockpit_tools"), {
      target: { value: "/tmp/other" },
    });
    fireEvent.click(screen.getByRole("button", { name: /重新探测/ }));

    await waitFor(() => {
      expect(previewAccountImport).toHaveBeenCalledWith(
        "cockpit_tools",
        "/tmp/other",
      );
    });
  });

  it("returns to the source picker and forgets the previous preview", async () => {
    renderDialog();
    await chooseAdapter();

    fireEvent.click(screen.getByRole("button", { name: /返回选择来源/ }));

    expect(await screen.findByText("Cockpit Tools")).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "codex" })).toBeNull();
  });

  it("reports a failed source listing through the notification centre", async () => {
    const { notify } = await import(
      "../../store/notifications/notificationStore"
    );
    listAccountImportAdapters.mockRejectedValue(new Error("boom"));
    renderDialog();

    await waitFor(() => {
      expect(notify.error).toHaveBeenCalledWith("boom");
    });
  });
});
