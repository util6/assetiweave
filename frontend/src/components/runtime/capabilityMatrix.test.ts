import { describe, expect, it } from "vitest";

import {
  buildCapabilityMatrix,
  probeStateLabel,
  verdictLabel,
  verdictTone,
} from "./capabilityMatrix";

function group(
  matrix: ReturnType<typeof buildCapabilityMatrix>,
  id: "session_lifecycle" | "tools_multimodal" | "interaction",
) {
  const found = matrix.find((entry) => entry.id === id);
  if (!found) throw new Error(`missing group ${id}`);
  return found;
}

function item(matrix: ReturnType<typeof buildCapabilityMatrix>, key: string) {
  for (const entry of matrix) {
    const found = entry.items.find((candidate) => candidate.key === key);
    if (found) return found;
  }
  throw new Error(`missing item ${key}`);
}

describe("buildCapabilityMatrix", () => {
  it("groups every protocol capability into the three documented sections", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: {},
      capabilityProbeState: "confirmed",
    });

    expect(matrix.map((entry) => entry.title)).toEqual([
      "会话生命周期",
      "工具与多模态",
      "交互控制",
    ]);
    expect(
      group(matrix, "session_lifecycle").items.map((entry) => entry.label),
    ).toEqual([
      "无痕单次执行",
      "会话自清理",
      "跨轮恢复",
      "会话列举",
      "会话分支",
    ]);
    expect(
      group(matrix, "tools_multimodal").items.map((entry) => entry.label),
    ).toEqual(["宿主 MCP 挂载", "图片输入", "音频输入", "嵌入上下文"]);
    expect(
      group(matrix, "interaction").items.map((entry) => entry.label),
    ).toEqual(["结构化提问", "权限审批", "规划模式"]);
  });

  it("never renders an unprobed capability as supported", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: {
        supports_ephemeral_session: true,
        supports_mcp_tools: true,
      },
      capabilityProbeState: "unprobed",
    });

    const ephemeral = item(matrix, "supports_ephemeral_session");
    expect(ephemeral.support).toBe("supported");
    expect(ephemeral.verdict).toBe("unconfirmed");
    expect(verdictLabel(ephemeral.verdict)).toBe("待探活确认");
    expect(verdictTone(ephemeral.verdict)).toBe("neutral");
  });

  it("reports a confirmed negative verdict honestly", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: { supports_text_generation: true },
      capabilityProbeState: "confirmed",
    });

    const ephemeral = item(matrix, "supports_ephemeral_session");
    expect(ephemeral.verdict).toBe("unsupported");
    expect(verdictLabel(ephemeral.verdict)).toBe("未支持");
    expect(verdictTone(ephemeral.verdict)).toBe("remove");
  });

  it("reports a confirmed positive verdict as supported", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: {
        supports_ephemeral_session: true,
        supports_native_session_delete: true,
      },
      capabilityProbeState: "confirmed",
    });

    expect(item(matrix, "supports_ephemeral_session").verdict).toBe(
      "supported",
    );
    expect(item(matrix, "supports_native_session_delete").verdict).toBe(
      "supported",
    );
  });

  it("flags every item for revalidation when the binary version moved", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: { supports_ephemeral_session: true },
      capabilityProbeState: "version_changed_needs_revalidation",
    });

    for (const entry of matrix) {
      for (const candidate of entry.items) {
        expect(candidate.verdict).toBe("needs_revalidation");
      }
    }
    expect(verdictLabel("needs_revalidation")).toBe("待重验");
  });

  it("treats permission approval as the union of the three approval channels", () => {
    const none = buildCapabilityMatrix({
      capabilities: {},
      capabilityProbeState: "confirmed",
    });
    expect(item(none, "supports_tool_approval").verdict).toBe("unsupported");

    const fileChange = buildCapabilityMatrix({
      capabilities: { supports_file_change_approval: true },
      capabilityProbeState: "confirmed",
    });
    expect(item(fileChange, "supports_tool_approval").verdict).toBe(
      "supported",
    );
  });

  it("defaults a missing snapshot to unprobed", () => {
    const matrix = buildCapabilityMatrix({
      capabilities: undefined,
      capabilityProbeState: undefined,
    });
    for (const entry of matrix) {
      for (const candidate of entry.items) {
        expect(candidate.verdict).toBe("unconfirmed");
      }
    }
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
