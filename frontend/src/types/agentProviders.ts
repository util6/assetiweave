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
  | "unprobed"
  | "confirmed"
  | "version_changed_needs_revalidation"
  | "config_changed_needs_revalidation";

export type AccountConnectivityStatus =
  "connected" | "unverified" | "auth_required" | "error" | "disabled";

export interface ModelVerificationRecord {
  verified: boolean;
  checked_at: string;
  elapsed_ms: number;
  error_code?: string | null;
  diagnostic?: string | null;
  session_deleted?: boolean | null;
}

export interface ProbeSessionReceipt {
  driver: string;
  instance_id: string;
  native_session_id: string;
  origin: string;
  session_deleted: boolean;
  created_at: string;
}

export type ProviderPermissionMode =
  "supervised" | "auto_accept_edits" | "auto" | "full_access";

/**
 * 控制面能力快照的精确形状（对齐 Rust `ProviderCapabilities`）。
 *
 * 这里刻意**不是** `Record<string, boolean>`：真实序列化里既有数组
 * （`supported_permission_modes`）也有可空数字（`max_recommended_handoff_chars`），把它
 * 当成布尔字典会让展示层静默读错。`probe_state` 是这份能力结论的可信度，随能力一起走。
 */
export interface ProviderCapabilities {
  supports_streaming?: boolean;
  supports_reasoning_stream?: boolean;
  supports_tool_output_stream?: boolean;
  supports_tool_approval?: boolean;
  supports_file_read_approval?: boolean;
  supports_file_change_approval?: boolean;
  supports_structured_questions?: boolean;
  supports_native_resume?: boolean;
  supports_promptless_resume?: boolean;
  supports_native_session_list?: boolean;
  supports_native_session_delete?: boolean;
  supports_thread_snapshot?: boolean;
  supports_conversation_rollback?: boolean;
  supports_native_fork?: boolean;
  supports_worktree_isolation?: boolean;
  supports_native_subagents?: boolean;
  subagents_read_only?: boolean;
  supports_background_work_wait?: boolean;
  supports_usage_query?: boolean;
  supports_turn_token_usage?: boolean;
  supports_plan_mode?: boolean;
  emits_proposed_plan?: boolean;
  supports_interrupt?: boolean;
  supports_active_steering?: boolean;
  supports_steering_by_restart?: boolean;
  supports_text_generation?: boolean;
  supports_stateless_inference?: boolean;
  supports_agent_session?: boolean;
  supports_mcp_tools?: boolean;
  supports_ephemeral_session?: boolean;
  supports_image_input?: boolean;
  supports_audio_input?: boolean;
  supports_embedded_context?: boolean;
  native_permission_enforcement?: boolean;
  supported_permission_modes?: ProviderPermissionMode[];
  max_recommended_handoff_chars?: number | null;
  probe_state?: CapabilityProbeState;
}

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
  /** 连接关键配置的确定性指纹；与当前配置不一致即需重验。 */
  probed_config_fingerprint?: string | null;
  capabilities?: ProviderCapabilities;
  models?: ProviderModelDescriptor[];
  models_retained?: boolean;
  usage_limits?: ProviderUsageLimitsSnapshot | null;
  checked_at: string;
  error_code?: string | null;
  message?: string | null;
  retryable?: boolean | null;
  cooldown_until?: string | null;
  model_verifications?: Record<string, ModelVerificationRecord>;
  last_probe_session?: ProbeSessionReceipt | null;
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

/**
 * 目录隔离布局，对应 `agent_contracts::StorageLayout`。
 *
 * - `native_primary`：直通机器自身的厂商目录；每个引擎有且仅有一个，可停用但不可删除。
 * - `auth_overlay`：只隔离账号凭据，会话/归档/Skill 仍走单层软链接回到原生目录。
 * - `isolated_data`：配置共享、数据根按实例受管（OpenCode）。
 */
export type ProviderStorageLayout =
  "native_primary" | "auth_overlay" | "isolated_data";

export interface ProviderInstanceView {
  instanceId: string;
  driver: string;
  runtimeDriver?: string;
  displayName?: string | null;
  enabled: boolean;
  storageLayout: ProviderStorageLayout;
  authMethod?: string | null;
  accountIdentifier?: string | null;
  accentColor?: string | null;
  /** 受管数据/凭据根，ADR-0020 便携锚点。 */
  isolatedDir?: string | null;
  /** 共享的厂商原生目录，ADR-0020 便携锚点。 */
  sharedHomeDir?: string | null;
  roleNotes?: string | null;
  gatewayTemplateId?: string | null;
  importSource?: string | null;
  region?: string | null;
  planLabel?: string | null;
  planLabelSource?: "probe" | "import" | "manual" | null;
  isDefaultForDriver?: boolean;
  binaryOverridePath?: string | null;
  launchArgs?: string[];
  defaultModel?: string | null;
  driverConfig?: Record<string, unknown> | null;
  envVars?: ProviderEnvVarView[];
  modelPreferences?: ProviderModelPreference[];
}

/** 新建受管实例入参：`storageLayout` 必填，不允许静默走默认值。 */
export interface CreateProviderInstanceInput {
  instanceId: string;
  driver: string;
  storageLayout: ProviderStorageLayout;
  displayName?: string | null;
  authMethod?: string | null;
  accountIdentifier?: string | null;
  accentColor?: string | null;
  isolatedDir?: string | null;
  sharedHomeDir?: string | null;
  roleNotes?: string | null;
  gatewayTemplateId?: string | null;
  region?: string | null;
  planLabel?: string | null;
}

export type DirectHttpWireApi = "openai_chat" | "openai_responses";

export interface CreateDirectHttpInstanceInput {
  instanceId: string;
  displayName?: string | null;
  baseUrl?: string | null;
  wireApi?: DirectHttpWireApi;
  apiKey?: string | null;
  defaultModel?: string | null;
}

/**
 * 账号资产 patch 入参：缺省字段保持库中原值不变。
 *
 * 刻意不是整份 `ProviderInstanceConfig` —— 整份回写会抹掉 `credentialRef`
 * 与驱动自持的启动字段。
 */
export interface UpdateProviderInstanceInput {
  instanceId: string;
  displayName?: string | null;
  storageLayout?: ProviderStorageLayout | null;
  authMethod?: string | null;
  accountIdentifier?: string | null;
  accentColor?: string | null;
  isolatedDir?: string | null;
  sharedHomeDir?: string | null;
  roleNotes?: string | null;
  gatewayTemplateId?: string | null;
  region?: string | null;
  planLabel?: string | null;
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

export interface ModelVerificationResult {
  verified: boolean;
  instanceId: string;
  requestedModel: string;
  elapsedMs: number;
  responsePreview: string | null;
  sessionDeleted: boolean | null;
  nativeSessionId?: string | null;
  errorCode: string | null;
  diagnostic: string | null;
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
  capabilities: ProviderCapabilities;
  source: ProviderRuntimeSource | null;
  form: ProviderRuntimeForm | null;
  models: ProviderModelDescriptor[];
  modelsRetained: boolean;
  checkedAt: string | null;
  message: string | null;
  errorCode: string | null;
  cooldownUntil?: string | null;
  modelVerifications?: Record<string, ModelVerificationRecord>;
  lastProbeSession?: ProbeSessionReceipt | null;
  managedDir: string | null;
  binaryPath: string | null;
  launchArgs: string[];
  binaryOverridePath: string | null;
  defaultModel: string | null;
  driverConfig: Record<string, unknown> | null;
  envVars: ProviderEnvVarView[];
  modelPreferences: ProviderModelPreference[];
  planLabel: string | null;
  planLabelSource: "probe" | "import" | "manual" | null;
  isDefaultForDriver: boolean;
}

export type AcpMarketSourceState =
  "remote" | "revalidated" | "cached_offline" | "builtin_fallback";

export type AcpDistributionKind = "binary_archive" | "npx" | "uvx";

/** ACP 市场分区：五大核心原生引擎 / 官方 ACP 注册表（CDN）长尾。 */
export type AcpCatalogTier = "first_class" | "registry";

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
  /** `first_class` = one of the five core native engines, `registry` = CDN long tail. */
  catalogTier: AcpCatalogTier;
  /** Whether the app itself can install / upgrade / uninstall this entry. */
  managedInstallSupported: boolean;
  /** Built-in driver slug owning a first-class engine, `null` for registry cards. */
  builtinDriver: string | null;
  /** Official installation guide for engines the app never installs itself. */
  installGuideUrl: string | null;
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

/**
 * 能力 id → 中文标签的**唯一**词汇表。
 *
 * id 与后端 `agent_contracts::workload::Capability::as_str` 一一对应。详情面板的能力全景
 * 与「AI 业务绑定」的置灰原因都从这里取词，任何一处新增能力都必须先在这里落词，绝不允许
 * 各自维护一份会漂移的私有副本。
 */
export const CAPABILITY_LABELS: Readonly<Record<string, string>> = {
  text_generation: "文本生成",
  stateless_inference: "无状态直连推理",
  agent_session: "Agent 代理会话",
  ephemeral_session: "无痕单次执行",
  native_session_delete: "会话自清理",
  native_resume: "跨轮恢复",
  native_session_list: "会话列举",
  native_fork: "会话分支",
  mcp_tools: "宿主 MCP 挂载",
  structured_questions: "结构化提问",
  permission_approval: "权限审批",
  plan_mode: "规划模式",
  image_input: "图片输入",
  audio_input: "音频输入",
  embedded_context: "嵌入上下文",
};

/** 能力 id → 中文标签；未知 id 原样回显，绝不吞掉后端给的原因。 */
export function capabilityLabel(id: string): string {
  return CAPABILITY_LABELS[id] ?? id;
}

export function capabilityLabels(ids: readonly string[]): string[] {
  return ids.map(capabilityLabel);
}

/**
 * 账号配额模式（对齐 `agent_contracts::QuotaMode`）。
 *
 * `pay_as_you_go_no_quota` 是纯 API Key 的**正常**形态，绝不是错误态。
 */
export type AccountQuotaMode =
  | "subscription_windows"
  | "prepaid_balance"
  | "pay_as_you_go_no_quota"
  | "unsupported";

/** 刷新策略（对齐 `agent_contracts::RefreshPolicy`）。 */
export type AccountRefreshPolicy = "auto_with_cooldown" | "manual_only";

/** 一个订阅配额时间窗口（5 小时 / 7 天等）。 */
export interface AccountUsageWindow {
  id: string;
  kind: "session" | "weekly" | "monthly" | "other";
  label: string;
  used_percent: number;
  remaining_percent: number;
  resets_at?: string | null;
  window_duration_mins?: number | null;
}

/** 预付 / 兼容网关余额。 */
export interface AccountUsageBalance {
  currency: string;
  remaining: number;
  total?: number | null;
  expires_at?: string | null;
}

/** 标准化账号配额快照（对齐 `agent_providers::UsageSource`）。 */
export interface AccountUsageSource {
  instance_id: string;
  driver: string;
  display_name?: string | null;
  plan_label?: string | null;
  quota_mode: AccountQuotaMode;
  refresh_policy: AccountRefreshPolicy;
  windows: AccountUsageWindow[];
  balances: AccountUsageBalance[];
  checked_at?: string | null;
  unavailable_message?: string | null;
}
