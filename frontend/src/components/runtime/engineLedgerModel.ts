/**
 * 「运行时管理 → 已装运行时」引擎台账的纯数据整形（工单 417 瘦身）。
 *
 * 瘦身后这一视图只回答「这台机器上有哪些发动机」：每类驱动**恰好一行**，
 * 聚焦二进制来源、可执行路径、当前版本、工单 404 协议能力真值矩阵、引擎级默认启动参数，
 * 以及该引擎下已启用的账号数。账号级配置（凭据 / 模型偏好 / 敏感环境变量 / 实例级启动参数）
 * 全部归一级「账号」工作区，这里绝不再出现第二套实例表单。
 *
 * 能力真值仍然只来自状态快照的 `capabilities` + `probe_state`：台账不做任何
 * 「按驱动名推断能力」的推理，没探活就如实呈现「待探活确认」。
 */
import type {
  CapabilityProbeState,
  ProviderCapabilities,
  ProviderInstanceView,
  ProviderRuntimeForm,
  ProviderRuntimeSource,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { accountBrandLabel } from "../accounts/accountsModel";
import { resolveDisplayDriver } from "./runtimeModel";

export interface EngineAccountChoice {
  instanceId: string;
  label: string;
  isDefault: boolean;
}

export interface EngineLedgerRow {
  /** 运行时台账驱动键（通用 ACP 自定义命令时即实例 id）。 */
  driver: string;
  /** 展示用品牌键。 */
  brand: string;
  label: string;
  source: ProviderRuntimeSource | null;
  form: ProviderRuntimeForm | null;
  binaryPath: string | null;
  managedDir: string | null;
  version: string | null;
  /** 引擎级默认启动参数（来自运行时台账，不是任何单个账号的覆盖值）。 */
  launchArgs: string[];
  capabilities: ProviderCapabilities;
  probeState: CapabilityProbeState;
  probedVersion: string | null;
  installed: boolean;
  accountCount: number;
  enabledAccountCount: number;
  instanceIds: string[];
  enabledInstances: EngineAccountChoice[];
  defaultInstanceId: string | null;
}

function instanceEngineKey(instance: ProviderInstanceView): string {
  return instance.runtimeDriver ?? instance.driver;
}

/**
 * 选一个代表实例来承载「这份二进制的能力结论」。
 *
 * 优先级：本机默认槽位 → 已启用 → 任意。台账展示的是引擎级结论，因此必须取
 * 一份真实快照，绝不能把多个实例的能力做并集 —— 那会凭空点亮本不存在的协议位。
 */
function representativeStatus(
  statuses: ProviderStatusSnapshot[],
  instances: ProviderInstanceView[],
): ProviderStatusSnapshot | undefined {
  const statusByInstance = new Map(
    statuses.map((status) => [status.instance_id, status]),
  );
  const ranked = instances.slice().sort((left, right) => {
    const leftDefault = left.isDefaultForDriver ? 0 : 1;
    const rightDefault = right.isDefaultForDriver ? 0 : 1;
    if (leftDefault !== rightDefault) return leftDefault - rightDefault;
    const leftNative = left.storageLayout === "native_primary" ? 0 : 1;
    const rightNative = right.storageLayout === "native_primary" ? 0 : 1;
    if (leftNative !== rightNative) return leftNative - rightNative;
    const leftEnabled = left.enabled ? 0 : 1;
    const rightEnabled = right.enabled ? 0 : 1;
    return leftEnabled - rightEnabled;
  });
  for (const instance of ranked) {
    const status = statusByInstance.get(instance.instanceId);
    if (status) return status;
  }
  return undefined;
}

/**
 * 按驱动聚合成引擎台账行。
 *
 * 驱动集合 = 运行时台账 ∪ 实例的有效驱动：只有台账没有实例的驱动仍要出现
 * （刚登记完还没建账号的引擎必须看得见），只有实例没有台账的驱动也要出现
 * （尚未探测到二进制的引擎必须如实显示为未登记，而不是悄悄消失）。
 */
export function buildEngineLedger(input: {
  statuses: ProviderStatusSnapshot[];
  instances: ProviderInstanceView[];
  runtimes: ProviderRuntimeView[];
}): EngineLedgerRow[] {
  const { statuses, instances, runtimes } = input;
  const runtimeByDriver = new Map(
    runtimes.map((runtime) => [runtime.driver, runtime]),
  );
  const instancesByDriver = new Map<string, ProviderInstanceView[]>();
  for (const instance of instances) {
    const key = instanceEngineKey(instance);
    const bucket = instancesByDriver.get(key);
    if (bucket) bucket.push(instance);
    else instancesByDriver.set(key, [instance]);
  }

  const drivers = new Set<string>([
    ...runtimeByDriver.keys(),
    ...instancesByDriver.keys(),
  ]);

  const rows: EngineLedgerRow[] = Array.from(drivers).map((driver) => {
    const runtime = runtimeByDriver.get(driver);
    const owned = instancesByDriver.get(driver) ?? [];
    const status = representativeStatus(statuses, owned);
    const capabilities = status?.capabilities ?? {};
    const enabledInstances: EngineAccountChoice[] = owned
      .filter((instance) => instance.enabled)
      .map((instance) => ({
        instanceId: instance.instanceId,
        label:
          instance.displayName?.trim() ||
          instance.accountIdentifier?.trim() ||
          instance.instanceId,
        isDefault: Boolean(instance.isDefaultForDriver),
      }))
      .sort((left, right) => {
        if (left.isDefault !== right.isDefault) {
          return left.isDefault ? -1 : 1;
        }
        return left.label.localeCompare(right.label);
      });
    const defaultInstanceId =
      enabledInstances.find((item) => item.isDefault)?.instanceId ??
      enabledInstances[0]?.instanceId ??
      null;
    return {
      driver,
      brand: owned[0]
        ? resolveDisplayDriver({
            driver: owned[0].driver,
            runtimeDriver: owned[0].runtimeDriver,
          })
        : driver,
      label: accountBrandLabel(driver),
      source: runtime?.source ?? null,
      form: runtime?.form ?? null,
      binaryPath: runtime?.binaryPath ?? null,
      managedDir: runtime?.managedDir ?? null,
      version: runtime?.version ?? status?.version ?? null,
      launchArgs: runtime?.launchArgs ?? [],
      capabilities,
      probeState: capabilities.probe_state ?? "unprobed",
      probedVersion: status?.probed_version ?? null,
      installed: status?.installed ?? Boolean(runtime),
      accountCount: owned.length,
      enabledAccountCount: enabledInstances.length,
      instanceIds: owned.map((instance) => instance.instanceId),
      enabledInstances,
      defaultInstanceId,
    };
  });

  return rows.sort((left, right) => {
    if (left.label !== right.label) return left.label.localeCompare(right.label);
    return left.driver.localeCompare(right.driver);
  });
}

/** 二进制来源徽章文案。 */
export function engineOriginLabel(
  source: ProviderRuntimeSource | null,
  form: ProviderRuntimeForm | null,
): string {
  if (form === "custom_command") return "自定义命令";
  switch (source) {
    case "system_path":
      return "系统环境";
    case "managed":
      return "应用受管";
    default:
      return "未登记运行时";
  }
}
