/**
 * 「ACP 市场」视图的纯数据整形与诊断格式化（Issue 380）。
 */
import type {
  AcpDistributionKind,
  AcpDistributionView,
  AcpMarketCatalogView,
  AcpMarketEntryView,
  AcpMarketSourceState,
  AcpMarketUpdateStatus,
  ProviderRuntimeForm,
} from "../../../types/agentProviders";
import {
  updateBadgeLabel,
  updateBadgeTone,
  type HealthTone,
  type UpdateBadge,
} from "../runtimeModel";

export type MarketDistributionFilter = "all" | AcpDistributionKind;

export function distributionLabel(kind: AcpDistributionKind): string {
  switch (kind) {
    case "binary_archive":
      return "二进制包";
    case "npx":
      return "npx";
    case "uvx":
      return "uvx";
    default:
      return kind;
  }
}

export function marketSourceLabel(source: AcpMarketSourceState): string {
  switch (source) {
    case "remote":
      return "在线注册表";
    case "revalidated":
      return "在线校验（304 最新）";
    case "cached_offline":
      return "离线本地缓存";
    case "builtin_fallback":
      return "离线内置快照";
    default:
      return source;
  }
}

export function isDistributionUsable(dist: AcpDistributionView): boolean {
  if (dist.kind === "binary_archive") {
    return dist.platformMatched && Boolean(dist.command);
  }
  return Boolean(dist.package);
}

export function usableDistributions(
  entry: AcpMarketEntryView,
): AcpDistributionView[] {
  return entry.distributions.filter(isDistributionUsable);
}

export function toAcpDistributionKind(
  form: ProviderRuntimeForm | null | undefined,
): AcpDistributionKind | null {
  if (form === "binary_archive" || form === "npx" || form === "uvx") {
    return form;
  }
  return null;
}

export function pickPreferredDistribution(
  entry: AcpMarketEntryView,
  explicit?: AcpDistributionKind | null,
): AcpDistributionKind | null {
  const usable = usableDistributions(entry);
  if (explicit && usable.some((item) => item.kind === explicit)) {
    return explicit;
  }
  const installedKind = toAcpDistributionKind(entry.installedForm);
  if (installedKind && usable.some((item) => item.kind === installedKind)) {
    return installedKind;
  }
  const order: AcpDistributionKind[] = ["binary_archive", "npx", "uvx"];
  for (const kind of order) {
    if (usable.some((item) => item.kind === kind)) {
      return kind;
    }
  }
  return null;
}

export function marketUpdateToBadge(
  update: AcpMarketUpdateStatus | null | undefined,
  localVersion: string | null,
): UpdateBadge | null {
  if (!update) return null;
  switch (update.state) {
    case "upToDate":
      return { kind: "up_to_date", version: localVersion };
    case "updateAvailable":
      return { kind: "update_available", version: update.latest };
    case "aheadOfRemote":
      return { kind: "local_ahead", version: update.local };
    case "offline":
      return { kind: "offline_cache", version: localVersion };
    default:
      return null;
  }
}

export function marketEntryBadge(entry: AcpMarketEntryView): {
  label: string;
  tone: HealthTone;
} {
  if (!entry.installed) {
    return { label: "未安装", tone: "neutral" };
  }
  const badge = marketUpdateToBadge(entry.update, entry.localVersion);
  if (badge) {
    return {
      label: updateBadgeLabel(badge),
      tone: updateBadgeTone(badge),
    };
  }
  return { label: "已安装", tone: "create" };
}

export function isMarketEntryUpdatable(entry: AcpMarketEntryView): boolean {
  return entry.update?.state === "updateAvailable";
}

/**
 * 核心原生引擎分区：五大主力引擎恒定存在，其余全部归「官方 ACP 注册表」。
 *
 * 兼容旧投影：缺省 `catalogTier` 时按注册表条目处理，避免后端未升级时
 * 五大主力被悄悄塞进长尾分区。
 */
export function isCoreEngineEntry(entry: AcpMarketEntryView): boolean {
  return entry.catalogTier === "first_class";
}

export function partitionMarketEntries(entries: AcpMarketEntryView[]): {
  core: AcpMarketEntryView[];
  registry: AcpMarketEntryView[];
} {
  return {
    core: entries.filter(isCoreEngineEntry),
    registry: entries.filter((entry) => !isCoreEngineEntry(entry)),
  };
}

/** 核心引擎是否由应用受管交付（安装 / 升级 / 安全卸载）。 */
export function supportsManagedInstall(entry: AcpMarketEntryView): boolean {
  return entry.managedInstallSupported !== false;
}

export function filterMarketEntries(
  entries: AcpMarketEntryView[],
  filter: {
    query: string;
    distribution: MarketDistributionFilter;
    updatesOnly: boolean;
  },
): AcpMarketEntryView[] {
  const q = filter.query.trim().toLowerCase();
  return entries.filter((entry) => {
    if (filter.updatesOnly && !isMarketEntryUpdatable(entry)) {
      return false;
    }
    if (
      filter.distribution !== "all" &&
      !entry.distributions.some((dist) => dist.kind === filter.distribution)
    ) {
      return false;
    }
    if (!q) return true;
    return (
      entry.id.toLowerCase().includes(q) ||
      entry.name.toLowerCase().includes(q) ||
      entry.description.toLowerCase().includes(q)
    );
  });
}

export function formatMarketTimestamp(value: string | null): string {
  if (!value) return "尚未联网刷新";
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return value;
  return parsed.toLocaleString();
}

export function formatOfflineSourceTooltip(
  catalog: AcpMarketCatalogView,
): string | null {
  if (
    !catalog.offline &&
    catalog.source !== "cached_offline" &&
    catalog.source !== "builtin_fallback"
  ) {
    return null;
  }
  if (catalog.source === "cached_offline") {
    return `当前展示离线本地缓存（缓存时间：${formatMarketTimestamp(catalog.cachedAt)}），点「刷新目录」可联网核验最新版本。`;
  }
  return "当前展示随包内置的 ACP 快照（离线兜底），点「刷新目录」可联网拉取完整在线注册表。";
}

export function formatDegradedCatalogNotice(
  catalog: AcpMarketCatalogView,
): string | null {
  const notice = catalog.notice?.trim();
  if (!notice) return null;
  return `当前处于降级缓存态：${notice}`;
}

/**
 * 将后端或业务层抛出的原始错误（包含英文错误码/提示）规整为清晰的中文/双语结构化诊断。
 */
export function formatRuntimeDiagnostic(cause: unknown): string {
  const raw =
    typeof cause === "string"
      ? cause
      : cause instanceof Error
        ? cause.message
        : "操作失败，请稍后重试。";

  if (
    raw.includes("runtime_active_sessions") ||
    raw.includes("active session")
  ) {
    if (raw.includes("活跃会话租约占用")) return raw;
    return `活跃会话租约占用，已安全拦截卸载。请等待或关闭正在使用该运行时的会话后再重试。(${raw})`;
  }
  if (raw.includes("runtime_host_missing") || raw.includes("is required on this host")) {
    if (raw.includes("宿主缺少")) return raw;
    return `宿主缺少所需的包运行器（npx 或 uvx），无法准备受管环境。请安装对应运行器或切换为「二进制包」分发形态。(${raw})`;
  }
  if (raw.includes("runtime_in_use") || raw.includes("enabled instance")) {
    if (raw.includes("已启用实例")) return raw;
    return `运行时仍被已启用的实例占用，请先停用关联实例后再卸载。(${raw})`;
  }
  if (raw.includes("runtime_manual_only") || raw.includes("manually maintained")) {
    if (raw.includes("手动或系统环境")) return raw;
    return `该运行时属于系统环境或手动自定义命令，应用不会自动升级或删除外部文件。(${raw})`;
  }
  if (raw.includes("maintenance_busy") || raw.includes("already running")) {
    if (raw.includes("单飞锁冲突")) return raw;
    return `目标运行时正在执行维护操作，请等待当前任务完成后再试。(${raw})`;
  }
  return raw;
}
