/**
 * 外部账号导入与 Coding Plan / 兼容网关模板的前端 DTO（工单 418）。
 *
 * 形态对齐 Rust 侧桌面命令视图，统一 `camelCase`；`status` / `quotaProtocol` /
 * `wireApi` 是稳定机器标识，UI 只做展示映射，不在组件里另起一套枚举。
 */

export type AccountImportItemStatus =
  | "new"
  | "refreshable"
  | "already_up_to_date"
  | "conflict";

export interface AccountImportItemView {
  instanceId: string;
  driver: string;
  sourceKind: string;
  displayName: string | null;
  accountIdentifier: string | null;
  region: string | null;
  planLabel: string | null;
  source: string;
  status: AccountImportItemStatus;
  message: string | null;
}

/**
 * 一个已注册的导入来源及其本机探测状态（工单 429）。
 *
 * `adapterId` 是稳定的机器命名空间，写进后端 `import_source` 溯源；`detected` 如实反映本机
 * 是否存在该外部账号库，来源列表页据此提示而不假装。
 */
export interface AccountImportAdapterView {
  adapterId: string;
  displayName: string;
  summary: string;
  supportedDrivers: string[];
  readOnly: boolean;
  quotaObservations: boolean;
  totpEntries: boolean;
  detected: boolean;
  root: string | null;
  rootOrigin: string | null;
  detail: string;
}

export interface AccountImportUnreadableView {
  sourceKind: string;
  accountIdentifier: string | null;
  source: string;
  reason: string;
}

export interface AccountImportPreviewView {
  adapterId: string;
  items: AccountImportItemView[];
  unreadable: AccountImportUnreadableView[];
  newCount: number;
  refreshableCount: number;
  alreadyUpToDateCount: number;
  conflictCount: number;
  root: string | null;
  rootOrigin: string | null;
}

export interface AccountImportReportView {
  imported: string[];
  refreshed: string[];
  probed: string[];
  skipped: number;
  failed: [string, string][];
}

export interface GatewayTemplateView {
  id: string;
  label: string;
  description: string;
  hosts: string[];
  baseUrl: string;
  defaultModels: string[];
  quotaProtocol: string;
  wireApi: string;
  authEnvKey: string;
}

export interface CreateGatewayInstanceInput {
  templateId: string;
  host: string;
  instanceId: string;
  displayName?: string | null;
  baseUrl?: string | null;
  apiKey: string;
  defaultModel?: string | null;
}

/**
 * 官方 OAuth 隔离登录的提交形态（工单 418）。
 *
 * 后端先物化目标实例的隔离目录并剥离父进程认证变量，再引导原厂官方授权；
 * 调用立即返回 ADR-0017 任务句柄，UI 绝不阻塞在厂商进程上。
 */
export interface OfficialOAuthLoginInput {
  instanceId: string;
  driver: string;
  displayName?: string | null;
}
