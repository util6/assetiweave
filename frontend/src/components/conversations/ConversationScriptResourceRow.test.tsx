/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { ConversationAdapterPackageCatalogEntry } from "../../services/conversations";
import { ConversationScriptResourceRow } from "./ConversationScriptResourceRow";

function makeEntry(
  overrides: Partial<ConversationAdapterPackageCatalogEntry> = {},
): ConversationAdapterPackageCatalogEntry {
  return {
    item: {
      id: "io.example.pkg",
      name: "Example Parser",
      version: "1.2.0",
      record_kind: "session",
      provider: "local_directory",
      adapter_id: "example",
      tags: [],
      manifest_file: "conversation-adapter.json",
      source: { type: "local_directory", url: "/tmp/example" },
    },
    installed: true,
    update_available: false,
    ahead_of_release: false,
    runtime_ready: true,
    status: "installed",
    install_source: "developer",
    update_status: { state: "upToDate" },
    display_manifest_path: "~/.assetiweave/example/conversation-adapter.json",
    installed_package: {
      package_id: "io.example.pkg",
      adapter_id: "example",
      name: "Example Parser",
      version: "1.1.0",
      record_kind: "session",
      install_dir: "/tmp/example/versions/1.1.0",
      manifest_path: "/tmp/example/conversation-adapter-package.json",
      adapter_manifest_path: "/tmp/example/conversation-adapter.json",
      runtime_protocol: "stdio-ndjson-v1",
      runtime_ready: true,
      origin: "local_directory",
      update_policy: "manual",
      latest_version: null,
      runtime_gate_status: "ready",
      installed_content_hash: "content-hash",
      trusted_package_hash: "trusted-hash",
      created_at: "2026-07-15T00:00:00Z",
      updated_at: "2026-07-15T00:00:00Z",
    },
    ...overrides,
  };
}

function renderRow(
  entry: ConversationAdapterPackageCatalogEntry,
  handlers: {
    onInstall?: () => void;
    onInspect?: () => void;
    onLifecycle?: () => void;
  } = {},
) {
  return render(
    <I18nProvider>
      <ConversationScriptResourceRow
        changeDisabled={false}
        disabled={false}
        entry={entry}
        onInstall={handlers.onInstall ?? vi.fn()}
        onInspect={handlers.onInspect ?? vi.fn()}
        onLifecycle={handlers.onLifecycle ?? vi.fn()}
      />
    </I18nProvider>,
  );
}

describe("ConversationScriptResourceRow", () => {
  afterEach(() => {
    cleanup();
  });

  it("renders an update action for a local directory package with a pending candidate", () => {
    const onInstall = vi.fn();
    renderRow(
      makeEntry({
        update_available: true,
        status: "update_available",
        update_status: { state: "updateAvailable", latest: "1.3.0" },
      }),
      { onInstall },
    );

    fireEvent.click(screen.getByRole("button", { name: "Update to v1.3.0" }));
    expect(onInstall).toHaveBeenCalledTimes(1);
    expect(
      screen.getByText("~/.assetiweave/example/conversation-adapter.json"),
    ).toBeTruthy();
  });

  it("renders a repair action for a non-managed package in a broken state", () => {
    renderRow(makeEntry({ status: "hash_mismatch" }));

    expect(screen.getByRole("button", { name: "Repair" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Uninstall" })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Manage / delete" }),
    ).toBeNull();
  });

  it("offers register for a disabled built-in runtime without lifecycle actions", () => {
    renderRow(
      makeEntry({
        status: "uninstalled",
        runtime_ready: false,
        installed_package: null,
        installed_adapter: {
          id: "example",
          name: "Built-in Example",
          kind: "external",
          version: "1.0.0",
          enabled: false,
          trust_state: "built_in",
          capabilities: [],
          input_kinds: [],
          created_at: "2026-07-15T00:00:00Z",
          updated_at: "2026-07-15T00:00:00Z",
        },
      }),
    );

    expect(screen.getByRole("button", { name: "Register" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Uninstall" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("renders no primary action for an up-to-date external package", () => {
    renderRow(makeEntry());

    expect(screen.getByRole("button", { name: "Details" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Repair" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Register" })).toBeNull();
  });

  it("renders enable/disable switch for any installed entry even without installed_adapter", () => {
    const onToggleEnabled = vi.fn();
    render(
      <I18nProvider>
        <ConversationScriptResourceRow
          changeDisabled={false}
          disabled={false}
          enabled={false}
          entry={makeEntry({
            installed: true,
            installed_adapter: null,
            status: "manifest_invalid",
          })}
          onInstall={vi.fn()}
          onInspect={vi.fn()}
          onLifecycle={vi.fn()}
          onToggleEnabled={onToggleEnabled}
        />
      </I18nProvider>,
    );

    const toggle = screen.getByRole("switch", { name: /Example Parser/ });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText("Disabled")).toBeTruthy();
    fireEvent.click(toggle);
    expect(onToggleEnabled).toHaveBeenCalledWith(true);
  });
});

const installSources = ["registry", "developer", "custom"] as const;

describe("ConversationScriptResourceRow four-state update status", () => {
  afterEach(() => {
    cleanup();
  });

  it.each(installSources)(
    "shows already-latest for an installed %s package with no update",
    (installSource) => {
      renderRow(
        makeEntry({
          install_source: installSource,
          status: "installed",
          update_status: { state: "upToDate" },
        }),
      );

      const expectedLabel =
        installSource === "developer"
          ? "Developer up to date"
          : "Already latest";
      expect(screen.getByText(expectedLabel)).toBeTruthy();
      expect(screen.queryByRole("button", { name: /^Update/ })).toBeNull();
      expect(screen.getByRole("button", { name: "Details" })).toBeTruthy();
    },
  );

  it.each(installSources)(
    "shows the target version on the primary action for an %s package with a newer release",
    (installSource) => {
      renderRow(
        makeEntry({
          install_source: installSource,
          // 遗留状态停在 installed、但四态判定已可更新：徽章与主操作都要出现。
          status: "installed",
          update_available: true,
          update_status: { state: "updateAvailable", latest: "1.3.0" },
        }),
      );

      expect(screen.getByText("Update available")).toBeTruthy();
      expect(
        screen.getByRole("button", { name: "Update to v1.3.0" }),
      ).toBeTruthy();
    },
  );

  it("does not stack a second update pill when the legacy status already reports update_available", () => {
    renderRow(
      makeEntry({
        status: "update_available",
        update_available: true,
        update_status: { state: "updateAvailable", latest: "1.3.0" },
      }),
    );

    expect(screen.queryByText("Update available")).toBeNull();
    expect(screen.getByText("Update")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Update to v1.3.0" }),
    ).toBeTruthy();
  });

  it.each(installSources)(
    "shows a local-ahead note and no update action for an %s package ahead of remote",
    (installSource) => {
      renderRow(
        makeEntry({
          install_source: installSource,
          status: "ahead_of_release",
          ahead_of_release: true,
          update_status: { state: "aheadOfRemote", local: "2.0.0" },
        }),
      );

      expect(
        screen.getByText("Ahead of remote (local v2.0.0 > remote v1.2.0)"),
      ).toBeTruthy();
      expect(screen.queryByRole("button", { name: /^Update/ })).toBeNull();
    },
  );

  it("shows the catalog cache time and keeps installed versions browsable when offline", () => {
    renderRow(
      makeEntry({
        install_source: "registry",
        status: "installed",
        update_status: { state: "offline", cachedAt: "2026-12-01T12:00:00Z" },
      }),
    );

    expect(
      screen.getByText(
        /^Offline \(catalog cached at \d{4}-\d{2}-\d{2} \d{2}:\d{2}\)$/,
      ),
    ).toBeTruthy();
    expect(
      screen.getByText("Installed versions can still be browsed and switched."),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Details" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Uninstall" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Update/ })).toBeNull();
  });

  it("keeps a plain update action for a pending developer workspace change", () => {
    renderRow(
      makeEntry({
        install_source: "developer",
        status: "update_available",
        update_available: true,
        update_status: { state: "upToDate" },
      }),
    );

    expect(screen.getByRole("button", { name: "Update" })).toBeTruthy();
    expect(screen.queryByText("Already latest")).toBeNull();
  });

  it("does not claim already-latest for a package that is not installed", () => {
    renderRow(
      makeEntry({
        installed: false,
        installed_package: null,
        installed_adapter: null,
        status: "not_installed",
        install_source: "registry",
        update_status: { state: "upToDate" },
      }),
    );

    expect(screen.queryByText("Already latest")).toBeNull();
    expect(screen.getByRole("button", { name: "Register" })).toBeTruthy();
  });
});
