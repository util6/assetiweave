import { describe, expect, it } from "vitest";

import type {
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { buildEngineLedger, engineOriginLabel } from "./engineLedgerModel";

const CLAUDE_STATUS: ProviderStatusSnapshot = {
  instance_id: "claude",
  driver: "claude",
  display_name: "Claude Code",
  enabled: true,
  installed: true,
  available: true,
  state: "ready",
  auth_status: "authenticated",
  version: "1.2.3",
  probed_version: "1.2.3",
  capabilities: {
    supports_native_resume: true,
    probe_state: "confirmed",
  },
  models: [],
  checked_at: "2026-12-11T00:00:00Z",
};

const CLAUDE_WORK_STATUS: ProviderStatusSnapshot = {
  ...CLAUDE_STATUS,
  instance_id: "claude-work",
  display_name: "Claude 工作号",
  enabled: false,
  capabilities: { supports_native_resume: false, probe_state: "unprobed" },
};

const CLAUDE_NATIVE: ProviderInstanceView = {
  instanceId: "claude",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Code",
  enabled: true,
  storageLayout: "native_primary",
};

const CLAUDE_WORK: ProviderInstanceView = {
  instanceId: "claude-work",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude 工作号",
  enabled: false,
  storageLayout: "auth_overlay",
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  binaryPath: "/usr/local/bin/claude",
  version: "1.2.3",
  launchArgs: ["--verbose"],
  updatedAt: "2026-12-11T00:00:00Z",
};

const KIRO_RUNTIME: ProviderRuntimeView = {
  driver: "kiro",
  source: "managed",
  form: "npx",
  version: "3.6.2",
  launchArgs: ["acp"],
  updatedAt: "2026-12-11T00:00:00Z",
};

describe("buildEngineLedger", () => {
  it("emits exactly one row per driver with engine-level facts and enabled account counts", () => {
    const rows = buildEngineLedger({
      statuses: [CLAUDE_STATUS, CLAUDE_WORK_STATUS],
      instances: [CLAUDE_NATIVE, CLAUDE_WORK],
      runtimes: [CLAUDE_RUNTIME, KIRO_RUNTIME],
    });

    expect(rows.map((row) => row.driver).sort()).toEqual(["claude", "kiro"]);

    const claude = rows.find((row) => row.driver === "claude")!;
    expect(claude.accountCount).toBe(2);
    expect(claude.enabledAccountCount).toBe(1);
    expect(claude.binaryPath).toBe("/usr/local/bin/claude");
    expect(claude.launchArgs).toEqual(["--verbose"]);
    expect(claude.version).toBe("1.2.3");
    // 能力真值必须来自本机默认槽位那份已确认快照，绝不做多实例并集。
    expect(claude.probeState).toBe("confirmed");
    expect(claude.capabilities.supports_native_resume).toBe(true);

    const kiro = rows.find((row) => row.driver === "kiro")!;
    expect(kiro.accountCount).toBe(0);
    expect(kiro.enabledAccountCount).toBe(0);
    expect(kiro.probeState).toBe("unprobed");
    expect(kiro.capabilities).toEqual({});
  });

  it("keeps engines that have instances but no runtime ledger row", () => {
    const rows = buildEngineLedger({
      statuses: [],
      instances: [
        {
          instanceId: "opencode",
          driver: "generic_acp",
          runtimeDriver: "opencode",
          displayName: "OpenCode",
          enabled: true,
          storageLayout: "isolated_data",
        },
      ],
      runtimes: [],
    });

    expect(rows).toHaveLength(1);
    expect(rows[0]?.driver).toBe("opencode");
    expect(rows[0]?.source).toBeNull();
    expect(rows[0]?.installed).toBe(false);
    expect(rows[0]?.enabledAccountCount).toBe(1);
  });

  it("derives enabledInstances and defaultInstanceId prioritizing isDefaultForDriver over native_primary", () => {
    const rows = buildEngineLedger({
      statuses: [
        CLAUDE_STATUS,
        {
          ...CLAUDE_STATUS,
          instance_id: "claude-team",
          probed_version: "2.1.0",
          capabilities: {
            supports_native_resume: false,
            supports_ephemeral_session: true,
            probe_state: "confirmed",
          },
        },
      ],
      instances: [
        CLAUDE_NATIVE,
        {
          ...CLAUDE_WORK,
          instanceId: "claude-team",
          displayName: "Team Account",
          enabled: true,
          isDefaultForDriver: true,
        },
        CLAUDE_WORK,
      ],
      runtimes: [CLAUDE_RUNTIME],
    });

    const claude = rows[0]!;
    expect(claude.defaultInstanceId).toBe("claude-team");
    expect(claude.enabledInstances).toEqual([
      { instanceId: "claude-team", label: "Team Account", isDefault: true },
      { instanceId: "claude", label: "Claude Code", isDefault: false },
    ]);
    expect(claude.probedVersion).toBe("2.1.0");
    expect(claude.capabilities.supports_ephemeral_session).toBe(true);
  });
});

describe("engineOriginLabel", () => {
  it("never claims an origin the ledger does not have", () => {
    expect(engineOriginLabel("system_path", "binary_archive")).toBe("系统环境");
    expect(engineOriginLabel("managed", "npx")).toBe("应用受管");
    expect(engineOriginLabel("managed", "custom_command")).toBe("自定义命令");
    expect(engineOriginLabel(null, null)).toBe("未登记运行时");
  });
});
