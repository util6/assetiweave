/**
 * 「已装运行时与模型」视图的纯数据整形（Issue 379）。
 *
 * 三个读源来自同一控制面但语义不同：
 * - `statuses`：缓存快照，回答「装没装 / 能不能用 / 连得上吗 / 有哪些模型」
 * - `runtimes`：运行时台账，回答「这份二进制/包从哪来、归谁管」
 * - `instances`：实例视图，回答「有哪些可管理的实例（含未探测过的）」
 *
 * 本模块只做合并与派生，不发起任何 I/O，因此可以直接单测。
 */
import type {
  AcpMarketUpdateStatus,
  ProviderHealthState,
  ProviderInstanceView,
  ProviderModelPreference,
  ProviderRuntimeForm,
  ProviderRuntimeRow,
  ProviderRuntimeSource,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";

/** 内置主力驱动的展示顺序（颜色与图标全部走主题 token，不写死 Hex）。 */
const DRIVER_BRAND_ORDER = [
  "claude",
  "codex",
  "antigravity",
  "opencode",
] as const;

const DRIVER_LABELS: Record<string, { zh: string; en: string }> = {
  claude: { zh: "Claude Code", en: "Claude Code" },
  codex: { zh: "Codex", en: "Codex" },
  antigravity: { zh: "Antigravity", en: "Antigravity" },
  opencode: { zh: "OpenCode", en: "OpenCode" },
  generic_acp: { zh: "通用 ACP", en: "Generic ACP" },
};

/**
 * 展示用驱动标识。
 *
 * 本机预置的 OpenCode 由通用 ACP 驱动承载（实例 driver 是 `generic_acp`，台账 driver 是
 * `opencode`）。列表与图标要看到的是「OpenCode」这一张卡，而不是第二种「通用 ACP」，
 * 所以当实例是通用 ACP 且台账已有具名驱动时，用台账驱动做展示键。
 */
export function resolveDisplayDriver(input: {
  driver: string;
  runtimeDriver?: string | null;
}): string {
  const { driver, runtimeDriver } = input;
  if (driver === "generic_acp" && runtimeDriver) return runtimeDriver;
  return driver;
}

export function driverLabel(driver: string): string {
  return DRIVER_LABELS[driver]?.zh ?? driver;
}

export function isFirstPartyDriver(driver: string): boolean {
  return (DRIVER_BRAND_ORDER as readonly string[]).includes(driver);
}

/**
 * 解析运行时在统一图标中心中的规范品牌键：
 * 优先使用展示驱动（非 `generic_acp`），再回落台账驱动或实例 ID，
 * 让已装通用 ACP 实例与长尾自定义 ACP 实例都能命中对应矢量或自定义图标。
 */
export function resolveRuntimeBrandKey(row: {
  driver: string;
  runtimeDriver?: string | null;
  instanceId?: string | null;
}): string {
  if (row.driver && row.driver !== "generic_acp") {
    return row.driver;
  }
  if (row.runtimeDriver && row.runtimeDriver !== "generic_acp") {
    return row.runtimeDriver;
  }
  return row.instanceId?.trim() || row.driver;
}

export function runtimeOriginLabel(
  source: ProviderRuntimeSource | null,
  form: ProviderRuntimeForm | null,
): string | null {
  if (form === "custom_command") {
    return "自定义命令";
  }
  switch (source) {
    case "system_path":
      return "系统环境";
    case "managed":
      return "应用受管";
    default:
      return null;
  }
}

export function runtimeFormLabel(form: ProviderRuntimeForm): string {
  switch (form) {
    case "binary_archive":
      return "二进制包";
    case "npx":
      return "npx";
    case "uvx":
      return "uvx";
    case "custom_command":
      return "自定义命令";
    default:
      return form;
  }
}

export function healthLabel(state: ProviderHealthState): string {
  switch (state) {
    case "ready":
      return "连接正常";
    case "warning":
      return "连接异常";
    case "error":
      return "不可用";
    case "disabled":
      return "已停用";
    default:
      return state;
  }
}

export type HealthTone = "create" | "update" | "remove" | "neutral";

export function healthTone(state: ProviderHealthState): HealthTone {
  switch (state) {
    case "ready":
      return "create";
    case "warning":
      return "update";
    case "error":
      return "remove";
    default:
      return "neutral";
  }
}

/**
 * 四态更新徽章（Issue 379 验收要求）。
 *
 * 控制面本身不比对远端注册表（那是「ACP 市场」视图的职责），所以这里比较的是
 * **实例版本** 与 **运行时台账版本**：两者代表「当前声明」与「盘上实际」，
 * 其差异正是受管升级要解决的状态。
 */
export type UpdateBadge =
  | { kind: "up_to_date"; version: string | null }
  | { kind: "update_available"; version: string | null }
  | { kind: "local_ahead"; version: string | null }
  | { kind: "offline_cache"; version: string | null };

function parseSemver(value: string | null | undefined): number[] | null {
  if (!value) return null;
  const match = /^v?(\d+)\.(\d+)\.(\d+)/.exec(value.trim());
  if (!match) return null;
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function compareVersions(left: string, right: string): number {
  const a = parseSemver(left);
  const b = parseSemver(right);
  if (!a || !b) return 0;
  for (let index = 0; index < 3; index += 1) {
    if (a[index] !== b[index]) return a[index] < b[index] ? -1 : 1;
  }
  return 0;
}

export function resolveUpdateBadge(
  row: {
    enabled: boolean;
    installed: boolean;
    version: string | null;
    runtimeVersion: string | null;
  },
  marketUpdate?: AcpMarketUpdateStatus | null,
): UpdateBadge {
  if (marketUpdate) {
    switch (marketUpdate.state) {
      case "upToDate":
        return {
          kind: "up_to_date",
          version: row.runtimeVersion ?? row.version,
        };
      case "updateAvailable":
        return { kind: "update_available", version: marketUpdate.latest };
      case "aheadOfRemote":
        return { kind: "local_ahead", version: marketUpdate.local };
      case "offline":
        return {
          kind: "offline_cache",
          version: row.runtimeVersion ?? row.version,
        };
    }
  }
  if (!row.installed) {
    return { kind: "offline_cache", version: null };
  }
  if (!row.version || !row.runtimeVersion) {
    return { kind: "offline_cache", version: row.version };
  }
  const ordering = compareVersions(row.version, row.runtimeVersion);
  if (ordering < 0) {
    return { kind: "update_available", version: row.runtimeVersion };
  }
  if (ordering > 0) {
    return { kind: "local_ahead", version: row.version };
  }
  return { kind: "up_to_date", version: row.version };
}

export function updateBadgeLabel(badge: UpdateBadge): string {
  switch (badge.kind) {
    case "up_to_date":
      return "已是最新";
    case "update_available":
      return "有可用更新";
    case "local_ahead":
      return "本地版本领先";
    default:
      return "离线缓存态";
  }
}

export function updateBadgeTone(badge: UpdateBadge): HealthTone {
  switch (badge.kind) {
    case "up_to_date":
      return "create";
    case "update_available":
      return "update";
    case "local_ahead":
      return "neutral";
    default:
      return "neutral";
  }
}

/** 能力徽章只挑选「用户能感知」的少数几项，避免详情面板变成开关清单。 */
export function capabilityBadges(
  capabilities: Record<string, boolean> | undefined,
): string[] {
  if (!capabilities) return [];
  const mapping: Array<[string, string]> = [
    ["supports_streaming", "流式输出"],
    ["supports_reasoning_stream", "推理流"],
    ["supports_native_resume", "原生续聊"],
    ["supports_tool_approval", "工具审批"],
    ["supports_file_change_approval", "改动审批"],
    ["supports_native_session_list", "会话列举"],
  ];
  return mapping.filter(([key]) => capabilities[key]).map(([, label]) => label);
}

function pickRuntime(
  runtimes: ProviderRuntimeView[],
  driver: string,
): ProviderRuntimeView | undefined {
  return runtimes.find((runtime) => runtime.driver === driver);
}

/**
 * 合并三个读源成视图行。
 *
 * 顺序：内置三大主力驱动（固定顺序，即便尚未探测）→ 其余实例（通用 ACP、
 * 自定义接入）→ 只有台账没有实例的驱动（例如刚被手动登记的运行时）。
 * 去重键是驱动：实例是「可管理单位」，同一驱动多实例时以首个启用实例为主。
 */
export function buildRuntimeRows(input: {
  statuses: ProviderStatusSnapshot[];
  instances: ProviderInstanceView[];
  runtimes: ProviderRuntimeView[];
}): ProviderRuntimeRow[] {
  const { statuses, instances, runtimes } = input;
  const statusByInstance = new Map(
    statuses.map((status) => [status.instance_id, status]),
  );
  const instanceIds = new Set(instances.map((instance) => instance.instanceId));

  // 快照可能包含实例表里没有的条目（历史残留），保留它们以免"看不见"。
  const orderedInstanceIds: string[] = [];
  for (const instance of instances) {
    if (!orderedInstanceIds.includes(instance.instanceId)) {
      orderedInstanceIds.push(instance.instanceId);
    }
  }
  for (const status of statuses) {
    if (!instanceIds.has(status.instance_id)) {
      orderedInstanceIds.push(status.instance_id);
    }
  }

  const matchedRuntimeDrivers = new Set<string>();
  const rows = orderedInstanceIds.map((instanceId) => {
    const status = statusByInstance.get(instanceId);
    const instance = instances.find((item) => item.instanceId === instanceId);
    const driver = status?.driver ?? instance?.driver ?? instanceId;
    const runtime = pickRuntime(runtimes, instance?.runtimeDriver ?? driver);
    if (runtime) {
      matchedRuntimeDrivers.add(runtime.driver);
    }
    return toRow({ driver, instance, instanceId, runtime, status });
  });

  for (const runtime of runtimes) {
    if (matchedRuntimeDrivers.has(runtime.driver)) continue;
    rows.push(
      toRow({ driver: runtime.driver, instanceId: runtime.driver, runtime }),
    );
  }

  const rank = (driver: string) => {
    const index = (DRIVER_BRAND_ORDER as readonly string[]).indexOf(driver);
    return index === -1 ? DRIVER_BRAND_ORDER.length : index;
  };

  return rows.sort((left, right) => {
    const delta = rank(left.driver) - rank(right.driver);
    if (delta !== 0) return delta;
    return left.displayName.localeCompare(right.displayName);
  });
}

function toRow(input: {
  driver: string;
  instance?: ProviderInstanceView;
  instanceId: string;
  runtime?: ProviderRuntimeView;
  status?: ProviderStatusSnapshot;
}): ProviderRuntimeRow {
  const { driver, instance, instanceId, runtime, status } = input;
  const runtimeDriver = instance?.runtimeDriver ?? runtime?.driver ?? driver;
  return {
    instanceId,
    driver: resolveDisplayDriver({ driver, runtimeDriver }),
    runtimeDriver,
    displayName:
      status?.display_name ?? instance?.displayName ?? driverLabel(driver),
    enabled: status?.enabled ?? instance?.enabled ?? true,
    installed: status?.installed ?? Boolean(runtime),
    available: status?.available ?? false,
    state: status?.state ?? (runtime ? "warning" : "disabled"),
    authStatus: status?.auth_status ?? "unknown",
    version: status?.version ?? null,
    runtimeVersion: runtime?.version ?? null,
    capabilities: status?.capabilities ?? {},
    source: runtime?.source ?? null,
    form: runtime?.form ?? null,
    models: status?.models ?? [],
    modelsRetained: status?.models_retained ?? false,
    checkedAt: status?.checked_at ?? null,
    message: status?.message ?? null,
    errorCode: status?.error_code ?? null,
    managedDir: runtime?.managedDir ?? null,
    binaryPath: runtime?.binaryPath ?? null,
    launchArgs: runtime?.launchArgs ?? [],
    binaryOverridePath: instance?.binaryOverridePath ?? null,
    defaultModel: instance?.defaultModel ?? null,
    driverConfig: instance?.driverConfig ?? null,
    envVars: instance?.envVars ?? [],
    modelPreferences: instance?.modelPreferences ?? [],
  };
}

/** 自定义补充模型（可编辑项）与发现/内置模型的切分。 */
export function splitModels(models: ProviderRuntimeRow["models"]): {
  discovered: ProviderRuntimeRow["models"];
  custom: ProviderRuntimeRow["models"];
} {
  const custom = models.filter((model) => model.is_custom);
  const discovered = models.filter((model) => !model.is_custom);
  return { discovered, custom };
}

export function formatCheckedAt(value: string | null): string {
  if (!value) return "尚未探活";
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return value;
  return parsed.toLocaleString();
}

/** 偏好索引：slug -> 偏好。 */
export function preferenceIndex(
  preferences: ProviderModelPreference[],
): Map<string, ProviderModelPreference> {
  return new Map(preferences.map((entry) => [entry.slug, entry]));
}

/**
 * 按偏好（收藏置顶 / 隐藏 / 显式顺序）投影模型清单。
 *
 * 与 Rust `apply_model_preferences`
 * （`backend/agent_providers/src/model_preferences.rs`）保持同一语义。
 *
 * 为什么这里仍要本地重排，而不是只渲染后端顺序：服务端那份投影会**丢掉隐藏模型**
 * （选择器只应看到可选项），而「模型管理」面板必须把隐藏项也列出来供用户撤销隐藏，
 * 且面板顺序还要跟随用户尚未保存的草稿。所以本地投影只用于面板草稿的初始化，
 * 应用侧（选择器 / 执行桥）始终使用后端给出的顺序。两条实现的语义一致性由
 * `runtimeModel.test.ts` 逐条对照 `model_preferences_tests.rs` 的用例守护，
 * 改动任一侧都要同步夹具。
 *
 * `includeHidden` 只用于「模型管理」列表：隐藏项仍按「收藏置顶 → 偏好顺序」出现，
 * 便于用户原地撤销隐藏；默认值（对应应用侧的选择器语义）与 Rust 一致，隐藏项全部剔除。
 */
export function groupModelsByPreference(
  models: ProviderRuntimeRow["models"],
  preferences: ProviderModelPreference[],
  includeHidden = false,
): ProviderRuntimeRow["models"] {
  if (preferences.length === 0) {
    return models.slice();
  }
  const bySlug = new Map(models.map((model) => [model.slug, model]));
  const hidden = new Set(
    preferences.filter((entry) => entry.hidden).map((entry) => entry.slug),
  );
  const ordered: ProviderRuntimeRow["models"] = [];
  const emitted = new Set<string>();
  // Hidden rows never take part in the preference passes: they are parked at the tail by the
  // manager projection so the user can unhide them in place, and dropped entirely by the
  // selector projection. This matches `apply_model_preferences` on the Rust side.
  for (const bucket of [true, false]) {
    for (const entry of preferences) {
      if (entry.favorite !== bucket) continue;
      if (hidden.has(entry.slug)) continue;
      const model = bySlug.get(entry.slug);
      if (model && !emitted.has(model.slug)) {
        emitted.add(model.slug);
        ordered.push(model);
      }
    }
  }
  for (const model of models) {
    if (emitted.has(model.slug)) continue;
    if (hidden.has(model.slug)) continue;
    emitted.add(model.slug);
    ordered.push(model);
  }
  if (!includeHidden) {
    return ordered;
  }
  for (const entry of preferences) {
    if (!entry.hidden) continue;
    const model = bySlug.get(entry.slug);
    if (model && !emitted.has(model.slug)) {
      emitted.add(model.slug);
      ordered.push(model);
    }
  }
  for (const model of models) {
    if (!hidden.has(model.slug) || emitted.has(model.slug)) continue;
    emitted.add(model.slug);
    ordered.push(model);
  }
  return ordered;
}
