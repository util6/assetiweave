// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountDetailPanel } from "./AccountDetailPanel";
import type { AccountRow } from "./accountsModel";

function buildRow(overrides: Partial<AccountRow> = {}): AccountRow {
  return {
    instanceId: "codex-work",
    driver: "codex",
    runtimeDriver: "codex",
    brand: "codex",
    displayName: "Codex Work",
    enabled: true,
    installed: true,
    available: true,
    state: "ready",
    authStatus: "authenticated",
    version: "0.174.0",
    runtimeVersion: "0.174.0",
    probedVersion: "0.174.0",
    capabilities: {
      probe_state: "confirmed",
      supports_ephemeral_session: false,
      supports_native_session_delete: false,
    },
    source: "system_path",
    form: "binary_archive",
    models: [
      {
        slug: "gpt-6-astra",
        name: "GPT-6 Astra",
        is_custom: false,
        is_default: false,
        is_legacy: false,
        supports_text_generation: true,
        option_descriptors: [],
      },
      {
        slug: "gpt-6-mini",
        name: "GPT-6 Mini",
        is_custom: false,
        is_default: false,
        is_legacy: false,
        supports_text_generation: true,
        option_descriptors: [],
      },
    ],
    modelsRetained: false,
    checkedAt: "2026-12-13T00:00:00Z",
    message: null,
    errorCode: null,
    managedDir: null,
    binaryPath: "/usr/local/bin/codex",
    launchArgs: [],
    binaryOverridePath: null,
    defaultModel: "gpt-6-astra",
    driverConfig: null,
    envVars: [],
    modelPreferences: [],
    storageLayout: "auth_overlay",
    authMethod: "oauth",
    accountIdentifier: "work@example.com",
    accentColor: null,
    roleNotes: null,
    gatewayTemplateId: null,
    importSource: null,
    region: null,
    isolatedDir: null,
    sharedHomeDir: null,
    planLabel: "Team Plus 2026",
    planLabelSource: "probe",
    isDefaultForDriver: false,
    isNativeSlot: false,
    ...overrides,
  };
}

function renderPanel(
  row: AccountRow,
  handlers: {
    onProbe?: () => void;
    onSaveIdentity?: (input: unknown) => void;
    onSetDefault?: () => void;
    onSetDefaultModel?: (slug: string) => void;
    onVerifyModel?: (model: string) => void;
  } = {},
) {
  return render(
    <AccountDetailPanel
      busy={false}
      onDelete={vi.fn()}
      onProbe={handlers.onProbe ?? vi.fn()}
      onRefreshQuota={vi.fn()}
      onSaveAndProbe={vi.fn()}
      onSaveCustomModels={vi.fn()}
      onSaveEnvVars={vi.fn()}
      onSaveIdentity={(input) => handlers.onSaveIdentity?.(input)}
      onSavePreferences={vi.fn()}
      onSaveRuntimeParams={vi.fn()}
      onSetDefault={handlers.onSetDefault}
      onSetDefaultModel={handlers.onSetDefaultModel}
      onToggleEnabled={vi.fn()}
      onVerifyModel={handlers.onVerifyModel}
      probing={false}
      quotaRefreshing={false}
      row={row}
      usage={null}
    />,
  );
}

describe("AccountDetailPanel & ModelManager", () => {
  afterEach(() => {
    cleanup();
  });

  it("shows planLabel badge, sets driver default account, and preserves untouched planLabel on identity save", () => {
    const onSetDefault = vi.fn();
    const onSaveIdentity = vi.fn();
    renderPanel(buildRow(), { onSetDefault, onSaveIdentity });

    expect(screen.getByText("Team Plus 2026")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "设为默认账号" }));
    expect(onSetDefault).toHaveBeenCalledTimes(1);

    fireEvent.change(screen.getByLabelText("账号显示名"), {
      target: { value: "Codex Renamed" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存账号资产" }));
    expect(onSaveIdentity).toHaveBeenCalledWith({
      instanceId: "codex-work",
      displayName: "Codex Renamed",
      accentColor: "",
      roleNotes: "",
    });
  });

  it("shows default badge when already driver default and submits manual planLabel when edited", () => {
    const onSaveIdentity = vi.fn();
    renderPanel(buildRow({ isDefaultForDriver: true }), { onSaveIdentity });

    expect(screen.getByText("默认账号")).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "设为默认账号" }),
    ).toBeNull();

    fireEvent.change(screen.getByLabelText("订阅标签"), {
      target: { value: "Enterprise Seat" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存账号资产" }));
    expect(onSaveIdentity).toHaveBeenCalledWith(
      expect.objectContaining({
        instanceId: "codex-work",
        planLabel: "Enterprise Seat",
      }),
    );
  });

  it("shows unprobed empty state with inline probe button and triggers one-click default model", () => {
    const onProbe = vi.fn();
    const onSetDefaultModel = vi.fn();

    const { rerender } = renderPanel(
      buildRow({
        capabilities: { probe_state: "unprobed" },
        models: [],
        defaultModel: null,
      }),
      { onProbe, onSetDefaultModel },
    );

    expect(
      screen.getByText(/尚未探活：未探测账号不预置静态猜测模型/),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "立即探活" }));
    expect(onProbe).toHaveBeenCalledTimes(1);

    rerender(
      <AccountDetailPanel
        busy={false}
        onDelete={vi.fn()}
        onProbe={onProbe}
        onRefreshQuota={vi.fn()}
        onSaveAndProbe={vi.fn()}
        onSaveCustomModels={vi.fn()}
        onSaveEnvVars={vi.fn()}
        onSaveIdentity={vi.fn()}
        onSavePreferences={vi.fn()}
        onSaveRuntimeParams={vi.fn()}
        onSetDefaultModel={onSetDefaultModel}
        onToggleEnabled={vi.fn()}
        probing={false}
        quotaRefreshing={false}
        row={buildRow()}
        usage={null}
      />,
    );

    expect(screen.getByText("当前默认")).toBeTruthy();
    const setDefaultBtns = screen.getAllByRole("button", { name: "设为默认" });
    expect(setDefaultBtns).toHaveLength(1);
    fireEvent.click(setDefaultBtns[0]!);
    expect(onSetDefaultModel).toHaveBeenCalledWith("gpt-6-mini");
  });

  it("never auto-runs model verification, shows non-ephemeral warning, and displays verification result", () => {
    const onVerifyModel = vi.fn();
    render(
      <AccountDetailPanel
        busy={false}
        onDelete={vi.fn()}
        onProbe={vi.fn()}
        onRefreshQuota={vi.fn()}
        onSaveAndProbe={vi.fn()}
        onSaveCustomModels={vi.fn()}
        onSaveEnvVars={vi.fn()}
        onSaveIdentity={vi.fn()}
        onSavePreferences={vi.fn()}
        onSaveRuntimeParams={vi.fn()}
        onToggleEnabled={vi.fn()}
        onVerifyModel={onVerifyModel}
        probing={false}
        quotaRefreshing={false}
        row={buildRow()}
        usage={null}
        verificationResult={{
          verified: true,
          instanceId: "codex-work",
          requestedModel: "gpt-6-astra",
          elapsedMs: 420,
          responsePreview: "OK",
          sessionDeleted: true,
          errorCode: null,
          diagnostic: null,
        }}
      />,
    );

    expect(onVerifyModel).not.toHaveBeenCalled();
    expect(
      screen.getByText(/当前驱动不支持临时会话隔离或自动删除历史/),
    ).toBeTruthy();
    expect(screen.getByText("实测通过")).toBeTruthy();
    expect(screen.getByText(/耗时 420 ms/)).toBeTruthy();
    expect(screen.getByText(/响应预览：OK/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "验证模型" }));
    expect(onVerifyModel).toHaveBeenCalledWith("gpt-6-astra");
  });
});
