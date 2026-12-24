// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AccountModelManagerPanel } from "./AccountModelManagerPanel";
import type { AccountRow } from "../accountsModel";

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
    onSaveCustomModels?: (models: unknown) => void;
    onSavePreferences?: (preferences: unknown) => void;
    onSetDefaultModel?: (slug: string) => void;
    onVerifyModel?: (model: string) => void;
  } = {},
) {
  return render(
    <AccountModelManagerPanel
      busy={false}
      onProbe={handlers.onProbe ?? vi.fn()}
      onSaveCustomModels={(models) => handlers.onSaveCustomModels?.(models)}
      onSavePreferences={(preferences) =>
        handlers.onSavePreferences?.(preferences)
      }
      onSetDefaultModel={handlers.onSetDefaultModel}
      onVerifyModel={handlers.onVerifyModel}
      row={row}
    />,
  );
}

describe("AccountModelManagerPanel", () => {
  afterEach(() => {
    cleanup();
  });

  it("shows the unprobed empty state with an inline probe button and never exposes stale non-custom models", () => {
    const onProbe = vi.fn();
    renderPanel(
      buildRow({
        capabilities: { probe_state: "unprobed" },
        models: [
          {
            slug: "stale-static-model",
            name: "Stale Static Model",
            is_custom: false,
            is_default: false,
            is_legacy: false,
            supports_text_generation: true,
            option_descriptors: [],
          },
          {
            slug: "user-custom-model",
            name: "User Custom",
            is_custom: true,
            is_default: false,
            is_legacy: false,
            supports_text_generation: true,
            option_descriptors: [],
          },
        ],
        defaultModel: null,
      }),
      { onProbe },
    );

    expect(
      screen.getByText(/尚未探活：未探测账号不预置静态猜测模型/),
    ).toBeTruthy();
    expect(screen.queryByText("stale-static-model")).toBeNull();
    expect(screen.getByText("user-custom-model")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "立即探活" }));
    expect(onProbe).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "刷新模型列表" }));
    expect(onProbe).toHaveBeenCalledTimes(2);
  });

  it("shows stale-cache warning with error code and live truth indicator appropriately", () => {
    const onProbe = vi.fn();
    const { rerender } = renderPanel(
      buildRow({
        modelsRetained: true,
        state: "error",
        available: false,
        authStatus: "unauthenticated",
        errorCode: "auth_required",
        message: "Authentication required",
      }),
      { onProbe },
    );

    expect(
      screen.getByText("[auth_required] Authentication required"),
    ).toBeTruthy();
    expect(screen.getByText("当前列表为历史缓存，非实时模型")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重新刷新" }));
    expect(onProbe).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "刷新模型列表" }));
    expect(onProbe).toHaveBeenCalledTimes(2);

    rerender(
      <AccountModelManagerPanel
        busy={false}
        onProbe={onProbe}
        onSaveCustomModels={vi.fn()}
        onSavePreferences={vi.fn()}
        row={buildRow({ modelsRetained: false })}
      />,
    );
    expect(screen.getByText(/ACP 实时真值 · 上次刷新/)).toBeTruthy();
  });

  it("shows the unprobed empty state instead of a generic error banner when no status snapshot exists", () => {
    renderPanel(
      buildRow({
        available: false,
        state: "warning",
        authStatus: "unknown",
        capabilities: {},
        models: [],
        checkedAt: null,
      }),
    );
    expect(screen.getByText(/尚未探活：未探测账号不预置静态猜测模型/)).toBeTruthy();
    expect(
      screen.queryByText("账号连接异常，请重新刷新确认最新可用模型。"),
    ).toBeNull();
  });

  it("marks the account default model and offers one-click default for the rest", () => {
    const onSetDefaultModel = vi.fn();
    renderPanel(buildRow(), { onSetDefaultModel });

    expect(screen.getByText("当前默认")).toBeTruthy();
    const setDefaultButtons = screen.getAllByRole("button", {
      name: "设为默认",
    });
    expect(setDefaultButtons).toHaveLength(1);
    fireEvent.click(setDefaultButtons[0]!);
    expect(onSetDefaultModel).toHaveBeenCalledWith("gpt-6-mini");
  });

  it("saves favourite / hidden / order drafts and custom supplement models", () => {
    const onSavePreferences = vi.fn();
    const onSaveCustomModels = vi.fn();
    renderPanel(buildRow(), { onSavePreferences, onSaveCustomModels });

    fireEvent.click(screen.getByRole("button", { name: "收藏 gpt-6-mini" }));
    fireEvent.click(screen.getByRole("button", { name: "隐藏 gpt-6-astra" }));
    fireEvent.click(screen.getByRole("button", { name: "保存模型偏好" }));
    expect(onSavePreferences).toHaveBeenCalledWith([
      { slug: "gpt-6-astra", favorite: false, hidden: true },
      { slug: "gpt-6-mini", favorite: true, hidden: false },
    ]);

    fireEvent.click(screen.getByRole("button", { name: "新增模型" }));
    fireEvent.change(screen.getByLabelText("模型 Slug"), {
      target: { value: " gpt-private " },
    });
    fireEvent.change(screen.getByLabelText("显示名称"), {
      target: { value: "私有模型" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存自定义模型" }));
    expect(onSaveCustomModels).toHaveBeenCalledWith([
      { slug: "gpt-private", displayName: "私有模型" },
    ]);
  });

  it("never auto-runs model verification, warns about non-ephemeral drivers and renders the result", () => {
    const onVerifyModel = vi.fn();
    render(
      <AccountModelManagerPanel
        busy={false}
        onProbe={vi.fn()}
        onSaveCustomModels={vi.fn()}
        onSavePreferences={vi.fn()}
        onSetDefaultModel={vi.fn()}
        onVerifyModel={onVerifyModel}
        row={buildRow()}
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

  it("renders persisted model verification records and badges after reload", () => {
    renderPanel(
      buildRow({
        modelVerifications: {
          "gpt-6-astra": {
            verified: true,
            checked_at: "2026-12-22T01:00:00Z",
            elapsed_ms: 310,
            session_deleted: true,
          },
          "gpt-6-mini": {
            verified: false,
            checked_at: "2026-12-22T01:05:00Z",
            elapsed_ms: 190,
            error_code: "model_not_found",
            diagnostic: "model unavailable",
          },
        },
      }),
      { onVerifyModel: vi.fn() },
    );

    expect(screen.getByText("已实测")).toBeTruthy();
    expect(screen.getByText("实测失败")).toBeTruthy();
    expect(screen.getByText("实测通过")).toBeTruthy();
    expect(screen.getByText(/耗时 310 ms/)).toBeTruthy();
    expect(screen.getByText(/上次实测/)).toBeTruthy();
  });
});
