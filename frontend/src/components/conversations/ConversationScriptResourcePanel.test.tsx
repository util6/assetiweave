/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import { conversationKeys } from "../../app/query/conversationQueries";
import {
  QueryScopeContext,
  type QueryScopeContextValue,
} from "../../app/query/QueryScopeProvider";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { ConversationAdapterPackageCatalogEntry } from "../../services/conversations";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { ConversationScriptResourcePanel } from "./ConversationScriptResourcePanel";

beforeAll(() => {
  window.HTMLElement.prototype.hasPointerCapture = vi.fn();
  window.HTMLElement.prototype.setPointerCapture = vi.fn();
  window.HTMLElement.prototype.releasePointerCapture = vi.fn();
  window.HTMLElement.prototype.scrollIntoView = vi.fn();
});

const serviceMocks = vi.hoisted(() => ({
  checkUpdates: vi.fn(),
  deleteVersion: vi.fn(),
  getTask: vi.fn(),
  inspect: vi.fn(),
  install: vi.fn(),
  list: vi.fn(),
  listReleases: vi.fn(),
  listVersions: vi.fn(),
  prepare: vi.fn(),
  refreshCatalogs: vi.fn(),
  register: vi.fn(),
  setEnabled: vi.fn(),
  subscribeInstallTaskListener: null as null | ((snapshot: unknown) => void),
  unregister: vi.fn(),
  uninstall: vi.fn(),
  update: vi.fn(),
}));

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    checkConversationAdapterPackageUpdates: serviceMocks.checkUpdates,
    deleteConversationAdapterPackageVersion: serviceMocks.deleteVersion,
    getConversationAdapterPackageTask: serviceMocks.getTask,
    inspectConversationAdapterPackage: serviceMocks.inspect,
    installConversationAdapterPackage: serviceMocks.install,
    listConversationAdapterPackageReleases: serviceMocks.listReleases,
    listConversationAdapterPackages: serviceMocks.list,
    listInstalledConversationAdapterPackageVersions: serviceMocks.listVersions,
    prepareConversationAdapterPackageChange: serviceMocks.prepare,
    refreshConversationAdapterCatalogs: serviceMocks.refreshCatalogs,
    registerConversationAdapter: serviceMocks.register,
    setConversationAdapterEnabled: serviceMocks.setEnabled,
    subscribeConversationScriptInstallTask: vi.fn(
      (listener: (snapshot: unknown) => void) => {
        serviceMocks.subscribeInstallTaskListener = listener;
        return Promise.resolve(() => {
          if (serviceMocks.subscribeInstallTaskListener === listener) {
            serviceMocks.subscribeInstallTaskListener = null;
          }
        });
      },
    ),
    unregisterConversationAdapter: serviceMocks.unregister,
    uninstallConversationAdapterPackage: serviceMocks.uninstall,
    updateConversationAdapterPackage: serviceMocks.update,
  };
});

describe("ConversationScriptResourcePanel", () => {
  beforeEach(() => {
    serviceMocks.subscribeInstallTaskListener = null;
    useNotificationStore.getState().clear();
    serviceMocks.checkUpdates.mockReset().mockResolvedValue([]);
    serviceMocks.deleteVersion.mockReset().mockResolvedValue({ deleted: true });
    serviceMocks.getTask.mockReset().mockResolvedValue(null);
    serviceMocks.list.mockReset().mockResolvedValue(entries);
    serviceMocks.refreshCatalogs.mockReset().mockResolvedValue([]);
    serviceMocks.inspect.mockReset().mockResolvedValue({
      origin: "managed_release",
      package: entries[1].installed_package,
      adapter: entries[1].installed_adapter,
      affected_sources: [
        {
          id: "codex-live",
          adapter_id: "codex",
          name: "Codex Live",
          kind: "directory",
          location: "/tmp/codex",
          enabled: true,
          created_at: "2026-07-15T00:00:00Z",
          updated_at: "2026-07-15T00:00:00Z",
        },
      ],
    });
    serviceMocks.listReleases.mockReset().mockResolvedValue([release]);
    serviceMocks.listVersions.mockReset().mockResolvedValue([]);
    serviceMocks.prepare.mockReset().mockResolvedValue({
      action: "update",
      origin: "managed_release",
      package_id: "io.github.util6.codex-session",
      adapter_id: "codex",
      managed_paths: ["/tmp/packages/io.github.util6.codex-session"],
      affected_sources: [],
      task_conflicts: [],
      preserves_conversation_records: true,
      risk: "high_risk_write",
      confirmation_required: true,
    });
    serviceMocks.register.mockReset().mockResolvedValue({});
    serviceMocks.setEnabled.mockReset().mockResolvedValue({
      adapterId: "builtin-codex",
      pluginId: "com.assetiweave.builtin-codex",
      enabled: false,
      source: "sqlite",
    });
    serviceMocks.update.mockReset().mockResolvedValue({
      id: "update-1",
      status: "running",
      action: "update",
      item_id: "io.github.util6.codex-session",
      package_id: "io.github.util6.codex-session",
      version: "1.0.1",
      catalog_url: null,
      dry_run: false,
      phase: "updating",
      started_at: "2026-07-15T00:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    });
    serviceMocks.install.mockReset().mockResolvedValue({
      id: "install-1",
      status: "running",
      action: "install",
      item_id: "io.github.util6.qwen-session",
      package_id: "io.github.util6.qwen-session",
      version: "0.1.0",
      catalog_url: null,
      dry_run: false,
      phase: "installing",
      started_at: "2026-07-15T00:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    });
    serviceMocks.uninstall.mockReset().mockResolvedValue({
      id: "uninstall-1",
      status: "running",
      action: "uninstall",
      item_id: "io.github.util6.codex-session",
      package_id: "io.github.util6.codex-session",
      version: "1.0.0",
      catalog_url: null,
      dry_run: false,
      phase: "uninstalling",
      started_at: "2026-07-15T00:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    });
    serviceMocks.unregister
      .mockReset()
      .mockResolvedValue({ unregistered: true });
  });

  afterEach(() => {
    serviceMocks.subscribeInstallTaskListener = null;
    useNotificationStore.getState().clear();
    cleanup();
    vi.clearAllMocks();
  });

  it("separates connected, update, and discover views", async () => {
    renderPanel();

    expect(await screen.findByText("Built-in Codex")).toBeTruthy();
    expect(screen.getByText("Codex Session Parser")).toBeTruthy();
    expect(screen.queryByText("Qwen Web Harvester")).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /Updates \(1\)/ }));
    expect(screen.getByText("Codex Session Parser")).toBeTruthy();
    expect(screen.queryByText("Built-in Codex")).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /Discover \(1\)/ }));
    expect(screen.getByText("Qwen Web Harvester")).toBeTruthy();
  });

  it("renders backend-provided portable manifest paths", async () => {
    renderPanel();

    expect(
      await screen.findByText(
        "~/conversation-adapters/codex/conversation-adapter.json",
      ),
    ).toBeTruthy();
    expect(
      screen.queryByText("/tmp/package/conversation-adapter.json"),
    ).toBeNull();
  });

  it("shows installed adapters that are ahead of the catalog without offering an update", async () => {
    const aheadEntry: ConversationAdapterPackageCatalogEntry = {
      ...entries[1],
      update_available: false,
      ahead_of_release: true,
      status: "ahead_of_release",
      update_status: { state: "aheadOfRemote", local: "1.1.0" },
      installed_package: {
        ...entries[1].installed_package!,
        version: "1.1.0",
      },
      installed_adapter: {
        ...entries[1].installed_adapter!,
        version: "1.1.0",
      },
    };
    serviceMocks.list.mockResolvedValueOnce([aheadEntry]);

    renderPanel();

    expect(await screen.findByText("Ahead")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("shows an accessible loading indicator while the catalog is validated", async () => {
    let resolveCatalog: (
      value: ConversationAdapterPackageCatalogEntry[],
    ) => void = () => undefined;
    serviceMocks.list.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveCatalog = resolve;
      }),
    );

    renderPanel();

    expect(screen.getByRole("status").textContent).toContain(
      "Validating script directories",
    );
    resolveCatalog(entries);
    expect(await screen.findByText("Built-in Codex")).toBeTruthy();
  });

  it("keeps visible entries rendered while refreshing in background without flashing skeleton", async () => {
    let resolveRefresh: (
      value: ConversationAdapterPackageCatalogEntry[],
    ) => void = () => undefined;
    serviceMocks.list.mockResolvedValueOnce(entries);

    renderPanel();

    expect(await screen.findByText("Built-in Codex")).toBeTruthy();

    serviceMocks.list.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveRefresh = resolve;
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

    // Items remain visible during refresh!
    expect(screen.getByText("Built-in Codex")).toBeTruthy();
    // Non-blocking validating status is shown
    expect(screen.getByRole("status").textContent).toContain(
      "Validating script directories",
    );

    // Complete refresh
    resolveRefresh(entries);
    await waitFor(() => {
      expect(screen.queryByRole("status")).toBeNull();
    });
    expect(screen.getByText("Built-in Codex")).toBeTruthy();
  });

  it("does not re-trigger initial loading when parent re-renders with new callback references", async () => {
    serviceMocks.list.mockResolvedValue(entries);

    const queryClient = createTestQueryClient();
    function DynamicParent({ step }: { step: number }) {
      return (
        <QueryClientProvider client={queryClient}>
          <QueryScopeContext.Provider value={testScopeValue}>
            <I18nProvider>
              <ConversationScriptResourcePanel
                onInstalled={() => {
                  void step;
                }}
                onManifestSelect={() => {}}
                recordKind="session"
              />
            </I18nProvider>
          </QueryScopeContext.Provider>
        </QueryClientProvider>
      );
    }

    const { rerender } = render(<DynamicParent step={1} />);

    expect(await screen.findByText("Built-in Codex")).toBeTruthy();
    expect(serviceMocks.list).toHaveBeenCalledTimes(1);

    rerender(<DynamicParent step={2} />);

    // Must NOT call listConversationAdapterPackages again!
    expect(serviceMocks.list).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Built-in Codex")).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows runtime details, version history, and changelog", async () => {
    renderPanel();
    const details = await screen.findAllByRole("button", { name: "Details" });
    fireEvent.click(details[1]);

    expect(
      await screen.findByText("io.github.util6.codex-session"),
    ).toBeTruthy();
    expect(
      screen.getByText(/Improve Codex session parsing compatibility/),
    ).toBeTruthy();
    expect(
      screen.getByRole("combobox", {
        name: "Select install version",
      }).textContent,
    ).toContain("1.0.1");
  });

  it("refreshes the open detail version after the market catalog reloads", async () => {
    const refreshedEntries = entries.map((entry) =>
      entry.item.id === "io.github.util6.codex-session"
        ? {
            ...entry,
            installed_package: {
              ...entry.installed_package!,
              version: "1.0.1",
            },
            installed_adapter: {
              ...entry.installed_adapter!,
              version: "1.0.1",
            },
            status: "legacy_installed" as const,
            update_available: false,
          }
        : entry,
    );
    serviceMocks.list
      .mockReset()
      .mockResolvedValueOnce(entries)
      .mockResolvedValueOnce(refreshedEntries);
    renderPanel();

    const details = await screen.findAllByRole("button", { name: "Details" });
    fireEvent.click(details[1]);
    await waitFor(() =>
      expect(detailFieldValue("Current version")).toBe("1.0.0"),
    );

    const checkUpdatesButton = Array.from(
      document.querySelectorAll("button"),
    ).find((button) => button.textContent?.includes("Check for updates"));
    expect(checkUpdatesButton).toBeTruthy();
    fireEvent.click(checkUpdatesButton!);

    await waitFor(() => {
      expect(detailFieldValue("Current version")).toBe("1.0.1");
    });
  });

  it("does not execute an update until preflight is explicitly confirmed", async () => {
    renderPanel();
    fireEvent.click(await screen.findByRole("tab", { name: /Updates \(1\)/ }));
    // 四态口径：可更新项的主操作带上目标版本号。
    fireEvent.click(screen.getByRole("button", { name: "Update to v1.0.1" }));

    await waitFor(() => expect(serviceMocks.prepare).toHaveBeenCalledTimes(1));
    expect(serviceMocks.update).not.toHaveBeenCalled();
    const updateButtons = await screen.findAllByRole("button", {
      name: "Update",
    });
    fireEvent.click(updateButtons[updateButtons.length - 1]);

    await waitFor(() => {
      expect(serviceMocks.update).toHaveBeenCalledWith({
        packageId: "io.github.util6.codex-session",
        version: undefined,
        confirmed: true,
      });
    });
  });

  it("checks for updates explicitly and opens the updates view", async () => {
    serviceMocks.checkUpdates.mockResolvedValueOnce([
      {
        package_id: "io.github.util6.codex-session",
        current_version: "1.0.0",
        latest_compatible_release: release,
        update_available: true,
        install_source: "registry",
        update_status: { state: "updateAvailable", latest: "1.0.1" },
      },
    ]);
    renderPanel();

    expect(await screen.findByText("Built-in Codex")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));

    await waitFor(() =>
      expect(serviceMocks.checkUpdates).toHaveBeenCalledWith({ force: true }),
    );
    await waitFor(() => expect(serviceMocks.list).toHaveBeenCalledTimes(2));
    expect(
      screen
        .getByRole("tab", { name: /Updates \(1\)/ })
        .getAttribute("aria-selected"),
    ).toBe("true");
  });

  it("registers a discovered package only after explicit confirmation", async () => {
    renderPanel();
    fireEvent.click(await screen.findByRole("tab", { name: /Discover \(1\)/ }));
    fireEvent.click(screen.getByRole("button", { name: "Register" }));

    await waitFor(() =>
      expect(serviceMocks.prepare).toHaveBeenCalledWith({
        action: "install",
        packageId: "io.github.util6.qwen-session",
        adapterId: "qwen",
      }),
    );
    expect(serviceMocks.install).not.toHaveBeenCalled();
    const registerButtons = screen.getAllByRole("button", { name: "Register" });
    fireEvent.click(registerButtons[registerButtons.length - 1]);

    await waitFor(() =>
      expect(serviceMocks.install).toHaveBeenCalledWith({
        packageId: "io.github.util6.qwen-session",
        version: undefined,
        confirmed: true,
      }),
    );
  });

  it("registers a valid package discovered in the local adapter directory", async () => {
    const localEntry: ConversationAdapterPackageCatalogEntry = {
      item: {
        id: "local.session-parser",
        name: "Local Session Parser",
        version: "1.0.0",
        record_kind: "session",
        provider: "local_directory",
        adapter_id: "local-session",
        tags: [],
        manifest_file: "conversation-adapter.json",
        source: {
          type: "local_directory",
          url: "/tmp/conversation-adapters/local-session",
        },
      },
      installed: false,
      update_available: false,
      ahead_of_release: false,
      runtime_ready: false,
      status: "not_installed",
      install_source: "developer",
      update_status: { state: "upToDate" },
      install_path: "/tmp/conversation-adapters/local-session",
      display_install_path:
        "~/.assetiweave/conversation-adapters/local-session",
      display_manifest_path:
        "~/.assetiweave/conversation-adapters/local-session/conversation-adapter.json",
    };
    serviceMocks.list.mockResolvedValueOnce([localEntry]);

    renderPanel();
    fireEvent.click(await screen.findByRole("tab", { name: /Discover \(1\)/ }));
    fireEvent.click(screen.getByRole("button", { name: "Register" }));

    await waitFor(() =>
      expect(serviceMocks.register).toHaveBeenCalledWith(
        "/tmp/conversation-adapters/local-session/conversation-adapter.json",
        false,
        true,
      ),
    );
    expect(serviceMocks.prepare).not.toHaveBeenCalled();
    expect(serviceMocks.install).not.toHaveBeenCalled();
  });

  it("uninstalls a managed runtime without using the delete action", async () => {
    serviceMocks.list.mockResolvedValueOnce([entries[1]]);
    renderPanel();
    expect(
      await screen.findByRole("button", { name: "Manage / delete" }),
    ).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Uninstall" }));
    const confirmDialog = await screen.findByRole("dialog", {
      name: "Confirm plugin change",
    });
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Uninstall" }),
    );

    await waitFor(() =>
      expect(serviceMocks.uninstall).toHaveBeenCalledWith({
        packageId: "io.github.util6.codex-session",
        confirmed: true,
      }),
    );
    expect(serviceMocks.deleteVersion).not.toHaveBeenCalled();
  });

  it("opens managed version deletion from the market row", async () => {
    renderPanel();

    fireEvent.click(
      await screen.findByRole("button", { name: "Manage / delete" }),
    );

    expect(
      await screen.findByRole("heading", {
        name: "Installed offline versions",
      }),
    ).toBeTruthy();
    expect(
      screen.getByText("Uninstall the running version before deleting it."),
    ).toBeTruthy();
  });

  it("presents external runtime unregistering as uninstall while retaining its files", async () => {
    const localEntry: ConversationAdapterPackageCatalogEntry = {
      ...entries[1],
      update_available: false,
      status: "local_registered",
      installed_package: {
        ...entries[1].installed_package!,
        package_id: "com.util6.zcode-local",
        adapter_id: "zcode",
        origin: "local_directory",
        install_dir: "/Users/example/zcode-adapter",
      },
      installed_adapter: {
        ...entries[1].installed_adapter!,
        id: "zcode",
      },
    };
    serviceMocks.list.mockResolvedValueOnce([localEntry]);
    renderPanel();

    expect(
      screen.queryByRole("button", { name: "Manage / delete" }),
    ).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "Uninstall" }));
    const confirmDialog = await screen.findByRole("dialog", {
      name: "Confirm plugin change",
    });
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Uninstall" }),
    );

    await waitFor(() =>
      expect(serviceMocks.unregister).toHaveBeenCalledWith({
        adapterId: "zcode",
        confirmed: true,
      }),
    );
    expect(serviceMocks.uninstall).not.toHaveBeenCalled();
    expect(serviceMocks.deleteVersion).not.toHaveBeenCalled();
  });

  it("offers uninstall for a built-in runtime and disables it through unregister", async () => {
    serviceMocks.list.mockResolvedValueOnce([entries[0]]);
    renderPanel();

    expect(
      screen.queryByRole("button", { name: "Manage / delete" }),
    ).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "Uninstall" }));
    const confirmDialog = await screen.findByRole("dialog", {
      name: "Confirm plugin change",
    });
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Uninstall" }),
    );

    await waitFor(() =>
      expect(serviceMocks.unregister).toHaveBeenCalledWith({
        adapterId: "builtin-codex",
        confirmed: true,
      }),
    );
  });

  it("shows a disabled built-in runtime as uninstalled without delete actions", async () => {
    serviceMocks.list.mockResolvedValueOnce([
      {
        ...entries[0],
        runtime_ready: false,
        status: "uninstalled",
        installed_adapter: {
          ...entries[0].installed_adapter!,
          enabled: false,
          manifest_path: "/tmp/builtin/conversation-adapter.json",
        },
      },
    ]);
    renderPanel();

    expect(
      await screen.findByText("Uninstalled (files and records retained)"),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Uninstall" })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Manage / delete" }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "Delete version" })).toBeNull();
  });

  it("keeps a register entry for an uninstalled built-in runtime", async () => {
    serviceMocks.list.mockResolvedValueOnce([
      {
        ...entries[0],
        runtime_ready: false,
        status: "uninstalled",
        installed_adapter: {
          ...entries[0].installed_adapter!,
          enabled: false,
          manifest_path: "/tmp/builtin/conversation-adapter.json",
        },
      },
    ]);
    renderPanel();

    fireEvent.click(await screen.findByRole("button", { name: "Register" }));

    await waitFor(() =>
      expect(serviceMocks.register).toHaveBeenCalledWith(
        "/tmp/builtin/conversation-adapter.json",
        false,
        true,
      ),
    );
  });

  it("allows deleting the last installed version after its runtime is uninstalled", async () => {
    const uninstalledEntry: ConversationAdapterPackageCatalogEntry = {
      ...entries[1],
      runtime_ready: false,
      status: "uninstalled",
      installed_adapter: null,
      installed_package: {
        ...entries[1].installed_package!,
        runtime_ready: false,
        runtime_gate_status: "runtime_missing",
      },
    };
    serviceMocks.list.mockResolvedValueOnce([uninstalledEntry]);
    serviceMocks.inspect.mockResolvedValueOnce({
      origin: "managed_release",
      package: uninstalledEntry.installed_package,
      adapter: null,
      affected_sources: [],
    });
    serviceMocks.listVersions.mockResolvedValueOnce([
      {
        package_id: "io.github.util6.codex-session",
        version: "1.0.0",
        install_dir:
          "/tmp/packages/io.github.util6.codex-session/versions/1.0.0",
        artifact_hash: "artifact-hash",
        content_hash: "content-hash",
        runtime_gate_status: "ready",
        installed_at: "2026-07-15T00:00:00Z",
      },
    ]);
    renderPanel();

    fireEvent.click(await screen.findByRole("button", { name: "Details" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Delete version" }),
    );
    const confirmDialog = await screen.findByRole("dialog", {
      name: "Delete version",
    });
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Delete version" }),
    );

    await waitFor(() =>
      expect(serviceMocks.deleteVersion).toHaveBeenCalledWith({
        packageId: "io.github.util6.codex-session",
        version: "1.0.0",
        confirmed: true,
      }),
    );
  });

  it("counts local directory pending updates in the updates tab and offers an update action", async () => {
    serviceMocks.list.mockResolvedValue([localPackageEntry]);
    renderPanel();

    expect(await screen.findByText("Local Session Parser")).toBeTruthy();
    expect(screen.getByRole("tab", { name: /Updates \(1\)/ })).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /Updates \(1\)/ }));
    const updatesView = screen.getByRole("tab", {
      name: /Updates \(1\)/,
    });
    expect(updatesView.getAttribute("aria-selected")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Update" }));

    await waitFor(() =>
      expect(serviceMocks.prepare).toHaveBeenCalledWith({
        action: "update",
        packageId: "local.session-parser",
        adapterId: "local-session",
      }),
    );
  });

  it("offers update and trust details from the detail dialog of a local directory package", async () => {
    serviceMocks.list.mockResolvedValue([localPackageEntry]);
    serviceMocks.listReleases.mockResolvedValue([]);
    renderPanel();

    fireEvent.click(await screen.findByRole("button", { name: "Details" }));

    const dialog = await screen.findByRole("dialog", {
      name: "Local Session Parser",
    });
    expect(within(dialog).getByRole("button", { name: "Update" })).toBeTruthy();
    expect(detailFieldValue("Trusted version")).toBe("1.1.0");
    expect(detailFieldValue("Managed directory version")).toBe("1.2.0");
    expect(detailFieldValue("Current content hash")).toBe("local-content-hash");
    expect(detailFieldValue("Trusted hash")).toBe("local-trusted-hash");
  });

  it("applies a local directory update after confirmation and refreshes the catalog", async () => {
    serviceMocks.list.mockResolvedValue([localPackageEntry]);
    serviceMocks.update.mockResolvedValue({
      id: "update-local-1",
      status: "completed",
      action: "update",
      item_id: "local.session-parser",
      package_id: "local.session-parser",
      version: "1.2.0",
      catalog_url: null,
      dry_run: false,
      phase: "completed",
      started_at: "2026-07-15T00:00:00Z",
      finished_at: "2026-07-15T00:00:01Z",
      result: { manifest_path: null },
      error: null,
    });
    renderPanel();

    fireEvent.click(await screen.findByRole("tab", { name: /Updates \(1\)/ }));
    fireEvent.click(screen.getByRole("button", { name: "Update" }));

    await waitFor(() => expect(serviceMocks.prepare).toHaveBeenCalledTimes(1));
    expect(serviceMocks.update).not.toHaveBeenCalled();

    const confirmDialog = await screen.findByRole("dialog", {
      name: "Confirm plugin change",
    });
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Update" }),
    );

    await waitFor(() =>
      expect(serviceMocks.update).toHaveBeenCalledWith({
        packageId: "local.session-parser",
        version: undefined,
        confirmed: true,
      }),
    );
    // 任务完成后的目录刷新
    await waitFor(() => expect(serviceMocks.list).toHaveBeenCalledTimes(2));
  });

  it.each([
    "hash_mismatch",
    "runtime_missing",
    "manifest_invalid",
    "core_incompatible",
    "verification_failed",
  ] as const)(
    "offers repair for a non-managed package in %s state",
    async (status) => {
      serviceMocks.list.mockResolvedValueOnce([
        { ...localPackageEntry, update_available: false, status },
      ]);
      renderPanel();

      expect(
        await screen.findByRole("button", { name: "Repair" }),
      ).toBeTruthy();
    },
  );

  it("reports the same count in the update notice as the updates tab", async () => {
    serviceMocks.list.mockResolvedValue([
      entries[1],
      {
        ...localPackageEntry,
        status: "hash_mismatch",
        update_available: false,
      },
    ]);
    renderPanel();

    expect(
      await screen.findByRole("tab", { name: /Updates \(2\)/ }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        message:
          "Update check completed; 2 plugins can be updated or repaired.",
      });
    });
  });

  it("shows placeholder copy when trust details are missing", async () => {
    serviceMocks.list.mockResolvedValue([
      {
        ...localPackageEntry,
        installed_package: {
          ...localPackageEntry.installed_package!,
          installed_content_hash: null,
          trusted_package_hash: null,
        },
      },
    ]);
    renderPanel();

    fireEvent.click(await screen.findByRole("button", { name: "Details" }));

    expect(await screen.findByText("Trusted version")).toBeTruthy();
    expect(screen.getByText("Managed directory version")).toBeTruthy();
    expect(screen.getByText("Current content hash")).toBeTruthy();
    expect(screen.getByText("Trusted hash")).toBeTruthy();
    expect(screen.getAllByText("Not recorded").length).toBe(2);
  });

  it("routes structured backend error message to global notifications instead of [object Object] or inline red box", async () => {
    serviceMocks.list.mockRejectedValueOnce({
      code: "storage_error",
      message: "error returned from database: (code: 5) database is locked",
      retryable: false,
      details: null,
    });
    const { container } = renderPanel();

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "error returned from database: (code: 5) database is locked",
      });
    });
    expect(
      screen.queryByText(
        "error returned from database: (code: 5) database is locked",
      ),
    ).toBeNull();
    expect(screen.queryByText("[object Object]")).toBeNull();
    expect(container.querySelector(".border-status-remove\\/35")).toBeNull();
  });

  it("routes manual catalog refresh errors to global notifications while keeping visible entries intact", async () => {
    serviceMocks.list.mockResolvedValue(entries);
    const { container } = renderPanel();

    expect(await screen.findByText("Built-in Codex")).toBeTruthy();

    serviceMocks.refreshCatalogs.mockRejectedValueOnce(
      new Error("catalog timeout"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "catalog timeout",
      });
    });
    expect(screen.getByText("Built-in Codex")).toBeTruthy();
    expect(screen.queryByText("catalog timeout")).toBeNull();
    expect(container.querySelector(".border-status-remove\\/35")).toBeNull();
  });

  it("keeps the updates tab count on the four-state verdict, so ahead-of-remote and offline entries never inflate it", async () => {
    serviceMocks.list.mockResolvedValue([
      {
        ...entries[1],
        // 后端明确说本地领先远端；即便遗留布尔位仍是 true 也不该算作可更新。
        update_available: true,
        ahead_of_release: true,
        status: "ahead_of_release",
        update_status: { state: "aheadOfRemote", local: "1.1.0" },
      },
      {
        ...entries[0],
        update_available: true,
        status: "installed",
        update_status: {
          state: "offline",
          cachedAt: "2026-12-01T12:00:00Z",
        },
      },
    ]);
    renderPanel();

    expect(await screen.findByText("Codex Session Parser")).toBeTruthy();
    expect(screen.getByRole("tab", { name: /Updates \(0\)/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Update/ })).toBeNull();
    expect(
      screen.getByText("Ahead of remote (local v1.1.0 > remote v1.0.1)"),
    ).toBeTruthy();
    expect(
      screen.getByText(
        /^Offline \(catalog cached at \d{4}-\d{2}-\d{2} \d{2}:\d{2}\)$/,
      ),
    ).toBeTruthy();
  });
  it("persists the adapter switch through the backend and renders its returned state", async () => {
    renderPanel();

    const toggle = await screen.findByRole("switch", {
      name: /Built-in Codex/,
    });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(toggle);

    await waitFor(() =>
      expect(serviceMocks.setEnabled).toHaveBeenCalledWith(
        "builtin-codex",
        false,
      ),
    );
    await waitFor(() =>
      expect(
        screen
          .getByRole("switch", { name: /Built-in Codex/ })
          .getAttribute("aria-checked"),
      ).toBe("false"),
    );
  });

  it("never flips optimistically when the backend keeps the adapter enabled", async () => {
    serviceMocks.setEnabled.mockResolvedValueOnce({
      adapterId: "builtin-codex",
      pluginId: "com.assetiweave.builtin-codex",
      enabled: true,
      source: "sqlite",
    });

    renderPanel();

    const toggle = await screen.findByRole("switch", {
      name: /Built-in Codex/,
    });
    fireEvent.click(toggle);

    await waitFor(() => expect(serviceMocks.setEnabled).toHaveBeenCalled());
    expect(
      screen
        .getByRole("switch", { name: /Built-in Codex/ })
        .getAttribute("aria-checked"),
    ).toBe("true");
  });

  it("renders enable switch and toggles via package adapter_id even when installed_adapter projection is null", async () => {
    const missingAdapterEntry: ConversationAdapterPackageCatalogEntry = {
      ...entries[1],
      installed: true,
      enabled: false,
      installed_adapter: null,
      status: "manifest_invalid",
    };
    serviceMocks.list.mockResolvedValue([missingAdapterEntry]);
    serviceMocks.setEnabled.mockResolvedValueOnce({
      adapterId: "codex",
      pluginId: "com.assetiweave.codex-session",
      enabled: true,
      source: "sqlite",
    });

    renderPanel();

    const toggle = await screen.findByRole("switch", {
      name: /Codex Session Parser/,
    });
    expect(toggle.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(toggle);

    await waitFor(() =>
      expect(serviceMocks.setEnabled).toHaveBeenCalledWith("codex", true),
    );
    await waitFor(() =>
      expect(
        screen
          .getByRole("switch", { name: /Codex Session Parser/ })
          .getAttribute("aria-checked"),
      ).toBe("true"),
    );
  });

  it("refetches and renders updated switch state when adaptersPrefix is invalidated", async () => {
    const updatedEntries = entries.map((entry, index) =>
      index === 0
        ? {
            ...entry,
            enabled: false,
            installed_adapter: {
              ...entry.installed_adapter!,
              enabled: false,
            },
          }
        : entry,
    );
    serviceMocks.list
      .mockResolvedValueOnce(entries)
      .mockResolvedValueOnce(updatedEntries);

    const { queryClient } = renderPanel();

    const toggle = await screen.findByRole("switch", {
      name: /Built-in Codex/,
    });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await queryClient.invalidateQueries({
      queryKey: conversationKeys.adaptersPrefix(TEST_SCOPE),
    });

    await waitFor(() =>
      expect(
        screen
          .getByRole("switch", { name: /Built-in Codex/ })
          .getAttribute("aria-checked"),
      ).toBe("false"),
    );
  });

  it("submits background script install silently and avoids duplicate terminal top-right notifications", async () => {
    renderPanel();

    fireEvent.click(await screen.findByRole("tab", { name: /Discover \(1\)/ }));
    fireEvent.click(screen.getByRole("button", { name: "Register" }));
    await waitFor(() => expect(serviceMocks.prepare).toHaveBeenCalledTimes(1));

    const registerButtons = screen.getAllByRole("button", { name: "Register" });
    fireEvent.click(registerButtons[registerButtons.length - 1]);

    await waitFor(() => expect(serviceMocks.install).toHaveBeenCalledTimes(1));
    expect(useNotificationStore.getState().notifications).toEqual([]);

    await act(async () => {
      serviceMocks.subscribeInstallTaskListener?.({
        id: "install-1",
        status: "completed",
        action: "install",
        item_id: "io.github.util6.qwen-session",
        package_id: "io.github.util6.qwen-session",
        version: "0.1.0",
        catalog_url: null,
        dry_run: false,
        phase: "completed",
        started_at: "2026-07-15T00:00:00Z",
        finished_at: "2026-07-15T00:00:01Z",
        result: { manifest_path: null },
        error: null,
      });
    });

    await waitFor(() => expect(serviceMocks.list).toHaveBeenCalledTimes(2));
    expect(useNotificationStore.getState().notifications).toEqual([]);

    fireEvent.click(await screen.findByRole("tab", { name: /Updates \(1\)/ }));
    fireEvent.click(screen.getByRole("button", { name: "Update to v1.0.1" }));
    await waitFor(() => expect(serviceMocks.prepare).toHaveBeenCalledTimes(2));

    const updateButtons = await screen.findAllByRole("button", {
      name: "Update",
    });
    fireEvent.click(updateButtons[updateButtons.length - 1]);
    await waitFor(() => expect(serviceMocks.update).toHaveBeenCalledTimes(1));
    expect(useNotificationStore.getState().notifications).toEqual([]);

    await act(async () => {
      serviceMocks.subscribeInstallTaskListener?.({
        id: "update-1",
        status: "failed",
        action: "update",
        item_id: "io.github.util6.codex-session",
        package_id: "io.github.util6.codex-session",
        version: "1.0.1",
        catalog_url: null,
        dry_run: false,
        phase: "failed",
        started_at: "2026-07-15T00:00:00Z",
        finished_at: "2026-07-15T00:00:01Z",
        result: null,
        error: { code: "install_failed", message: "checksum mismatch" },
      });
    });

    expect(useNotificationStore.getState().notifications).toEqual([]);
  });
});

const TEST_SCOPE = { tenantId: "default", epoch: 1 };

const testScopeValue = {
  scope: TEST_SCOPE,
  activeTenant: null,
  tenants: [],
  loading: false,
  tenantBusy: false,
  error: null,
  switchActiveTenant: vi.fn(),
  createLocalTenant: vi.fn(),
  reloadTenants: vi.fn(async () => {}),
} as unknown as QueryScopeContextValue;

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
}

function renderPanel() {
  const queryClient = createTestQueryClient();
  const view = render(
    <QueryClientProvider client={queryClient}>
      <QueryScopeContext.Provider value={testScopeValue}>
        <I18nProvider>
          <ConversationScriptResourcePanel
            onInstalled={vi.fn()}
            onManifestSelect={vi.fn()}
            recordKind="session"
          />
        </I18nProvider>
      </QueryScopeContext.Provider>
    </QueryClientProvider>,
  );
  return { ...view, queryClient };
}

function detailFieldValue(label: string): string | null | undefined {
  return screen.getByText(label).parentElement?.querySelector("p.font-mono")
    ?.textContent;
}

const localPackageEntry: ConversationAdapterPackageCatalogEntry = {
  item: {
    id: "local.session-parser",
    name: "Local Session Parser",
    version: "1.2.0",
    record_kind: "session",
    provider: "local_directory",
    adapter_id: "local-session",
    tags: [],
    manifest_file: "conversation-adapter.json",
    source: {
      type: "local_directory",
      url: "/tmp/conversation-adapters/local-session",
    },
  },
  installed: true,
  update_available: true,
  ahead_of_release: false,
  runtime_ready: true,
  status: "update_available",
  install_source: "developer",
  update_status: { state: "upToDate" },
  display_install_path: "~/.assetiweave/conversation-adapters/local-session",
  display_manifest_path:
    "~/.assetiweave/conversation-adapters/local-session/conversation-adapter.json",
  installed_package: {
    package_id: "local.session-parser",
    adapter_id: "local-session",
    name: "Local Session Parser",
    version: "1.1.0",
    record_kind: "session",
    install_dir: "/tmp/conversation-adapters/local-session",
    manifest_path:
      "/tmp/conversation-adapters/local-session/conversation-adapter-package.json",
    adapter_manifest_path:
      "/tmp/conversation-adapters/local-session/conversation-adapter.json",
    runtime_protocol: "stdio-ndjson-v1",
    runtime_ready: true,
    origin: "local_directory",
    update_policy: "manual",
    latest_version: null,
    runtime_gate_status: "ready",
    installed_content_hash: "local-content-hash",
    trusted_package_hash: "local-trusted-hash",
    created_at: "2026-07-15T00:00:00Z",
    updated_at: "2026-07-15T00:00:00Z",
  },
  installed_adapter: {
    id: "local-session",
    name: "Local Session",
    kind: "external",
    version: "1.1.0",
    enabled: true,
    manifest_path:
      "/tmp/conversation-adapters/local-session/conversation-adapter.json",
    trust_state: "trusted",
    capabilities: ["read_session"],
    input_kinds: ["directory"],
    created_at: "2026-07-15T00:00:00Z",
    updated_at: "2026-07-15T00:00:00Z",
  },
};

const entries: ConversationAdapterPackageCatalogEntry[] = [
  {
    item: {
      id: "builtin-codex",
      name: "Built-in Codex",
      version: "0.5.1",
      record_kind: "session",
      provider: "built_in",
      adapter_id: "builtin-codex",
      tags: [],
      source: { type: "local_directory", url: "" },
    },
    installed: true,
    update_available: false,
    ahead_of_release: false,
    runtime_ready: true,
    status: "built_in",
    install_source: "registry",
    update_status: { state: "upToDate" },
    installed_adapter: {
      id: "builtin-codex",
      name: "Built-in Codex",
      kind: "external",
      version: "0.5.1",
      enabled: true,
      trust_state: "built_in",
      capabilities: ["read_session"],
      input_kinds: ["directory"],
      created_at: "2026-07-15T00:00:00Z",
      updated_at: "2026-07-15T00:00:00Z",
    },
  },
  {
    item: {
      id: "io.github.util6.codex-session",
      name: "Codex Session Parser",
      version: "1.0.1",
      record_kind: "session",
      provider: "util6",
      adapter_id: "codex",
      tags: [],
      source: { type: "artifact_zip", url: "https://example.test/codex.zip" },
    },
    installed: true,
    update_available: true,
    ahead_of_release: false,
    runtime_ready: true,
    status: "update_available",
    install_source: "registry",
    update_status: { state: "updateAvailable", latest: "1.0.1" },
    display_install_path: "~/conversation-adapters/codex",
    display_manifest_path:
      "~/conversation-adapters/codex/conversation-adapter.json",
    installed_package: {
      package_id: "io.github.util6.codex-session",
      adapter_id: "codex",
      name: "Codex Session Parser",
      version: "1.0.0",
      record_kind: "session",
      install_dir: "/tmp/packages/io.github.util6.codex-session/versions/1.0.0",
      manifest_path: "/tmp/package/conversation-adapter-package.json",
      adapter_manifest_path: "/tmp/package/conversation-adapter.json",
      runtime_protocol: "stdio-ndjson-v1",
      runtime_ready: true,
      origin: "managed_release",
      update_policy: "manual",
      latest_version: "1.0.1",
      runtime_gate_status: "ready",
      installed_content_hash: "content-hash",
      trusted_package_hash: "trusted-hash",
      created_at: "2026-07-15T00:00:00Z",
      updated_at: "2026-07-15T00:00:00Z",
    },
    installed_adapter: {
      id: "codex",
      name: "Codex",
      kind: "external",
      version: "1.0.0",
      enabled: true,
      manifest_path: "/tmp/package/conversation-adapter.json",
      trust_state: "trusted",
      capabilities: ["read_session"],
      input_kinds: ["directory"],
      created_at: "2026-07-15T00:00:00Z",
      updated_at: "2026-07-15T00:00:00Z",
    },
  },
  {
    item: {
      id: "io.github.util6.qwen-session",
      name: "Qwen Web Harvester",
      version: "0.1.0",
      record_kind: "session",
      provider: "util6",
      adapter_id: "qwen",
      tags: [],
      source: { type: "artifact_zip", url: "https://example.test/qwen.zip" },
    },
    installed: false,
    update_available: false,
    ahead_of_release: false,
    runtime_ready: false,
    status: "not_installed",
    install_source: "registry",
    update_status: { state: "upToDate" },
  },
];

const release = {
  catalog_url: "https://example.test/index.json",
  package_id: "io.github.util6.codex-session",
  adapter_id: "codex",
  name: "Codex Session Parser",
  publisher: "util6",
  version: "1.0.1",
  channel: "stable" as const,
  released_at: "2026-07-15T00:00:00Z",
  core_compatibility: ">=0.5.0, <1.0.0",
  artifact_url: "https://example.test/codex.zip",
  artifact_size: 100,
  artifact_sha256: "a".repeat(64),
  changelog_markdown:
    "## 1.0.1\n\n- Improve Codex session parsing compatibility.",
  breaking_change: false,
  runtime_protocol: "stdio-ndjson-v1",
  record_kind: "session" as const,
  package_manifest_file: "conversation-adapter-package.json",
  adapter_manifest_file: "conversation-adapter.json",
  fetched_at: "2026-07-15T00:00:00Z",
};
