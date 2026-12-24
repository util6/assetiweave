/**
 * ACP 控制面服务层（#379）。
 *
 * 唯一允许发起 provider 域 Tauri IPC 调用的地方（`eslint` 硬封业务层直调）。
 * 所有读接口都是纯缓存投影，不发子进程；只有 `checkProviderRuntime` 会
 * 触发 ADR-0017 两阶段探活流水线，并由任务中心呈现进度。
 *
 * 非 Tauri 运行（`pnpm dev` 纯浏览器预览）时读接口降级为空数据，写/探活接口显式拦截。
 */
import { invoke } from "@tauri-apps/api/core";
import type {
  AccountImportAdapterView,
  AccountImportPreviewView,
  AccountImportReportView,
  CreateGatewayInstanceInput,
  GatewayTemplateView,
  OfficialOAuthLoginInput,
} from "../types/accountImport";
import type { TaskView } from "../types/taskCenter";
import type {
  AccountUsageSource,
  AcpMarketCatalogView,
  AcpRegistrySourceView,
  CreateDirectHttpInstanceInput,
  CreateProviderInstanceInput,
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderInstanceView,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
  RegisterCustomProviderRuntimeInput,
  UpdateProviderInstanceInput,
  UpdateRuntimeParamsResult,
} from "../types/agentProviders";
import { isTauriRuntime } from "./runtime";

const EMPTY_STATUSES: ProviderStatusSnapshot[] = [];
const EMPTY_USAGE_SOURCES: AccountUsageSource[] = [];
const EMPTY_INSTANCES: ProviderInstanceView[] = [];
const EMPTY_RUNTIMES: ProviderRuntimeView[] = [];
const EMPTY_REGISTRY_SOURCE: AcpRegistrySourceView = {
  source: "",
  origin: "default",
  defaultSource: "",
};
const EMPTY_MARKET_CATALOG: AcpMarketCatalogView = {
  source: "builtin_fallback",
  offline: true,
  fetchedAt: new Date(0).toISOString(),
  cachedAt: null,
  notice: null,
  entries: [],
};

function assertTauriRuntime(): void {
  if (!isTauriRuntime()) {
    throw new Error("此操作需要在桌面客户端（Tauri）中运行。");
  }
}

/** 首屏一次拿全：已装 + 可用性 + 连接态 + 模型（零子进程）。 */
export async function listProviderStatuses(): Promise<
  ProviderStatusSnapshot[]
> {
  if (!isTauriRuntime()) return EMPTY_STATUSES;
  return invoke<ProviderStatusSnapshot[]>("list_provider_statuses");
}

export async function listProviderInstances(): Promise<ProviderInstanceView[]> {
  if (!isTauriRuntime()) return EMPTY_INSTANCES;
  return invoke<ProviderInstanceView[]>("list_provider_instances");
}

/** 运行时台账：`source` / `form` 决定「系统环境 / 应用受管 / 自定义命令」徽章。 */
export async function listProviderRuntimes(): Promise<ProviderRuntimeView[]> {
  if (!isTauriRuntime()) return EMPTY_RUNTIMES;
  return invoke<ProviderRuntimeView[]>("list_provider_runtimes");
}

/**
 * 主动握手探活：立即返回任务视图，进度与终态统一走任务中心。
 * 终态（`structural`）或 `providers` 域 `state-invalidated` 到达后页面自动刷新。
 */
export async function checkProviderRuntime(
  instanceId: string,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("check_provider_runtime", {
    params: { instanceId },
  });
}

/**
 * 批量并发探活：按有界并发刷新一组（或全部已启用）账号，单号失败不影响同批其余账号。
 */
export async function checkProviderRuntimes(options?: {
  instanceIds?: string[];
  onlyAttention?: boolean;
}): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("check_provider_runtimes", {
    params: {
      instanceIds: options?.instanceIds ?? null,
      onlyAttention: Boolean(options?.onlyAttention),
    },
  });
}

/**
 * 对指定 `(instanceId, model)` 发起一次受控 OneShot 实测验证（ADR-0017 两阶段流水线）。
 *
 * `model` 省略 / 传 `null` 表示「跟随实例默认模型」，由后端在准备阶段解析并如实回填到
 * `ModelVerificationResult.requestedModel`。只在用户显式点击时调用，绝不后台自动触发。
 */
export async function verifyProviderInstanceModel(
  instanceId: string,
  model?: string | null,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("verify_provider_instance_model", {
    params: { instanceId, model: model ?? null },
  });
}

export async function setProviderInstanceEnabled(
  instanceId: string,
  enabled: boolean,
): Promise<ProviderStatusSnapshot> {
  assertTauriRuntime();
  return invoke<ProviderStatusSnapshot>("set_provider_instance_enabled", {
    params: { instanceId, enabled },
  });
}

/** 为指定引擎设定默认账号实例（与 StorageLayout::NativePrimary 完全正交）。 */
export async function setDriverDefaultInstance(
  driver: string,
  instanceId: string,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("set_driver_default_instance", {
    params: { driver, instanceId },
  });
}

/**
 * 新建受管账号实例。
 *
 * `storageLayout` 必填：静默走默认值正是导入账号拿到「没人选过的目录策略」的原因。
 * 凭据不从这里提交 —— 它由登录或外部账号导入写入 0600 凭据库。
 */
export async function createProviderInstance(
  input: CreateProviderInstanceInput,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("create_provider_instance", {
    params: input,
  });
}

/** 创建 OpenAI 家族直连 HTTP API 账号实例（API Key 只落 0600 敏感环境文件）。 */
export async function createDirectHttpInstance(
  input: CreateDirectHttpInstanceInput,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("create_direct_http_instance", {
    params: {
      instanceId: input.instanceId,
      displayName: input.displayName ?? null,
      baseUrl: input.baseUrl ?? null,
      wireApi: input.wireApi ?? "openai_chat",
      apiKey: input.apiKey ?? null,
      defaultModel: input.defaultModel ?? null,
    },
  });
}

/** 账号资产 patch：缺省字段保持库中原值，凭据引用不被覆盖。 */
export async function updateProviderInstance(
  input: UpdateProviderInstanceInput,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("update_provider_instance", {
    params: input,
  });
}

/**
 * 物理删除受管实例及其凭据。
 *
 * `native_primary` 实例是本机该引擎的唯一原生槽位，控制面会拒绝删除并以校验错误返回，
 * 调用方应改为提供「停用」。
 */
export async function deleteProviderInstance(
  instanceId: string,
): Promise<void> {
  assertTauriRuntime();
  return invoke<void>("delete_provider_instance", {
    params: { instanceId },
  });
}

/** 覆盖实例的「自定义补充模型」（不影响已发现/内置清单，保留显示名称）。 */
export async function updateProviderInstanceModels(
  instanceId: string,
  models: ProviderCustomModelInput[],
): Promise<ProviderStatusSnapshot> {
  assertTauriRuntime();
  return invoke<ProviderStatusSnapshot>("update_provider_instance_models", {
    params: { instanceId, models },
  });
}

/**
 * 保存运行参数（可执行路径覆盖 / 附加参数 / 默认模型 / 驱动专属项）。
 *
 * 只提交面板实际渲染的字段，桌面端在服务层做「读改写」补齐其余字段，
 * 因此不会清空隔离目录、账号标识或凭据引用。
 */
export async function updateProviderInstanceRuntimeParams(
  input: ProviderRuntimeParamsInput,
): Promise<UpdateRuntimeParamsResult> {
  assertTauriRuntime();
  return invoke<UpdateRuntimeParamsResult>(
    "update_provider_instance_runtime_params",
    { params: input },
  );
}

/** 保存环境变量行；敏感值落盘控制面凭证存储，读接口只回 `hasSecret`。 */
export async function updateProviderInstanceEnvVars(
  instanceId: string,
  vars: ProviderEnvVarInput[],
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("update_provider_instance_env_vars", {
    params: { instanceId, vars },
  });
}

/** 保存模型收藏 / 隐藏 / 排序偏好。 */
export async function updateProviderInstanceModelPreferences(
  instanceId: string,
  models: ProviderModelPreference[],
): Promise<ProviderModelPreference[]> {
  assertTauriRuntime();
  return invoke<ProviderModelPreference[]>(
    "update_provider_instance_model_preferences",
    { params: { instanceId, models } },
  );
}

/** 登记本机自定义 ACP 命令（可执行路径 + 字面量参数）。 */
export async function registerCustomProviderRuntime(
  input: RegisterCustomProviderRuntimeInput,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("register_custom_provider_runtime", {
    params: input,
  });
}

/** 被动读取 ACP 市场目录缓存或内置兜底快照（零网络请求、零子进程）。 */
export async function getAcpMarketCatalog(): Promise<AcpMarketCatalogView> {
  if (!isTauriRuntime()) return EMPTY_MARKET_CATALOG;
  return invoke<AcpMarketCatalogView>("get_acp_market_catalog");
}

/** 读取当前生效的 ACP 注册表源及其优先级来源（零网络请求）。 */
export async function getAcpMarketRegistrySource(): Promise<AcpRegistrySourceView> {
  if (!isTauriRuntime()) return EMPTY_REGISTRY_SOURCE;
  return invoke<AcpRegistrySourceView>("get_acp_market_registry_source");
}

/**
 * 保存自定义注册表源（后端校验：HTTPS URL 或已存在的绝对本地路径）。
 * 写库后 `providers` 域门铃会在 2 秒内自动失效市场查询。
 */
export async function setAcpMarketRegistrySource(
  source: string,
): Promise<AcpRegistrySourceView> {
  assertTauriRuntime();
  return invoke<AcpRegistrySourceView>("set_acp_market_registry_source", {
    params: { source },
  });
}

/** 恢复官方默认 CDN 注册表源。 */
export async function resetAcpMarketRegistrySource(): Promise<AcpRegistrySourceView> {
  assertTauriRuntime();
  return invoke<AcpRegistrySourceView>("reset_acp_market_registry_source");
}

/** 强制刷新 ACP 市场目录（ADR-0017 两阶段流水线）。 */
export async function refreshAcpMarketCatalog(): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("refresh_acp_market_catalog");
}

/** 批量或单项检查 ACP 市场四态更新（ADR-0017 两阶段流水线）。 */
export async function checkAcpMarketUpdates(
  agentId?: string,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("check_acp_market_updates", {
    params: agentId ? { agentId } : {},
  });
}

/** 安装受管 ACP 运行时（二进制归档 / npx / uvx，ADR-0017 三阶段流水线）。 */
export async function installAcpMarketRuntime(
  agentId: string,
  distribution?: string,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("install_acp_market_runtime", {
    params: { agentId, distribution },
  });
}

/** 升级已装受管 ACP 运行时（ADR-0017 三阶段流水线）。 */
export async function upgradeAcpMarketRuntime(
  agentId: string,
  distribution?: string,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("upgrade_acp_market_runtime", {
    params: { agentId, distribution },
  });
}

/** 安全卸载受管 ACP 运行时（ADR-0017 两阶段流水线，活跃会话租约占用时拒卸）。 */
export async function uninstallProviderRuntime(
  driver: string,
  disableInstances = false,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("uninstall_provider_runtime", {
    params: { driver, disableInstances },
  });
}

// ---- 外部账号导入与网关模板（工单 418） --------------------------------------

const EMPTY_IMPORT_PREVIEW: AccountImportPreviewView = {
  adapterId: "",
  items: [],
  unreadable: [],
  newCount: 0,
  refreshableCount: 0,
  alreadyUpToDateCount: 0,
  conflictCount: 0,
  root: null,
  rootOrigin: null,
};

const EMPTY_IMPORT_REPORT: AccountImportReportView = {
  imported: [],
  refreshed: [],
  probed: [],
  skipped: 0,
  failed: [],
};

/**
 * 列出本构建已注册的导入来源及其本机探测状态。
 *
 * 向导第一步始终展示这张列表：即便当前只注册了一个来源也不自动跳过，因为「只有一个
 * 来源」是当前构建的事实，不是用户的选择，用户需要看见自己正在读哪个外部账号库。
 */
export async function listAccountImportAdapters(): Promise<
  AccountImportAdapterView[]
> {
  if (!isTauriRuntime()) return [];
  return invoke<AccountImportAdapterView[]>("list_account_import_adapters");
}

/**
 * 只读预览一个导入来源：源目录 100% 零写入。
 *
 * `adapterId` 必传——后端拒绝猜测来源，否则预览会展示用户并未选择的账号库。
 * `path` 为空时后端按该适配器自己的优先级探测本机数据根。
 */
export async function previewAccountImport(
  adapterId: string,
  path?: string | null,
): Promise<AccountImportPreviewView> {
  if (!isTauriRuntime()) return EMPTY_IMPORT_PREVIEW;
  return invoke<AccountImportPreviewView>("preview_account_import", {
    params: { adapterId, path: path ?? null },
  });
}

/**
 * 执行导入：写入 `0600` 凭证库并当场物化引擎原生凭证。
 *
 * `selectedInstanceIds` 是勾选白名单，缺省才表示「全部可导入项」；`autoProbe` 默认关闭，
 * 只有用户显式打开时才在导入后派发后台两阶段探活。
 */
export async function applyAccountImport(
  adapterId: string,
  path?: string | null,
  selectedInstanceIds?: string[] | null,
  autoProbe = false,
): Promise<AccountImportReportView> {
  assertTauriRuntime();
  return invoke<AccountImportReportView>("apply_account_import", {
    params: {
      adapterId,
      path: path ?? null,
      selectedInstanceIds: selectedInstanceIds ?? null,
      autoProbe,
    },
  });
}

/** 内置 Coding Plan / 兼容网关模板注册表。 */
export async function listGatewayTemplates(): Promise<GatewayTemplateView[]> {
  if (!isTauriRuntime()) return [];
  return invoke<GatewayTemplateView[]>("list_gateway_templates");
}

/** 用模板创建实例；API Key 只落 `0600` 敏感环境文件，绝不明文入 SQLite。 */
export async function createGatewayInstance(
  input: CreateGatewayInstanceInput,
): Promise<ProviderInstanceView> {
  assertTauriRuntime();
  return invoke<ProviderInstanceView>("create_gateway_instance", {
    params: {
      templateId: input.templateId,
      host: input.host,
      instanceId: input.instanceId,
      displayName: input.displayName ?? null,
      baseUrl: input.baseUrl ?? null,
      apiKey: input.apiKey,
      defaultModel: input.defaultModel ?? null,
    },
  });
}

/**
 * 官方 OAuth 隔离登录（ADR-0017 三阶段后台流水线：物化隔离目录 → 原厂授权 → 零污染探活）。
 *
 * 立即返回任务句柄；隔离凭证落盘后后端自动回填身份与协议能力缓存，且绝不触碰本机默认主号。
 */
export async function startOfficialOAuthLogin(
  input: OfficialOAuthLoginInput,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("start_official_oauth_login", {
    params: {
      instanceId: input.instanceId,
      driver: input.driver,
      displayName: input.displayName ?? null,
    },
  });
}

/** 读取全部账号的缓存配额快照（纯缓存，零上游请求、零子进程）。 */ export async function listAccountUsageSources(): Promise<
  AccountUsageSource[]
> {
  if (!isTauriRuntime()) return EMPTY_USAGE_SOURCES;
  return invoke<AccountUsageSource[]>("list_account_usage_sources");
}

/**
 * 进入一级「账号」工作区触发的自动批量刷新（ADR-0017 两阶段流水线）。
 *
 * 后端按冷却窗口裁决：`manual_only` 账号恒定跳过，上游调用次数严格为 0。
 */
export async function refreshAccountUsageSources(): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("refresh_account_usage_sources");
}

/** 单账号显式「刷新配额」：唯一允许触达 `manual_only` 账号上游的路径。 */
export async function refreshAccountUsageSource(
  instanceId: string,
): Promise<TaskView> {
  assertTauriRuntime();
  return invoke<TaskView>("refresh_account_usage_source", {
    params: { instanceId },
  });
}
