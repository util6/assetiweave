import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type {
  CapabilityProbeState,
  ProviderCapabilities,
} from "../../../../types/agentProviders";
import { RuntimeCapabilityMatrix } from "./RuntimeCapabilityMatrix";

function render(props: {
  capabilities?: ProviderCapabilities;
  probeState: CapabilityProbeState;
  probedVersion?: string | null;
}): string {
  return renderToStaticMarkup(
    <RuntimeCapabilityMatrix
      capabilities={props.capabilities}
      probeState={props.probeState}
      probedVersion={props.probedVersion ?? null}
    />,
  );
}

describe("RuntimeCapabilityMatrix", () => {
  it("renders the three capability groups", () => {
    const html = render({ probeState: "confirmed" });

    expect(html).toContain("会话生命周期");
    expect(html).toContain("工具与多模态");
    expect(html).toContain("交互控制");
    expect(html).toContain("无痕单次执行");
    expect(html).toContain("宿主 MCP 挂载");
    expect(html).toContain("结构化提问");
  });

  it("never renders a supported badge for an unprobed runtime", () => {
    const html = render({
      capabilities: { supports_ephemeral_session: true },
      probeState: "unprobed",
    });

    expect(html).toContain("待探活确认");
    expect(html).not.toContain("已支持");
    expect(html).toContain("先做一次主动探活");
  });

  it("shows a confirmed negative verdict honestly", () => {
    const html = render({
      capabilities: { supports_text_generation: true },
      probeState: "confirmed",
      probedVersion: "1.5.25",
    });

    expect(html).toContain("已探活确认");
    expect(html).toContain("v1.5.25");
    expect(html).toContain("未支持");
  });

  it("shows a confirmed positive verdict as supported", () => {
    const html = render({
      capabilities: {
        supports_ephemeral_session: true,
        supports_native_session_delete: true,
      },
      probeState: "confirmed",
    });

    expect(html).toContain("已支持");
  });

  it("warns that a version change invalidates the cached verdicts", () => {
    const html = render({
      capabilities: { supports_ephemeral_session: true },
      probeState: "version_changed_needs_revalidation",
    });

    expect(html).toContain("版本已变更");
    expect(html).toContain("待重验");
  });

  it("never labels an interaction-control item as probe-confirmed", () => {
    const html = render({
      capabilities: {
        supports_structured_questions: true,
        supports_tool_approval: true,
        supports_plan_mode: true,
      },
      probeState: "confirmed",
    });

    expect(html).toContain("驱动声明支持");
    expect(html).not.toContain("驱动声明不支持");
  });
});
