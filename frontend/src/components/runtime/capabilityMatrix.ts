/**
 * 「已装运行时与模型」详情面板的协议能力全景模型。
 *
 * 只做纯数据整形：把控制面能力快照投影成三组（会话生命周期 / 工具与多模态 / 交互控制），
 * 每一项同时给出**支持态**与**探活确认态**。未探活必须读作「待探活确认」，绝不能因为
 * 某个布尔字段恰好为 true 就渲染成一枚「已支持」徽章 —— 那正是本单要消灭的假徽章。
 *
 * 这里不读驱动名，也不读任何实例名：一切结论来自 `capabilities` 与
 * `capabilityProbeState` 两个契约字段。
 */
import type { CapabilityProbeState } from "../../types/agentProviders";

/** 单个能力项的支持态。 */
export type CapabilitySupport = "supported" | "unsupported";

/** 单个能力项在面板上的呈现态。 */
export type CapabilityVerdict =
  "supported" | "unsupported" | "unconfirmed" | "needs_revalidation";

export interface CapabilityItem {
  /** 契约字段名，前端门控与测试都以它为准。 */
  readonly key: string;
  readonly label: string;
  readonly support: CapabilitySupport;
  readonly verdict: CapabilityVerdict;
}

export interface CapabilityGroup {
  readonly id: "session_lifecycle" | "tools_multimodal" | "interaction";
  readonly title: string;
  readonly items: readonly CapabilityItem[];
}

/** 三组能力项的单一真值表：字段名 → 中文标签。 */
const SESSION_LIFECYCLE: ReadonlyArray<readonly [string, string]> = [
  ["supports_ephemeral_session", "无痕单次执行"],
  ["supports_native_session_delete", "会话自清理"],
  ["supports_native_resume", "跨轮恢复"],
  ["supports_native_session_list", "会话列举"],
  ["supports_native_fork", "会话分支"],
];

const TOOLS_MULTIMODAL: ReadonlyArray<readonly [string, string]> = [
  ["supports_mcp_tools", "宿主 MCP 挂载"],
  ["supports_image_input", "图片输入"],
  ["supports_audio_input", "音频输入"],
  ["supports_embedded_context", "嵌入上下文"],
];

const INTERACTION: ReadonlyArray<readonly [string, string]> = [
  ["supports_structured_questions", "结构化提问"],
  ["supports_tool_approval", "权限审批"],
  ["supports_plan_mode", "规划模式"],
];

/** 契约字段与「权限审批」聚合项的映射：审批能力是三个审批通道的并集。 */
const PERMISSION_APPROVAL_KEYS = [
  "supports_tool_approval",
  "supports_file_read_approval",
  "supports_file_change_approval",
] as const;

function supports(capabilities: Record<string, boolean>, key: string): boolean {
  if (key === "supports_tool_approval") {
    // 「权限审批」没有单一契约字段，取三个审批通道的并集，避免展示层自造一个会漂移的
    // 冗余字段。
    return PERMISSION_APPROVAL_KEYS.some((channel) => capabilities[channel]);
  }
  return capabilities[key] === true;
}

function verdictFor(
  support: CapabilitySupport,
  probeState: CapabilityProbeState,
): CapabilityVerdict {
  if (probeState === "version_changed_needs_revalidation") {
    return "needs_revalidation";
  }
  if (probeState !== "confirmed") return "unconfirmed";
  return support === "supported" ? "supported" : "unsupported";
}

function group(
  id: CapabilityGroup["id"],
  title: string,
  entries: ReadonlyArray<readonly [string, string]>,
  capabilities: Record<string, boolean>,
  probeState: CapabilityProbeState,
): CapabilityGroup {
  return {
    id,
    title,
    items: entries.map(([key, label]) => {
      const support: CapabilitySupport = supports(capabilities, key)
        ? "supported"
        : "unsupported";
      return { key, label, support, verdict: verdictFor(support, probeState) };
    }),
  };
}

/** 构建三组协议能力全景。 */
export function buildCapabilityMatrix(input: {
  capabilities: Record<string, boolean> | undefined;
  capabilityProbeState: CapabilityProbeState | undefined;
}): CapabilityGroup[] {
  const capabilities = input.capabilities ?? {};
  const probeState = input.capabilityProbeState ?? "unprobed";
  return [
    group(
      "session_lifecycle",
      "会话生命周期",
      SESSION_LIFECYCLE,
      capabilities,
      probeState,
    ),
    group(
      "tools_multimodal",
      "工具与多模态",
      TOOLS_MULTIMODAL,
      capabilities,
      probeState,
    ),
    group("interaction", "交互控制", INTERACTION, capabilities, probeState),
  ];
}

/** 面板顶部的整体确认态文案。 */
export function probeStateLabel(probeState: CapabilityProbeState): string {
  switch (probeState) {
    case "confirmed":
      return "已探活确认";
    case "version_changed_needs_revalidation":
      return "版本已变更 · 待重验";
    default:
      return "待探活确认";
  }
}

/** 单项呈现态的徽章文案。 */
export function verdictLabel(verdict: CapabilityVerdict): string {
  switch (verdict) {
    case "supported":
      return "已支持";
    case "unsupported":
      return "未支持";
    case "needs_revalidation":
      return "待重验";
    default:
      return "待探活确认";
  }
}

/** 单项呈现态对应的徽章色调（全部走设计系统语义 token）。 */
export function verdictTone(
  verdict: CapabilityVerdict,
): "create" | "remove" | "update" | "neutral" {
  switch (verdict) {
    case "supported":
      return "create";
    case "unsupported":
      return "remove";
    case "needs_revalidation":
      return "update";
    default:
      return "neutral";
  }
}

/** 确认态对应的徽章色调。 */
export function probeStateTone(
  probeState: CapabilityProbeState,
): "create" | "update" | "neutral" {
  switch (probeState) {
    case "confirmed":
      return "create";
    case "version_changed_needs_revalidation":
      return "update";
    default:
      return "neutral";
  }
}
