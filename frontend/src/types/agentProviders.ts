/**
 * ACP 控制面（独立 `control_plane.sqlite`）的前端 DTO（#379）。
 *
 * 形态直接对齐 Rust 侧序列化：`ProviderStatusSnapshot` / `ModelDescriptor`
 * 用 `snake_case`（`agent_contracts` 的既有契约），桌面命令视图
 * （`ProviderInstanceView` / `ProviderRuntimeView`）用 `camelCase`。
 * 不要为了「顺手」把两边改成同一套命名 —— 那会静默漂移 Rust 契约。
 */

export type ProviderHealthState = "ready" | "warning" | "error" | "disabled";

export type ProviderAuthStatus =
  "authenticated" | "unauthenticated" | "unknown";

/** 分发/来源形态，对应 `RuntimeSource`（系统发现 vs 应用受管）。 */
export type ProviderRuntimeSource = "system_path" | "managed";

export type ProviderRuntimeForm =
  "binary_archive" | "npx" | "uvx" | "custom_command";

export interface ProviderOptionChoice {
  id: string;
  label: string;
  description?: string | null;
  is_default?: boolean;
}

export type ProviderOptionDescriptor =
  | {
      type: "select";
      id: string;
      label: string;
      description?: string | null;
      options: ProviderOptionChoice[];
      current_value?: string | null;
      role?: string | null;
    }
  | {
      type: "boolean";
      id: string;
      label: string;
      description?: string | null;
      current_value?: boolean | null;
    };

export interface ProviderModelDescriptor {
  slug: string;
  name: string;
  short_name?: string | null;
  sub_provider?: string | null;
  aliases?: string[];
  badge?: string | null;
  is_custom?: boolean;
  is_default?: boolean;
  is_legacy?: boolean;
  supports_text_generation?: boolean;
  context_window?: number | null;
  option_descriptors?: ProviderOptionDescriptor[];
}

export interface ProviderUsageLimitWindow {
  label?: string | null;
  used_percent?: number | null;
  resets_at?: string | null;
}

export interface ProviderUsageLimitsSnapshot {
  windows?: ProviderUsageLimitWindow[];
}

/**
 * 能力快照的可信度（对齐 Rust `CapabilityProbeState`）。
 *
 * 能力字段本身说不清「这是握手实测还是驱动声明」，也说不清「这份结论属于哪个二进制
 * 版本」。门控与展示都必须读这个状态，而不是按驱动名分支。
 */
export type CapabilityProbeState =
  "unprobed" | "confirmed" | "version_changed_needs_revalidation";

export interface ProviderStatusSnapshot {
  instance_id: string;
  driver: string;
  display_name?: string | null;
  enabled: boolean;
  installed: boolean;
  available: boolean;
  state: ProviderHealthState;
  auth_status: ProviderAuthStatus;
  account_identifier?: string | null;
  version?: string | null;
  /** 能力快照被确认时对应的运行时版本；与 `version` 不一致即需重验。 */
  probed_version?: string | null;
  capability_probe_state?: CapabilityProbeState;
  capabilities?: Record<string, boolean>;
  models?: ProviderModelDescriptor[];
  models_retained?: boolean;
  usage_limits?: ProviderUsageLimitsSnapshot | null;
  checked_at: string;
  error_code?: string | null;
  message?: string | null;
}

/** 脱敏后的环境变量行：敏感行的 `value` 恒为空串，仅以 `hasSecret` 表示「已存值」。 */
export interface ProviderEnvVarView {
  name: string;
  value: string;
  sensitive: boolean;
  hasSecret: boolean;
}

/** 单个模型的用户偏好（收藏置顶 / 隐藏）。列表顺序即用户排序。 */
export interface ProviderModelPreference {
  slug: string;
  favorite: boolean;
  hidden: boolean;
}

export interface ProviderInstanceView {
  instanceId: string;
  driver: string;
  runtimeDriver?: string;
  displayName?: string | null;
  enabled: boolean;
  binaryOverridePath?: string | null;
  launchArgs?: string[];
  defaultModel?: string | null;
  driverConfig?: Record<string, unknown> | null;
  envVars?: ProviderEnvVarView[];
  modelPreferences?: ProviderModelPreference[];
}

/** 运行参数「patch」入参：`null` 表示清空该字段（回退自动探测 / 默认模型）。 */
export interface ProviderRuntimeParamsInput {
  instanceId: string;
  binaryOverridePath: string | null;
  launchArgs: string[];
  defaultModel: string | null;
  driverConfig?: Record<string, unknown> | null;
}

export interface UpdateRuntimeParamsResult {
  instance: ProviderInstanceView;
  binaryPathExists: boolean;
}

export interface ProviderEnvVarInput {
  name: string;
  value: string;
  sensitive: boolean;
}

/** 结构化自定义模型：slug + 显示名称。 */
export interface ProviderCustomModelInput {
  slug: string;
  displayName?: string | null;
}

export interface ProviderRuntimeView {
  driver: string;
  source: ProviderRuntimeSource;
  form?: ProviderRuntimeForm | null;
  binaryPath?: string | null;
  managedDir?: string | null;
  version?: string | null;
  launchArgs: string[];
  updatedAt: string;
}

export interface RegisterCustomProviderRuntimeInput {
  displayName: string;
  executable: string;
  args: string[];
}

/** 一条「已装运行时」的合并视图：状态快照 + 运行时台账 + 实例视图。 */
export interface ProviderRuntimeRow {
  instanceId: string;
  driver: string;
  runtimeDriver: string;
  displayName: string;
  enabled: boolean;
  installed: boolean;
  available: boolean;
  state: ProviderHealthState;
  authStatus: ProviderAuthStatus;
  version: string | null;
  runtimeVersion: string | null;
  probedVersion: string | null;
  capabilityProbeState: CapabilityProbeState;
  capabilities: Record<string, boolean>;
  source: ProviderRuntimeSource | null;
  form: ProviderRuntimeForm | null;
  models: ProviderModelDescriptor[];
  modelsRetained: boolean;
  checkedAt: string | null;
  message: string | null;
  errorCode: string | null;
  managedDir: string | null;
  binaryPath: string | null;
  launchArgs: string[];
  binaryOverridePath: string | null;
  defaultModel: string | null;
  driverConfig: Record<string, unknown> | null;
  envVars: ProviderEnvVarView[];
  modelPreferences: ProviderModelPreference[];
}

export type AcpMarketSourceState =
  "remote" | "revalidated" | "cached_offline" | "builtin_fallback";

export type AcpDistributionKind = "binary_archive" | "npx" | "uvx";

export type AcpMarketUpdateStatus =
  | { state: "upToDate" }
  | { state: "updateAvailable"; latest: string }
  | { state: "aheadOfRemote"; local: string }
  | { state: "offline"; cachedAt: string };

export interface AcpDistributionView {
  kind: AcpDistributionKind;
  platform: string | null;
  platformMatched: boolean;
  availablePlatforms: string[];
  package: string | null;
  command: string | null;
  hasSha256: boolean;
  size: number | null;
  args: string[];
}

export interface AcpMarketEntryView {
  id: string;
  name: string;
  version: string;
  description: string;
  repositoryUrl: string | null;
  websiteUrl: string | null;
  authors: string[];
  license: string | null;
  licenseUrl: string | null;
  /** Official-CDN icon, already host-filtered by the backend. */
  iconUrl: string | null;
  distributions: AcpDistributionView[];
  installed: boolean;
  managed: boolean;
  localVersion: string | null;
  installedForm: ProviderRuntimeForm | null;
  enabledInstances: number;
  update: AcpMarketUpdateStatus | null;
}

export interface AcpMarketCatalogView {
  source: AcpMarketSourceState;
  offline: boolean;
  fetchedAt: string;
  cachedAt: string | null;
  notice: string | null;
  entries: AcpMarketEntryView[];
}

/** 注册表源优先级来源，与后端 `AcpRegistrySourceOrigin` 一一对应。 */
export type AcpRegistrySourceOrigin =
  "explicit" | "env" | "database" | "default";

/** 当前生效的 ACP 市场注册表源。 */
export interface AcpRegistrySourceView {
  source: string;
  origin: AcpRegistrySourceOrigin;
  defaultSource: string;
}
