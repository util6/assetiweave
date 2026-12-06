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
import type { TaskView } from "../types/taskCenter";
import type {
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
  RegisterCustomProviderRuntimeInput,
} from "../types/agentProviders";
import { isTauriRuntime } from "./runtime";

const EMPTY_STATUSES: ProviderStatusSnapshot[] = [];
const EMPTY_INSTANCES: ProviderInstanceView[] = [];
const EMPTY_RUNTIMES: ProviderRuntimeView[] = [];

function assertTauriRuntime(): void {
  if (!isTauriRuntime()) {
    throw new Error("此操作需要在桌面客户端（Tauri）中运行。");
  }
}

/** 首屏一次拿全：已装 + 可用性 + 连接态 + 模型（零子进程）。 */
export async function listProviderStatuses(): Promise<ProviderStatusSnapshot[]> {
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

export async function setProviderInstanceEnabled(
  instanceId: string,
  enabled: boolean,
): Promise<ProviderStatusSnapshot> {
  assertTauriRuntime();
  return invoke<ProviderStatusSnapshot>("set_provider_instance_enabled", {
    params: { instanceId, enabled },
  });
}

/** 覆盖实例的「自定义补充模型」（不影响已发现/内置清单）。 */
export async function updateProviderInstanceModels(
  instanceId: string,
  models: string[],
): Promise<ProviderStatusSnapshot> {
  assertTauriRuntime();
  return invoke<ProviderStatusSnapshot>("update_provider_instance_models", {
    params: { instanceId, models },
  });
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
