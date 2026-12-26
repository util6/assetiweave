/**
 * 「AI 接入 → ACP」合并视图纯数据整形（工单 532）。
 *
 * 将控制面已装引擎台账（`buildEngineLedger`）与官方 ACP 市场目录（`AcpMarketCatalogView`）
 * 融合成单一 `AcpProviderRow` 模型：
 * - 硬排除 `direct_http`（零本地二进制，归属「AI 接入 → API」）。
 * - 保留手动登记的自定义 ACP 命令（`custom_command`）为一等条目。
 * - 默认优先展示已安装引擎，防止几十个未安装市场条目淹没本机环境。
 */
import type {
  AcpMarketEntryView,
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../../types/agentProviders";
import {
  buildEngineLedger,
  type EngineLedgerRow,
} from "../../runtime/engineLedgerModel";
import {
  isMarketEntryUpdatable,
  type MarketDistributionFilter,
} from "../../runtime/market/runtimeMarketModel";
import type { AcpStatusFilter } from "../../../store/ui/appUiStore";

export interface AcpProviderRow {
  /** 列表稳定键（市场条目 ID 或自定义引擎驱动键）。 */
  id: string;
  /** 关联运行时台账的驱动键。 */
  driver: string;
  /** 展示用品牌键。 */
  brand: string;
  name: string;
  description: string;
  installed: boolean;
  isCoreEngine: boolean;
  isCustomCommand: boolean;
  managed: boolean;
  updatable: boolean;
  version: string | null;
  market: AcpMarketEntryView | null;
  ledger: EngineLedgerRow | null;
}

export interface AcpProviderFilter {
  status: AcpStatusFilter;
  distribution: MarketDistributionFilter;
  updatesOnly: boolean;
  query: string;
}

function isDirectHttpDriver(driver: string | null | undefined): boolean {
  return driver === "direct_http";
}

export function buildAcpProviderRows(input: {
  catalogEntries: AcpMarketEntryView[];
  statuses: ProviderStatusSnapshot[];
  instances: ProviderInstanceView[];
  runtimes: ProviderRuntimeView[];
}): AcpProviderRow[] {
  const nonHttpInstances = input.instances.filter(
    (item) =>
      !isDirectHttpDriver(item.driver) &&
      !isDirectHttpDriver(item.runtimeDriver),
  );
  const nonHttpInstanceIds = new Set(
    nonHttpInstances.map((item) => item.instanceId),
  );
  const nonHttpStatuses = input.statuses.filter(
    (item) =>
      !isDirectHttpDriver(item.driver) &&
      (nonHttpInstanceIds.size === 0 ||
        nonHttpInstanceIds.has(item.instance_id)),
  );
  const nonHttpRuntimes = input.runtimes.filter(
    (item) => !isDirectHttpDriver(item.driver),
  );

  const ledgerRows = buildEngineLedger({
    statuses: nonHttpStatuses,
    instances: nonHttpInstances,
    runtimes: nonHttpRuntimes,
  });

  const ledgerByDriver = new Map<string, EngineLedgerRow>(
    ledgerRows.map((row) => [row.driver, row]),
  );
  const matchedDrivers = new Set<string>();

  const rows: AcpProviderRow[] = [];

  for (const entry of input.catalogEntries) {
    if (
      isDirectHttpDriver(entry.builtinDriver) ||
      isDirectHttpDriver(entry.id)
    ) {
      continue;
    }
    const driver = entry.builtinDriver ?? entry.id;
    const ledger = ledgerByDriver.get(driver) ?? null;
    if (ledger) matchedDrivers.add(driver);
    const installed = Boolean(entry.installed || ledger?.installed);
    rows.push({
      id: entry.id,
      driver,
      brand: ledger?.brand ?? entry.builtinDriver ?? entry.id,
      name: entry.name,
      description: entry.description,
      installed,
      isCoreEngine: entry.catalogTier === "first_class",
      isCustomCommand: ledger?.form === "custom_command",
      managed: entry.managed,
      updatable: isMarketEntryUpdatable(entry),
      version: ledger?.version ?? entry.localVersion ?? entry.version ?? null,
      market: entry,
      ledger,
    });
  }

  // 把未出现在市场目录中的本地运行时（例如 custom_command 或离线台账项）并入同一清单。
  for (const ledger of ledgerRows) {
    if (matchedDrivers.has(ledger.driver)) continue;
    rows.push({
      id: ledger.driver,
      driver: ledger.driver,
      brand: ledger.brand,
      name: ledger.label,
      description:
        ledger.form === "custom_command"
          ? "手动登记的本地自定义 ACP 命令"
          : "本机已探测到的外部引擎运行时",
      installed: ledger.installed,
      isCoreEngine: false,
      isCustomCommand: ledger.form === "custom_command",
      managed: ledger.source === "managed",
      updatable: false,
      version: ledger.version,
      market: null,
      ledger,
    });
  }

  return rows;
}

export function filterAcpProviderRows(
  rows: AcpProviderRow[],
  filter: AcpProviderFilter,
): AcpProviderRow[] {
  const q = filter.query.trim().toLowerCase();
  return rows.filter((row) => {
    if (filter.status === "installed" && !row.installed) return false;
    if (filter.status === "custom" && !row.isCustomCommand) return false;
    if (filter.updatesOnly && !row.updatable) return false;
    if (filter.distribution !== "all") {
      const dists = row.market?.distributions ?? [];
      if (!dists.some((dist) => dist.kind === filter.distribution)) {
        return false;
      }
    }
    if (!q) return true;
    return (
      row.id.toLowerCase().includes(q) ||
      row.driver.toLowerCase().includes(q) ||
      row.name.toLowerCase().includes(q) ||
      row.description.toLowerCase().includes(q)
    );
  });
}

export function partitionAcpProviderRows(rows: AcpProviderRow[]): {
  installedCore: AcpProviderRow[];
  installedOther: AcpProviderRow[];
  registryAvailable: AcpProviderRow[];
} {
  const installedCore: AcpProviderRow[] = [];
  const installedOther: AcpProviderRow[] = [];
  const registryAvailable: AcpProviderRow[] = [];

  for (const row of rows) {
    if (row.installed && row.isCoreEngine) {
      installedCore.push(row);
    } else if (row.installed) {
      installedOther.push(row);
    } else {
      registryAvailable.push(row);
    }
  }

  return { installedCore, installedOther, registryAvailable };
}
