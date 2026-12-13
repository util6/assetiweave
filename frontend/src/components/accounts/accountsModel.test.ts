import { describe, expect, it } from "vitest";

import type {
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import {
  accountBrandFilters,
  buildAccountRows,
  groupAccountsByBrand,
  storageLayoutLabel,
} from "./accountsModel";

const CLAUDE_STATUS: ProviderStatusSnapshot = {
  instance_id: "claude",
  driver: "claude",
  display_name: "Claude Code",
  enabled: true,
  installed: true,
  available: true,
  state: "ready",
  auth_status: "authenticated",
  account_identifier: "dev@example.com",
  version: "1.2.3",
  capabilities: {},
  models: [],
  checked_at: "2026-12-11T00:00:00Z",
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
  authMethod: "oauth",
  accountIdentifier: "work@example.com",
  accentColor: "#123456",
  roleNotes: "只跑重构，预算走团队池",
};

const OPENCODE_INSTANCE: ProviderInstanceView = {
  instanceId: "opencode",
  driver: "generic_acp",
  runtimeDriver: "opencode",
  displayName: "OpenCode",
  enabled: true,
  storageLayout: "isolated_data",
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  version: "1.2.3",
  launchArgs: [],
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

describe("buildAccountRows", () => {
  it("projects account-asset fields and never invents accounts from runtime-only ledger rows", () => {
    const rows = buildAccountRows({
      statuses: [CLAUDE_STATUS],
      instances: [CLAUDE_NATIVE, CLAUDE_WORK, OPENCODE_INSTANCE],
      runtimes: [CLAUDE_RUNTIME, KIRO_RUNTIME],
    });

    expect(rows.map((row) => row.instanceId).sort()).toEqual([
      "claude",
      "claude-work",
      "opencode",
    ]);

    const work = rows.find((row) => row.instanceId === "claude-work")!;
    expect(work.authMethod).toBe("oauth");
    expect(work.accountIdentifier).toBe("work@example.com");
    expect(work.accentColor).toBe("#123456");
    expect(work.roleNotes).toBe("只跑重构，预算走团队池");
    expect(work.isNativeSlot).toBe(false);
    expect(work.planLabel).toBeNull();
    expect(work.isDefaultForDriver).toBe(false);

    const withPlan = buildAccountRows({
      statuses: [CLAUDE_STATUS],
      instances: [
        {
          ...CLAUDE_NATIVE,
          planLabel: "Team Plus 2026",
          planLabelSource: "probe",
          isDefaultForDriver: true,
        },
      ],
      runtimes: [CLAUDE_RUNTIME],
    });
    expect(withPlan[0]?.planLabel).toBe("Team Plus 2026");
    expect(withPlan[0]?.planLabelSource).toBe("probe");
    expect(withPlan[0]?.isDefaultForDriver).toBe(true);

    const native = rows.find((row) => row.instanceId === "claude")!;
    expect(native.isNativeSlot).toBe(true);
    // 账号标识可从状态快照回填，实例视图没写时不能显示成「空」。
    expect(native.accountIdentifier).toBe("dev@example.com");
  });

  it("folds generic ACP instances onto their named runtime brand", () => {
    const rows = buildAccountRows({
      statuses: [],
      instances: [OPENCODE_INSTANCE],
      runtimes: [],
    });
    expect(rows[0]?.brand).toBe("opencode");
  });
});

describe("groupAccountsByBrand", () => {
  const rows = buildAccountRows({
    statuses: [CLAUDE_STATUS],
    instances: [CLAUDE_WORK, CLAUDE_NATIVE, OPENCODE_INSTANCE],
    runtimes: [CLAUDE_RUNTIME],
  });

  it("pins the native slot first and orders flagship brands ahead of long-tail engines", () => {
    const groups = groupAccountsByBrand(rows, "all");
    expect(groups.map((group) => group.brand)).toEqual([
      "claude",
      "opencode",
    ]);
    expect(groups[0]?.rows.map((row) => row.instanceId)).toEqual([
      "claude",
      "claude-work",
    ]);
    expect(groups[0]?.enabledCount).toBe(1);
  });

  it("narrows to a single engine when a brand filter is active", () => {
    const groups = groupAccountsByBrand(rows, "opencode");
    expect(groups).toHaveLength(1);
    expect(groups[0]?.rows.map((row) => row.instanceId)).toEqual(["opencode"]);
    expect(groupAccountsByBrand(rows, "codex")).toEqual([]);
  });
});

describe("account presentation helpers", () => {
  it("offers 全部 plus the five flagship agents", () => {
    expect(accountBrandFilters().map((item) => item.id)).toEqual([
      "all",
      "codex",
      "claude",
      "antigravity",
      "opencode",
      "codebuddy",
    ]);
  });

  it("labels storage layouts without inventing a fourth policy", () => {
    expect(storageLayoutLabel("native_primary")).toBe("本机默认");
    expect(storageLayoutLabel("auth_overlay")).toBe("凭据隔离");
    expect(storageLayoutLabel("isolated_data")).toBe("数据隔离");
  });
});
