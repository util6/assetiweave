/**
 * 「AI 业务绑定」四槽位契约、存量迁移与纯展示模型（Issue 407）。
 *
 * 这个文件刻意独立于 `settingsSchema.ts`：四槽位契约与迁移规则一旦塞进那份 schema，
 * 棘轮基线（`scripts/frontend-line-limits.baseline.json`）就会立刻失守。
 *
 * 两条铁律与后端一致：
 * 1. **绝不按驱动名分支。** 置灰原因只来自后端给出的 `missingCapabilities` /
 *    `unconfirmed` / `probeState`，前端不推理「Antigravity 不支持」之类的结论。
 * 2. **绝不静默偷换实例。** 绑定失效只会呈现为「绑定需修复」，不会自动落到别的实例。
 */
import type {
  AccountConnectivityStatus,
  CapabilityProbeState,
} from "../../types/agentProviders";

/**
 * 「AI 业务绑定」读模型的共享查询键。
 *
 * 放在这一层而不是 `components/runtime/bindings`，是因为 `app/query/stateDomains` 需要它来
 * 派生失效前缀 —— 域映射表只能依赖下层模块，不能反向依赖业务组件。
 */
export const aiBusinessBindingsKey = ["ai-business-bindings"] as const;

/** 五个核心 AI 业务槽位 id（与 Rust `AiBusinessSlot::as_str` 一致）。 */
export type AiBusinessSlotId =
  | "translation.card"
  | "prompt.optimization"
  | "memory.cognition"
  | "memory.recall"
  | "external.inference";

/** 工作负载分类 id（与 Rust `AiWorkloadClass::as_str` 一致）。 */
export type AiWorkloadClassId =
  "stateless_ephemeral" | "stateful_tool_session" | "specialized_interactive";

/** 绑定失效原因（与 Rust `AiBindingRepairReason` 的 snake_case wire name 一致）。 */
export type AiBindingRepairReason =
  | "unbound"
  | "instance_missing"
  | "instance_disabled"
  | "instance_unavailable"
  | "capability_unconfirmed"
  | "capability_missing";

/** 一个槽位持久化的绑定：具体实例 + 可选模型覆盖。 */
export interface AiBusinessBinding {
  /** 绑定的运行时实例 id；空串表示从未绑定。 */
  providerInstanceId: string;
  /** 模型覆盖；`null` 表示「跟随实例默认模型」。 */
  modelId: string | null;
}

export type AiBusinessBindings = Record<AiBusinessSlotId, AiBusinessBinding>;

export interface AiBusinessSlotMeta {
  id: AiBusinessSlotId;
  label: string;
  description: string;
  workloadClass: AiWorkloadClassId;
  /** 展示分组：无状态一次性任务 / 带工具的有状态会话任务。 */
  group: "stateless" | "stateful";
}

/** 槽位展示顺序与分组（分组名在视图里渲染）。 */
export const AI_BUSINESS_SLOTS: readonly AiBusinessSlotMeta[] = [
  {
    id: "translation.card",
    label: "对话卡片翻译",
    description: "把对话内容卡片翻译为目标语言。",
    workloadClass: "stateless_ephemeral",
    group: "stateless",
  },
  {
    id: "prompt.optimization",
    label: "提示词优化",
    description: "优化提示词；首次拥有独立绑定，可与卡片翻译分别绑定不同模型。",
    workloadClass: "stateless_ephemeral",
    group: "stateless",
  },
  {
    id: "memory.cognition",
    label: "记忆认知提炼",
    description: "统一收口原四项记忆生成槽位的认知提炼。",
    workloadClass: "stateless_ephemeral",
    group: "stateless",
  },
  {
    id: "memory.recall",
    label: "记忆深度召回",
    description: "多轮上下文 + 宿主 MCP 工具的深度召回。",
    workloadClass: "stateful_tool_session",
    group: "stateful",
  },
  {
    id: "external.inference",
    label: "外部工具调用",
    description:
      "供外部工具（如 aiwc ai run 或编辑器插件）直接调用的原子推理槽位。",
    workloadClass: "stateless_ephemeral",
    group: "stateless",
  },
] as const;

export const AI_BUSINESS_SLOT_IDS: readonly AiBusinessSlotId[] =
  AI_BUSINESS_SLOTS.map((slot) => slot.id);

/** 工作负载分类的中文标签。 */
export const WORKLOAD_CLASS_LABELS: Record<AiWorkloadClassId, string> = {
  stateless_ephemeral: "无状态一次性任务",
  stateful_tool_session: "带工具的有状态会话任务",
  specialized_interactive: "专用交互任务",
};

/** 分组标题。 */
export const AI_BUSINESS_GROUP_LABELS: Record<
  AiBusinessSlotMeta["group"],
  { title: string; hint: string }
> = {
  stateless: {
    title: "无状态一次性任务",
    hint: "硬性要求无痕单次执行能力：一次问答，不留会话残留。",
  },
  stateful: {
    title: "带工具的有状态会话任务",
    hint: "硬性要求跨轮会话恢复与宿主 MCP 挂载能力。",
  },
};

/**
 * 能力标签词汇表的**唯一**真值在 `types/agentProviders.ts`，这里只做转发：
 * 详情面板能力全景与本模块的置灰原因必须永远同词，绝不允许各自复制一份。
 */
export {
  CAPABILITY_LABELS,
  capabilityLabel,
  capabilityLabels,
} from "../../types/agentProviders";

/** 一个候选实例的模型选项（已按收藏置顶、隐藏过滤处理）。 */
export interface AiBindingModelOption {
  slug: string;
  name: string;
  isDefault: boolean;
}

/** 紧凑配额摘要：只带最紧的一个窗口，绝不把整个用量源塞进绑定读模型。 */
export interface AiBindingQuotaSummary {
  label: string;
  kind: string;
  usedPercent: number;
  remainingPercent: number;
}

/** 后端为某个槽位投影出的候选实例。 */
export interface AiBindingCandidateView {
  instanceId: string;
  displayName: string;
  /** 引擎品牌；仅用于分组展示，绝不参与任何门控。 */
  driver: string;
  driverLabel: string;
  accountIdentifier: string | null;
  storageLayout: string;
  /** 自由文本订阅标签：纯展示，绝不是封闭枚举，也绝不参与门控。 */
  planLabel: string | null;
  isDefaultForDriver: boolean;
  quotaSummary: AiBindingQuotaSummary | null;
  enabled: boolean;
  available: boolean;
  /** 控制面没有「已断开」的正向证据时为 true。 */
  connected: boolean;
  connectivityStatus?: AccountConnectivityStatus;
  errorCode?: string | null;
  errorMessage?: string | null;
  modelsRetained?: boolean;
  cooldownUntil?: string | null;
  probeState: CapabilityProbeState;
  /** 只有它为 true 时才允许选中（已启用 && 可用 && 连通 && 已探活确认 && 能力满足）。 */
  selectable: boolean;
  /** 该实例不提供的必需能力 id；未探活时为空。 */
  missingCapabilities: string[];
  /** 仅因「尚未探活确认能力」而被拒。 */
  unconfirmed: boolean;
  supportsEphemeralSession: boolean;
  supportsNativeSessionDelete: boolean;
  models: AiBindingModelOption[];
  defaultModel: string | null;
}

/** 净列表按单一阻断原因统计的隐藏计数（后端权威给出）。 */
export interface AiBindingHiddenCandidates {
  total: number;
  disabled: number;
  unavailable: number;
  disconnected: number;
  unconfirmed: number;
  capabilityMissing: number;
}

/** 一个槽位的完整读模型。 */
export interface AiBindingSlotView {
  slot: AiBusinessSlotId;
  workloadClass: AiWorkloadClassId;
  requiredCapabilities: string[];
  providerInstanceId: string | null;
  modelId: string | null;
  repairReason: AiBindingRepairReason | null;
  missingCapabilities: string[];
  message: string | null;
  candidates: AiBindingCandidateView[];
  hiddenCandidates: AiBindingHiddenCandidates;
}

export interface AiBusinessBindingsView {
  slots: AiBindingSlotView[];
}

/** 槽位是否可立即派发。 */
export function slotNeedsRepair(slot: AiBindingSlotView): boolean {
  return slot.repairReason !== null;
}

/**
 * 净列表：**硬过滤**，只返回可被选中的账号。
 *
 * 未探活、未连通、已停用或能力不满足的账号一律不进入下拉 —— 不塞灰项。被过滤掉的账号
 * 由后端给出的 `hiddenCandidates` 在控件下方以一行温和文案说明。
 */
export function selectableCandidates(
  slot: AiBindingSlotView,
): AiBindingCandidateView[] {
  return slot.candidates.filter((candidate) => candidate.selectable);
}

/** 绑定失效原因 → 徽章文案。 */
export function repairReasonLabel(reason: AiBindingRepairReason): string {
  switch (reason) {
    case "unbound":
      return "尚未绑定";
    case "instance_missing":
      return "实例已不存在";
    case "instance_disabled":
      return "实例已停用";
    case "instance_unavailable":
      return "实例不可用";
    case "capability_unconfirmed":
      return "能力待探活确认";
    case "capability_missing":
      return "能力不满足";
  }
}

/** 绑定失效时展示给用户的正文；后端已给出 `message` 时优先用它。 */
export function repairMessage(slot: AiBindingSlotView): string {
  if (slot.message) return slot.message;
  return slot.repairReason ? repairReasonLabel(slot.repairReason) : "";
}

/** 「跟随实例默认模型」在模型下拉里的哨兵值。 */
export const FOLLOW_DEFAULT_MODEL = "";

export function defaultAiBusinessBindings(): AiBusinessBindings {
  return {
    "translation.card": { providerInstanceId: "", modelId: null },
    "prompt.optimization": { providerInstanceId: "", modelId: null },
    "memory.cognition": { providerInstanceId: "", modelId: null },
    "memory.recall": { providerInstanceId: "", modelId: null },
    "external.inference": { providerInstanceId: "", modelId: null },
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function normalizeBoundedText(value: unknown, maxLength: number): string {
  if (typeof value !== "string") return "";
  const normalized = value
    .replace(/[\u0000-\u001f\u007f]/g, " ")
    .split(/\s+/)
    .join(" ")
    .trim();
  return normalized.length <= maxLength ? normalized : "";
}

function normalizeIdentifier(value: unknown): string {
  return normalizeBoundedText(value, 128);
}

function normalizeModel(value: unknown): string | null {
  const normalized = normalizeBoundedText(value, 120);
  return normalized.length > 0 ? normalized : null;
}

/**
 * 把任意存量设置收敛为四个槽位。
 *
 * 规则与后端 `app_settings_canonical::build_ai_business_bindings` 一一对应：
 * - 规范键 `aiBusinessBindings` 里的槽位是权威值，显式留空就保持留空；
 * - 否则按 `agentAssignments` 动作键 → `agentCapabilityAssignments` 服务键 → `aiRuntime.cli`
 *   的顺序回填；`memory.cognition` 的合并优先级为
 *   `memory.generation` > `memory.extraction` > `memory.project` > `memory.global`。
 *
 * 这里**不做**实例存活性判断：迁移进来的旧工具名可能已经不存在，那必须呈现为
 * 「绑定需修复」，绝不能在这里悄悄换成别的实例。
 */
export function normalizeAiBusinessBindings(
  value: unknown,
): AiBusinessBindings {
  const root = isRecord(value) ? value : {};
  const canonical = isRecord(root.aiBusinessBindings)
    ? root.aiBusinessBindings
    : null;
  const assignments = isRecord(root.agentAssignments)
    ? root.agentAssignments
    : null;
  const capabilities = isRecord(root.agentCapabilityAssignments)
    ? root.agentCapabilityAssignments
    : null;
  const agentModels = isRecord(root.agentModels) ? root.agentModels : null;
  const legacyTranslation = isRecord(root.conversationTranslation)
    ? root.conversationTranslation
    : null;
  const runtime = isRecord(root.aiRuntime) ? root.aiRuntime : null;

  const runtimeCli =
    normalizeIdentifier(runtime?.cli) ||
    normalizeIdentifier(legacyTranslation?.cli);
  const runtimeModel =
    normalizeModel(runtime?.model) ?? normalizeModel(legacyTranslation?.model);

  const legacyActions: Record<AiBusinessSlotId, readonly string[]> = {
    "translation.card": ["translation.card"],
    "prompt.optimization": ["prompt.optimization"],
    "memory.cognition": [
      "memory.generation",
      "memory.extraction",
      "memory.project",
      "memory.global",
    ],
    "memory.recall": ["memory.recall"],
    "external.inference": [],
  };
  const legacyServices: Record<AiBusinessSlotId, readonly string[]> = {
    "translation.card": ["cardTranslation"],
    "prompt.optimization": ["promptOptimization"],
    "memory.cognition": [
      "memory.generation",
      "memory.extraction",
      "memory.project",
      "memory.global",
      "memory",
    ],
    "memory.recall": ["memory.recall", "memory"],
    "external.inference": [],
  };

  const bindings = defaultAiBusinessBindings();
  for (const slotId of AI_BUSINESS_SLOT_IDS) {
    const entry =
      canonical && isRecord(canonical[slotId]) ? canonical[slotId] : null;
    if (entry) {
      bindings[slotId] = {
        providerInstanceId: normalizeIdentifier(entry.providerInstanceId),
        modelId: normalizeModel(entry.modelId),
      };
      continue;
    }
    if (slotId === "external.inference") {
      // `external.inference` is opt-in and never inherits legacy or `aiRuntime` defaults.
      bindings[slotId] = { providerInstanceId: "", modelId: null };
      continue;
    }

    const assignment = legacyActions[slotId]
      .map((action) =>
        assignments && isRecord(assignments[action])
          ? assignments[action]
          : null,
      )
      .find((candidate): candidate is Record<string, unknown> =>
        Boolean(candidate),
      );

    const instanceId =
      normalizeIdentifier(assignment?.agentId) ||
      legacyServices[slotId]
        .map((service) =>
          normalizeIdentifier(capabilities ? capabilities[service] : undefined),
        )
        .find((id) => id.length > 0) ||
      runtimeCli;

    const modelId =
      normalizeModel(assignment?.modelId) ??
      normalizeModel(agentModels ? agentModels[instanceId] : undefined) ??
      (instanceId === runtimeCli ? runtimeModel : null);

    bindings[slotId] = { providerInstanceId: instanceId, modelId };
  }
  return bindings;
}

/** 只改一个槽位，其余槽位原样保留。 */
export function withSlotBinding(
  bindings: AiBusinessBindings,
  slotId: AiBusinessSlotId,
  patch: Partial<AiBusinessBinding>,
): AiBusinessBindings {
  return {
    ...bindings,
    [slotId]: { ...bindings[slotId], ...patch },
  };
}

/** 把读模型里的槽位视图按展示顺序排好。 */
export function orderedSlotViews(
  view: AiBusinessBindingsView,
): AiBindingSlotView[] {
  const byId = new Map(view.slots.map((slot) => [slot.slot, slot]));
  return AI_BUSINESS_SLOT_IDS.map((id) => byId.get(id)).filter(
    (slot): slot is AiBindingSlotView => Boolean(slot),
  );
}
