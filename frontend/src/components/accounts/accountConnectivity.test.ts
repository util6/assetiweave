import { describe, expect, it } from "vitest";

import type { ProviderModelDescriptor } from "../../types/agentProviders";
import type { AccountRow } from "./accountsModel";
import {
  resolveAccountConnectivity,
  summarizeGroupConnectivity,
  visibleModelsForAccount,
} from "./accountConnectivity";

const LIVE_MODEL: ProviderModelDescriptor = {
  slug: "live-model-1",
  name: "Live Model 1",
  is_custom: false,
  is_default: false,
  is_legacy: false,
  supports_text_generation: true,
  option_descriptors: [],
};

const CUSTOM_MODEL: ProviderModelDescriptor = {
  slug: "my-custom-model",
  name: "My Custom Model",
  is_custom: true,
  is_default: false,
  is_legacy: false,
  supports_text_generation: true,
  option_descriptors: [],
};

function buildRow(overrides: Partial<AccountRow> = {}): AccountRow {
  return {
    instanceId: "acc-1",
    driver: "generic_acp",
    runtimeDriver: "codebuddy",
    brand: "codebuddy",
    displayName: "Test Account",
    enabled: true,
    installed: true,
    available: true,
    state: "ready",
    authStatus: "authenticated",
    version: "1.0.0",
    runtimeVersion: "1.0.0",
    probedVersion: "1.0.0",
    capabilities: { probe_state: "confirmed" },
    source: "system_path",
    form: "binary_archive",
    models: [LIVE_MODEL, CUSTOM_MODEL],
    modelsRetained: false,
    checkedAt: "2026-12-21T00:00:00Z",
    message: null,
    errorCode: null,
    managedDir: null,
    binaryPath: "/opt/homebrew/bin/codebuddy",
    launchArgs: ["--acp"],
    binaryOverridePath: null,
    defaultModel: null,
    driverConfig: null,
    envVars: [],
    modelPreferences: [],
    storageLayout: "native_primary",
    authMethod: "oauth",
    accountIdentifier: "dev@example.com",
    accentColor: null,
    roleNotes: null,
    gatewayTemplateId: null,
    importSource: null,
    region: null,
    isolatedDir: null,
    sharedHomeDir: null,
    planLabel: null,
    planLabelSource: null,
    isDefaultForDriver: false,
    isNativeSlot: true,
    ...overrides,
  };
}

describe("resolveAccountConnectivity", () => {
  it("reports disabled first when the account is turned off", () => {
    const result = resolveAccountConnectivity(
      buildRow({
        enabled: false,
        authStatus: "unauthenticated",
        errorCode: "auth_required",
      }),
    );
    expect(result.status).toBe("disabled");
    expect(result.tone).toBe("neutral");
    expect(result.label).toBe("已停用");
  });

  it("reports auth_required when unauthenticated or errorCode is auth_required", () => {
    const byAuth = resolveAccountConnectivity(
      buildRow({
        authStatus: "unauthenticated",
        message: "Authentication required",
      }),
    );
    expect(byAuth.status).toBe("auth_required");
    expect(byAuth.tone).toBe("remove");
    expect(byAuth.label).toBe("凭证失效");
    expect(byAuth.detail).toBe("Authentication required");

    const byCode = resolveAccountConnectivity(
      buildRow({
        authStatus: "unknown",
        errorCode: "auth_required",
        message: "login expired",
      }),
    );
    expect(byCode.status).toBe("auth_required");
    expect(byCode.detail).toBe("[auth_required] login expired");
  });

  it("reports error when state is error or a non-auth errorCode is present", () => {
    const result = resolveAccountConnectivity(
      buildRow({
        available: false,
        state: "error",
        errorCode: "spawn_failed",
        message: "binary missing",
        modelsRetained: true,
      }),
    );
    expect(result.status).toBe("error");
    expect(result.tone).toBe("remove");
    expect(result.label).toBe("连接失败");
    expect(result.isStaleModelsCache).toBe(true);
    expect(result.detail).toBe("[spawn_failed] binary missing");
  });

  it("reports connected only when enabled, available, ready, confirmed, authenticated and error-free", () => {
    const connected = resolveAccountConnectivity(buildRow());
    expect(connected.status).toBe("connected");
    expect(connected.tone).toBe("create");
    expect(connected.label).toBe("已连通");
    expect(connected.discoveredModelCount).toBe(1);
    expect(connected.discoveredModels.map((m) => m.slug)).toEqual([
      "live-model-1",
    ]);
  });

  it("downgrades unprobed, warning and version_changed_needs_revalidation to unverified and hides unprobed non-custom models", () => {
    const unprobed = resolveAccountConnectivity(
      buildRow({
        capabilities: { probe_state: "unprobed" },
        models: [LIVE_MODEL, CUSTOM_MODEL],
      }),
    );
    expect(unprobed.status).toBe("unverified");
    expect(unprobed.tone).toBe("update");
    expect(unprobed.label).toBe("待探活");
    expect(unprobed.discoveredModels).toEqual([]);
    expect(unprobed.discoveredModelCount).toBe(0);

    expect(
      visibleModelsForAccount(
        buildRow({
          capabilities: { probe_state: "unprobed" },
          models: [LIVE_MODEL, CUSTOM_MODEL],
        }),
      ).map((m) => m.slug),
    ).toEqual(["my-custom-model"]);

    const reval = resolveAccountConnectivity(
      buildRow({
        capabilities: { probe_state: "version_changed_needs_revalidation" },
      }),
    );
    expect(reval.status).toBe("unverified");

    const warning = resolveAccountConnectivity(buildRow({ state: "warning" }));
    expect(warning.status).toBe("unverified");
  });
});

describe("summarizeGroupConnectivity", () => {
  it("counts connected, issues (auth_required/error), unverified and enabled accounts", () => {
    const summary = summarizeGroupConnectivity([
      buildRow({ instanceId: "ok" }),
      buildRow({ instanceId: "auth", authStatus: "unauthenticated" }),
      buildRow({
        instanceId: "err",
        state: "error",
        errorCode: "timeout",
      }),
      buildRow({
        instanceId: "unprobed",
        capabilities: { probe_state: "unprobed" },
      }),
      buildRow({ instanceId: "off", enabled: false }),
    ]);
    expect(summary).toEqual({
      connectedCount: 1,
      issueCount: 2,
      unverifiedCount: 1,
      enabledCount: 4,
      totalCount: 5,
    });
  });
});
