import { describe, expect, it } from "vitest";

import {
  CAPABILITY_LABELS as SHARED_CAPABILITY_LABELS,
  type CapabilityProbeState,
  type ProviderCapabilities,
} from "../../types/agentProviders";
import {
  buildCapabilityMatrix,
  probeStateLabel,
  verdictLabel,
  verdictTone,
} from "./capabilityMatrix";

type Matrix = ReturnType<typeof buildCapabilityMatrix>;

function matrix(
  probeState: CapabilityProbeState,
  capabilities: ProviderCapabilities = {},
): Matrix {
  return buildCapabilityMatrix({ capabilities, probeState });
}

function group(matrixValue: Matrix, id: Matrix[number]["id"]) {
  const found = matrixValue.find((entry) => entry.id === id);
  if (!found) throw new Error(`missing group ${id}`);
  return found;
}

function item(matrixValue: Matrix, key: string) {
  for (const entry of matrixValue) {
    const found = entry.items.find((candidate) => candidate.key === key);
    if (found) return found;
  }
  throw new Error(`missing item ${key}`);
}

describe("buildCapabilityMatrix", () => {
  it("groups every protocol capability into the three documented sections", () => {
    const value = matrix("confirmed");

    expect(value.map((entry) => entry.title)).toEqual([
      "会话生命周期",
      "工具与多模态",
      "交互控制",
    ]);
    expect(
      group(value, "session_lifecycle").items.map((entry) => entry.label),
    ).toEqual([
      "无痕单次执行",
      "会话自清理",
      "跨轮恢复",
      "会话列举",
      "会话分支",
    ]);
    expect(
      group(value, "tools_multimodal").items.map((entry) => entry.label),
    ).toEqual(["宿主 MCP 挂载", "图片输入", "音频输入", "嵌入上下文"]);
    expect(
      group(value, "interaction").items.map((entry) => entry.label),
    ).toEqual(["结构化提问", "权限审批", "规划模式"]);
  });

  it("never renders an unprobed capability as supported", () => {
    const value = matrix("unprobed", {
      supports_ephemeral_session: true,
      supports_mcp_tools: true,
    });

    const ephemeral = item(value, "supports_ephemeral_session");
    expect(ephemeral.support).toBe("supported");
    expect(ephemeral.verdict).toBe("unconfirmed");
    expect(verdictLabel(ephemeral)).toBe("待探活确认");
    expect(verdictTone(ephemeral)).toBe("neutral");
  });

  it("reports a confirmed negative verdict honestly", () => {
    const value = matrix("confirmed", { supports_text_generation: true });

    const ephemeral = item(value, "supports_ephemeral_session");
    expect(ephemeral.verdict).toBe("unsupported");
    expect(verdictLabel(ephemeral)).toBe("未支持");
    expect(verdictTone(ephemeral)).toBe("remove");
  });

  it("reports a confirmed positive verdict as supported", () => {
    const value = matrix("confirmed", {
      supports_ephemeral_session: true,
      supports_native_session_delete: true,
    });

    expect(item(value, "supports_ephemeral_session").verdict).toBe("supported");
    expect(item(value, "supports_native_session_delete").verdict).toBe(
      "supported",
    );
  });

  it("flags protocol items for revalidation when the binary version moved", () => {
    const value = matrix("version_changed_needs_revalidation", {
      supports_ephemeral_session: true,
    });

    for (const entry of value) {
      for (const candidate of entry.items) {
        if (candidate.source === "driver") continue;
        expect(candidate.verdict).toBe("needs_revalidation");
      }
    }
  });

  it("never presents an interaction-control item as probe-confirmed", () => {
    const value = matrix("confirmed", {
      supports_structured_questions: true,
      supports_tool_approval: true,
      supports_plan_mode: true,
    });

    for (const key of [
      "supports_structured_questions",
      "supports_tool_approval",
      "supports_plan_mode",
    ]) {
      const candidate = item(value, key);
      expect(candidate.source).toBe("driver");
      expect(candidate.verdict).toBe("driver_declared");
      expect(verdictTone(candidate)).toBe("neutral");
      expect(verdictLabel(candidate)).not.toBe("已支持");
    }
    expect(verdictLabel(item(value, "supports_plan_mode"))).toBe(
      "驱动声明支持",
    );
  });

  it("marks a driver-declared negative the same way", () => {
    const value = matrix("confirmed", {});
    expect(verdictLabel(item(value, "supports_plan_mode"))).toBe(
      "驱动声明不支持",
    );
  });

  it("treats permission approval as the union of the three approval channels", () => {
    const none = matrix("confirmed", {});
    expect(item(none, "supports_tool_approval").support).toBe("unsupported");

    const fileChange = matrix("confirmed", {
      supports_file_change_approval: true,
    });
    expect(item(fileChange, "supports_tool_approval").support).toBe(
      "supported",
    );
  });

  it("defaults a missing snapshot to unprobed", () => {
    const value = buildCapabilityMatrix({
      capabilities: undefined,
      probeState: undefined,
    });
    for (const entry of value) {
      for (const candidate of entry.items) {
        if (candidate.source === "driver") continue;
        expect(candidate.verdict).toBe("unconfirmed");
      }
    }
  });

  it("falls back to the probe state carried by the capability set", () => {
    const value = buildCapabilityMatrix({
      capabilities: {
        probe_state: "confirmed",
        supports_ephemeral_session: true,
      },
      probeState: undefined,
    });
    expect(item(value, "supports_ephemeral_session").verdict).toBe("supported");
  });
});

describe("probeStateLabel", () => {
  it("names all three confirmation states", () => {
    expect(probeStateLabel("unprobed")).toBe("待探活确认");
    expect(probeStateLabel("confirmed")).toBe("已探活确认");
    expect(probeStateLabel("version_changed_needs_revalidation")).toBe(
      "版本已变更 · 待重验",
    );
  });
});

describe("capability matrix labels", () => {
  it("renders every item label from the single shared capability vocabulary", () => {
    const shared = new Set(Object.values(SHARED_CAPABILITY_LABELS));
    for (const entry of matrix("confirmed")) {
      for (const capability of entry.items) {
        expect(
          shared.has(capability.label),
          `${capability.key} must not carry a private label: ${capability.label}`,
        ).toBe(true);
      }
    }
  });
});
