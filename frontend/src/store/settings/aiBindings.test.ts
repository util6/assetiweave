import { describe, expect, it } from "vitest";
import { CAPABILITY_LABELS as SHARED_CAPABILITY_LABELS } from "../../types/agentProviders";
import {
  AI_BUSINESS_SLOT_IDS,
  CAPABILITY_LABELS,
  candidateDisabledReason,
  capabilityLabel,
  defaultAiBusinessBindings,
  normalizeAiBusinessBindings,
  orderedSlotViews,
  repairMessage,
  selectableCandidates,
  slotNeedsRepair,
  withSlotBinding,
  type AiBindingCandidateView,
  type AiBindingSlotView,
} from "./aiBindings";

function candidate(
  overrides: Partial<AiBindingCandidateView> = {},
): AiBindingCandidateView {
  return {
    instanceId: "opencode",
    displayName: "OpenCode",
    driver: "opencode",
    driverLabel: "OpenCode",
    accountIdentifier: "opencode@example.com",
    storageLayout: "auth_overlay",
    planLabel: null,
    isDefaultForDriver: false,
    quotaSummary: null,
    enabled: true,
    available: true,
    connected: true,
    probeState: "confirmed",
    selectable: true,
    missingCapabilities: [],
    unconfirmed: false,
    supportsEphemeralSession: true,
    supportsNativeSessionDelete: true,
    models: [],
    defaultModel: null,
    ...overrides,
  };
}

function slot(overrides: Partial<AiBindingSlotView> = {}): AiBindingSlotView {
  return {
    slot: "translation.card",
    workloadClass: "stateless_ephemeral",
    requiredCapabilities: ["text_generation", "ephemeral_session"],
    providerInstanceId: "opencode",
    modelId: null,
    repairReason: null,
    missingCapabilities: [],
    message: null,
    candidates: [candidate()],
    hiddenCandidates: {
      total: 0,
      disabled: 0,
      unavailable: 0,
      disconnected: 0,
      unconfirmed: 0,
      capabilityMissing: 0,
    },
    ...overrides,
  };
}

describe("aiBindings", () => {
  it("exposes exactly the four core slots in display order", () => {
    expect(AI_BUSINESS_SLOT_IDS).toEqual([
      "translation.card",
      "prompt.optimization",
      "memory.cognition",
      "memory.recall",
    ]);
  });

  it("defaults every slot to unbound instead of guessing an instance", () => {
    expect(defaultAiBusinessBindings()).toEqual({
      "translation.card": { providerInstanceId: "", modelId: null },
      "prompt.optimization": { providerInstanceId: "", modelId: null },
      "memory.cognition": { providerInstanceId: "", modelId: null },
      "memory.recall": { providerInstanceId: "", modelId: null },
    });
  });

  it("treats a canonical slot as authoritative, including an explicit unbind", () => {
    const bindings = normalizeAiBusinessBindings({
      aiBusinessBindings: {
        "translation.card": { providerInstanceId: "", modelId: null },
      },
      agentAssignments: {
        "translation.card": { agentId: "opencode", modelId: "model/a" },
      },
    });

    expect(bindings["translation.card"]).toEqual({
      providerInstanceId: "",
      modelId: null,
    });
  });

  it("merges the four legacy memory-generation actions into memory.cognition", () => {
    const bindings = normalizeAiBusinessBindings({
      agentAssignments: {
        "memory.generation": { agentId: "codex", modelId: "openai/gpt-5" },
        "memory.extraction": { agentId: "gemini", modelId: null },
      },
    });

    // `memory.generation` 是唯一有生产读点的槽位，合并时它优先。
    expect(bindings["memory.cognition"]).toEqual({
      providerInstanceId: "codex",
      modelId: "openai/gpt-5",
    });
  });

  it("falls back to legacy service keys and then to the runtime cli", () => {
    const bindings = normalizeAiBusinessBindings({
      aiRuntime: { cli: "gemini", model: "gemini-2.5-pro" },
      agentCapabilityAssignments: { memory: "codex" },
      agentModels: { codex: "openai/gpt-5-codex" },
    });

    expect(bindings["translation.card"]).toEqual({
      providerInstanceId: "gemini",
      modelId: "gemini-2.5-pro",
    });
    expect(bindings["memory.cognition"]).toEqual({
      providerInstanceId: "codex",
      modelId: "openai/gpt-5-codex",
    });
    expect(bindings["memory.recall"]).toEqual({
      providerInstanceId: "codex",
      modelId: "openai/gpt-5-codex",
    });
  });

  it("never invents an instance when nothing was ever configured", () => {
    expect(normalizeAiBusinessBindings({})).toEqual(
      defaultAiBusinessBindings(),
    );
  });

  it("patches a single slot without touching the others", () => {
    const next = withSlotBinding(defaultAiBusinessBindings(), "memory.recall", {
      providerInstanceId: "codex",
      modelId: "openai/gpt-5",
    });

    expect(next["memory.recall"]).toEqual({
      providerInstanceId: "codex",
      modelId: "openai/gpt-5",
    });
    expect(next["translation.card"]).toEqual({
      providerInstanceId: "",
      modelId: null,
    });
  });

  it("separates 尚未探活确认能力 from 实测不支持", () => {
    expect(
      candidateDisabledReason(
        candidate({
          selectable: false,
          unconfirmed: true,
          missingCapabilities: [],
        }),
      ),
    ).toBe("尚未探活确认能力");

    expect(
      candidateDisabledReason(
        candidate({
          selectable: false,
          missingCapabilities: ["ephemeral_session", "text_generation"],
        }),
      ),
    ).toBe("实测不支持：无痕单次执行、文本生成");
  });

  it("names disabled and unavailable instances without reading a driver name", () => {
    expect(
      candidateDisabledReason(candidate({ selectable: false, enabled: false })),
    ).toBe("实例已停用");
    expect(
      candidateDisabledReason(
        candidate({ selectable: false, available: false }),
      ),
    ).toBe("实例当前不可用（未安装或未就绪）");
    expect(
      candidateDisabledReason(
        candidate({ selectable: false, connected: false }),
      ),
    ).toBe("账号已退出登录或未登录");
    expect(candidateDisabledReason(candidate())).toBeNull();
  });

  it("hard-filters the net list down to selectable accounts only", () => {
    const view = slot({
      candidates: [
        candidate({ instanceId: "opencode" }),
        candidate({ instanceId: "codex", selectable: false, unconfirmed: true }),
        candidate({ instanceId: "claude", selectable: false, connected: false }),
        candidate({ instanceId: "antigravity", selectable: false, enabled: false }),
      ],
      hiddenCandidates: {
        total: 3,
        disabled: 1,
        unavailable: 0,
        disconnected: 1,
        unconfirmed: 1,
        capabilityMissing: 0,
      },
    });

    // 未探活 / 未连通 / 停用账号一律不进下拉 —— 不塞灰项。
    expect(selectableCandidates(view).map((item) => item.instanceId)).toEqual([
      "opencode",
    ]);
    expect(view.hiddenCandidates.total).toBe(3);
  });

  it("reports a slot that needs repair and prefers the backend message", () => {
    const broken = slot({
      repairReason: "capability_missing",
      missingCapabilities: ["ephemeral_session"],
      message: "绑定的运行时实例不满足该业务的必需能力：ephemeral_session",
    });

    expect(slotNeedsRepair(broken)).toBe(true);
    expect(repairMessage(broken)).toContain("不满足该业务的必需能力");
    expect(slotNeedsRepair(slot())).toBe(false);
  });

  it("orders slot views by the declared display order", () => {
    const ordered = orderedSlotViews({
      slots: [
        slot({ slot: "memory.recall" }),
        slot({ slot: "translation.card" }),
      ],
    });

    expect(ordered.map((view) => view.slot)).toEqual([
      "translation.card",
      "memory.recall",
    ]);
  });

  it("labels known capabilities and echoes unknown ids verbatim", () => {
    expect(capabilityLabel("mcp_tools")).toBe("宿主 MCP 挂载");
    expect(capabilityLabel("future_capability")).toBe("future_capability");
  });
});

describe("capability label vocabulary", () => {
  it("is the single shared map, not a private copy that can drift", () => {
    expect(CAPABILITY_LABELS).toBe(SHARED_CAPABILITY_LABELS);
  });
});
