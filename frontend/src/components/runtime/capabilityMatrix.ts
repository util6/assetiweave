/**
 * 「已装运行时与模型」详情面板的协议能力全景模型。
 *
 * 只做纯数据整形：把控制面能力快照投影成三组（会话生命周期 / 工具与多模态 / 交互控制），
 * 每一项同时给出**支持态**与**确认态**。未探活必须读作「待探活确认」，绝不能因为某个
 * 布尔字段恰好为 true 就渲染成一枚「已支持」徽章 —— 那正是本单要消灭的假徽章。
 *
 * 每一项还带一个 `source`：
 * - `protocol` —— ACP 握手里有 agent 侧宣告位，因此可以被探活确认；
 * - `driver` —— 协议上**没有** agent 侧宣告位（结构化提问与权限审批是客户端侧的
 *   `elicitation/create` / `session/request_permission`，规划模式根本没有字段），只能由
 *   驱动静态声明，**永远无法被探活确认**。这类项必须如实标注，绝不能显示「已探活确认」。
 *
 * 这里不读驱动名，也不读任何实例名：一切结论来自 `capabilities` 与其中的 `probe_state`。
 */
import {
  capabilityLabel,
  type CapabilityProbeState,
  type ProviderCapabilities,
} from "../../types/agentProviders";

/** 单个能力项的支持态。 */
export type CapabilitySupport = "supported" | "unsupported";

/** 结论来源：握手可确认 vs 只能由驱动声明。 */
export type CapabilitySource = "protocol" | "driver";

/** 单个能力项在面板上的呈现态。 */
export type CapabilityVerdict =
  | "supported"
  | "unsupported"
  | "unconfirmed"
  | "needs_revalidation"
  | "driver_declared";

export interface CapabilityItem {
  /** 契约字段名，前端门控与测试都以它为准。 */
  readonly key: string;
  readonly label: string;
  readonly support: CapabilitySupport;
  readonly source: CapabilitySource;
  readonly verdict: CapabilityVerdict;
}

export interface CapabilityGroup {
  readonly id: "session_lifecycle" | "tools_multimodal" | "interaction";
  readonly title: string;
  readonly items: readonly CapabilityItem[];
}

/**
 * 三组能力项的单一真值表：契约字段名 → 能力 id。
 *
 * 中文标签**不**在这里写死，而是统一从 `types/agentProviders` 的共享词汇表取，
 * 保证能力全景与「AI 业务绑定」的置灰原因永远同词。
 */
const SESSION_LIFECYCLE: ReadonlyArray<readonly [string, string]> = [
  ["supports_ephemeral_session", "ephemeral_session"],
  ["supports_native_session_delete", "native_session_delete"],
  ["supports_native_resume", "native_resume"],
  ["supports_native_session_list", "native_session_list"],
  ["supports_native_fork", "native_fork"],
];

const TOOLS_MULTIMODAL: ReadonlyArray<readonly [string, string]> = [
  ["supports_mcp_tools", "mcp_tools"],
  ["supports_image_input", "image_input"],
  ["supports_audio_input", "audio_input"],
  ["supports_embedded_context", "embedded_context"],
];

const INTERACTION: ReadonlyArray<readonly [string, string]> = [
  ["supports_structured_questions", "structured_questions"],
  ["supports_tool_approval", "permission_approval"],
  ["supports_plan_mode", "plan_mode"],
];

/**
 * 协议上没有 agent 侧宣告位、只能由驱动声明的能力项。
 *
 * 结构化提问与权限审批是**客户端**能力（`elicitation/create` /
 * `session/request_permission`），规划模式在 ACP v1 里根本没有对应字段。它们的 true/false
 * 只能说明「这个驱动会不会这样声明」，不能说明「握手确认过」。
 */
const DRIVER_DECLARED_KEYS: ReadonlySet<string> = new Set([
  "supports_structured_questions",
  "supports_tool_approval",
  "supports_plan_mode",
]);

/** 契约字段与「权限审批」聚合项的映射：审批能力是三个审批通道的并集。 */
const PERMISSION_APPROVAL_KEYS = [
  "supports_tool_approval",
  "supports_file_read_approval",
  "supports_file_change_approval",
] as const;

function supports(capabilities: ProviderCapabilities, key: string): boolean {
  if (key === "supports_tool_approval") {
    // 「权限审批」没有单一契约字段，取三个审批通道的并集，避免展示层自造一个会漂移的
    // 冗余字段。
    return PERMISSION_APPROVAL_KEYS.some((channel) => capabilities[channel]);
  }
  // Every key in the truth tables above is a `supports_*` boolean on the contract; the cast
  // keeps the table a plain string list without widening `ProviderCapabilities` itself.
  return capabilities[key as keyof ProviderCapabilities] === true;
}

function sourceOf(key: string): CapabilitySource {
  return DRIVER_DECLARED_KEYS.has(key) ? "driver" : "protocol";
}

function verdictFor(
  support: CapabilitySupport,
  source: CapabilitySource,
  probeState: CapabilityProbeState,
): CapabilityVerdict {
  // A driver-declared item has no protocol declaration to confirm, so it can never read as
  //「已探活确认」— not even after a successful handshake.
  if (source === "driver") return "driver_declared";
  if (
    probeState === "version_changed_needs_revalidation" ||
    probeState === "config_changed_needs_revalidation"
  ) {
    return "needs_revalidation";
  }
  if (probeState !== "confirmed") return "unconfirmed";
  return support === "supported" ? "supported" : "unsupported";
}

function group(
  id: CapabilityGroup["id"],
  title: string,
  entries: ReadonlyArray<readonly [string, string]>,
  capabilities: ProviderCapabilities,
  probeState: CapabilityProbeState,
): CapabilityGroup {
  return {
    id,
    title,
    items: entries.map(([key, capabilityId]) => {
      const support: CapabilitySupport = supports(capabilities, key)
        ? "supported"
        : "unsupported";
      const source = sourceOf(key);
      return {
        key,
        label: capabilityLabel(capabilityId),
        support,
        source,
        verdict: verdictFor(support, source, probeState),
      };
    }),
  };
}

/** 构建三组协议能力全景。 */
export function buildCapabilityMatrix(input: {
  capabilities: ProviderCapabilities | undefined;
  probeState: CapabilityProbeState | undefined;
}): CapabilityGroup[] {
  const capabilities = input.capabilities ?? {};
  const probeState = input.probeState ?? capabilities.probe_state ?? "unprobed";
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
    case "config_changed_needs_revalidation":
      return "配置已变更 · 待重验";
    default:
      return "待探活确认";
  }
}

/** 单项呈现态的徽章文案。 */
export function verdictLabel(item: CapabilityItem): string {
  switch (item.verdict) {
    case "supported":
      return "已支持";
    case "unsupported":
      return "未支持";
    case "needs_revalidation":
      return "待重验";
    case "driver_declared":
      return item.support === "supported" ? "驱动声明支持" : "驱动声明不支持";
    default:
      return "待探活确认";
  }
}

/** 单项呈现态对应的徽章色调（全部走设计系统语义 token）。 */
export function verdictTone(
  item: CapabilityItem,
): "create" | "remove" | "update" | "neutral" {
  switch (item.verdict) {
    case "supported":
      return "create";
    case "unsupported":
      return "remove";
    case "needs_revalidation":
      return "update";
    default:
      // 「待探活确认」与「驱动声明」都不是协议确认过的结论，统一用中性色，绝不与握手
      // 确认的绿/红混淆。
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
    case "config_changed_needs_revalidation":
      return "update";
    default:
      return "neutral";
  }
}
