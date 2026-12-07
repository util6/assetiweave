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
  | "authenticated"
  | "unauthenticated"
  | "unknown";

/** 分发/来源形态，对应 `RuntimeSource`（系统发现 vs 应用受管）。 */
export type ProviderRuntimeSource = "system_path" | "managed";

export type ProviderRuntimeForm =
  | "binary_archive"
  | "npx"
  | "uvx"
  | "custom_command";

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
}

export interface ProviderUsageLimitWindow {
  label?: string | null;
  used_percent?: number | null;
  resets_at?: string | null;
}

export interface ProviderUsageLimitsSnapshot {
  windows?: ProviderUsageLimitWindow[];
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
  capabilities?: Record<string, boolean>;
  models?: ProviderModelDescriptor[];
  models_retained?: boolean;
  usage_limits?: ProviderUsageLimitsSnapshot | null;
  checked_at: string;
  error_code?: string | null;
  message?: string | null;
}

export interface ProviderInstanceView {
  instanceId: string;
  driver: string;
  runtimeDriver?: string;
  displayName?: string | null;
  enabled: boolean;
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
}

export type AcpMarketSourceState =
  | "remote"
  | "revalidated"
  | "cached_offline"
  | "builtin_fallback";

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
  | "explicit"
  | "env"
  | "database"
  | "default";

/** 当前生效的 ACP 市场注册表源。 */
export interface AcpRegistrySourceView {
  source: string;
  origin: AcpRegistrySourceOrigin;
  defaultSource: string;
}
