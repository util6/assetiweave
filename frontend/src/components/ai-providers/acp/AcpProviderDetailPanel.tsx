import {
  ArrowUpCircle,
  CheckCircle2,
  Download,
  GitBranch,
  Globe2,
  Loader2,
  RefreshCw,
  Store,
  Trash2,
} from "lucide-react";
import { useRef, useState } from "react";
import { useRafScrollReporter } from "../../../hooks/useRafScrollReporter";
import { useAiProvidersUiStore } from "../../../store/ui/aiProvidersUiStore";
import type {
  AcpDistributionKind,
  CapabilityProbeState,
  ProviderCapabilities,
  ProviderStatusSnapshot,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { abbreviateHomePath } from "../../../utils/path";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { useCollapsibleHeader } from "../../common/CollapsibleHeader";
import { ColumnPanel } from "../../common/ColumnPanel";
import { useRestoredScrollTop } from "../../common/rendering";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { SimpleSelect } from "../../ui/select";
import { RuntimeCapabilityMatrix } from "../../runtime/RuntimeCapabilityMatrix";
import { engineOriginLabel } from "../../runtime/engineLedgerModel";
import { formatTaskStageSummary } from "../../runtime/useProviderTaskProgress";
import {
  distributionLabel,
  isDistributionUsable,
  isMarketEntryUpdatable,
  marketEntryBadge,
  pickPreferredDistribution,
  supportsManagedInstall,
  toAcpDistributionKind,
  usableDistributions,
} from "../../runtime/market/runtimeMarketModel";
import type { AcpProviderRow } from "./acpProvidersModel";

export interface AcpProviderDetailPanelProps {
  row: AcpProviderRow;
  activeTask: TaskView | null;
  checkingMarket: boolean;
  probeInstanceId: string | null;
  probeTask: TaskView | null;
  probing: boolean;
  selectedStatus: ProviderStatusSnapshot | null;
  onSelectProbeInstance: (driver: string, instanceId: string) => void;
  onProbe: (instanceId: string) => void;
  onCheckUpdate: () => void;
  onInstall: (distribution: AcpDistributionKind) => void;
  onUpgrade: (distribution: AcpDistributionKind) => void;
  onRequestUninstall: () => void;
  onOpenAccounts: (target: {
    brand?: string | null;
    instanceId?: string | null;
  }) => void;
}

/**
 * 「AI 接入 → ACP」右侧详情面板（工单 532）：
 * - 已安装项：路径、默认参数、关联账号、就地选账号探活、完整能力真值矩阵与受管维护动作；
 * - 未安装项：简洁市场元数据、分发形态切换与一键安装（不渲染空白能力矩阵）。
 */
export function AcpProviderDetailPanel({
  row,
  activeTask,
  checkingMarket,
  probeInstanceId,
  probeTask,
  probing,
  selectedStatus,
  onSelectProbeInstance,
  onProbe,
  onCheckUpdate,
  onInstall,
  onUpgrade,
  onRequestUninstall,
  onOpenAccounts,
}: AcpProviderDetailPanelProps) {
  const entry = row.market;
  const ledger = row.ledger;
  const collapsible = useCollapsibleHeader();
  const detailScrollRef = useRef<HTMLDivElement | null>(null);
  const setAcpDetailScrollTop = useAiProvidersUiStore(
    (state) => state.setAcpDetailScrollTop,
  );
  const [initialDetailScrollTop] = useState(
    () => useAiProvidersUiStore.getState().acp.detailScrollTop,
  );
  const reportDetailScrollTop = useRafScrollReporter(setAcpDetailScrollTop);
  useRestoredScrollTop({
    collapsible,
    ready: Boolean(row),
    resetKey: row.id,
    scrollElementRef: detailScrollRef,
    targetScrollTop: initialDetailScrollTop,
    virtualized: false,
  });

  const usable = entry ? usableDistributions(entry) : [];
  const defaultDist = entry ? pickPreferredDistribution(entry) : null;
  const [selectedDist, setSelectedDist] = useState<AcpDistributionKind | null>(
    defaultDist,
  );
  const effectiveDist =
    selectedDist && usable.some((dist) => dist.kind === selectedDist)
      ? selectedDist
      : defaultDist;

  const installedDistKind = entry
    ? toAcpDistributionKind(entry.installedForm)
    : null;
  const statusBadge = entry
    ? marketEntryBadge(entry)
    : {
        label: row.installed ? "已安装" : "未安装",
        tone: row.installed ? ("create" as const) : ("neutral" as const),
      };
  const updatable = entry ? isMarketEntryUpdatable(entry) : false;
  const targetLocked = activeTask !== null;
  const managedInstall = entry ? supportsManagedInstall(entry) : false;

  const displayCapabilities: ProviderCapabilities | undefined =
    selectedStatus?.capabilities ?? ledger?.capabilities;
  const displayProbeState: CapabilityProbeState =
    selectedStatus?.capabilities?.probe_state ??
    (selectedStatus ? "unprobed" : (ledger?.probeState ?? "unprobed"));
  const displayProbedVersion: string | null = selectedStatus
    ? (selectedStatus.probed_version ?? null)
    : (ledger?.probedVersion ?? null);
  const accountOptions = (ledger?.enabledInstances ?? []).map((item) => ({
    value: item.instanceId,
    label: item.isDefault ? `${item.label}（默认）` : item.label,
  }));

  return (
    <ColumnPanel
      badge={
        <Badge size="sm" tone={statusBadge.tone}>
          {statusBadge.label}
        </Badge>
      }
      icon={<Store size={16} />}
      onScroll={(event) => reportDetailScrollTop(event.currentTarget.scrollTop)}
      scrollRef={detailScrollRef}
      scrollRole="primary"
      title={row.name}
    >
      <div className="flex flex-col gap-3 p-3">
      <Panel className="shrink-0" padding="md">
        <div className="flex items-start gap-3">
          <AppBrandBadge
            appKind={row.brand}
            className="size-11 shrink-0 rounded-2xl"
            displayName={row.name}
            iconClassName="size-6"
          />
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <TruncatedText className="text-body-md font-semibold text-on-surface">
                {row.name}
              </TruncatedText>
              <Badge size="sm" tone={statusBadge.tone}>
                {statusBadge.label}
              </Badge>
              {ledger ? (
                <Badge size="sm" tone="neutral">
                  {engineOriginLabel(ledger.source, ledger.form)}
                </Badge>
              ) : null}
              {entry && !managedInstall ? (
                <Badge size="sm" tone={row.installed ? "create" : "neutral"}>
                  {row.installed ? "已探测到系统环境" : "未探测到二进制"}
                </Badge>
              ) : null}
            </div>
            <p className="mt-1 text-body-sm text-on-surface-variant">
              {row.description || "官方 ACP 注册表代理条目"}
            </p>
          </div>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-2 text-label-caps text-on-surface-variant">
          {entry?.version ? (
            <Badge tone="neutral">市场版本 v{entry.version}</Badge>
          ) : null}
          <Badge tone="neutral">
            本地版本{" "}
            {ledger?.version
              ? `v${ledger.version}`
              : entry?.localVersion
                ? `v${entry.localVersion}`
                : row.installed
                  ? "版本未知"
                  : "未安装"}
          </Badge>
          {installedDistKind ? (
            <Badge tone="neutral">
              当前形态 · {distributionLabel(installedDistKind)}
            </Badge>
          ) : null}
        </div>

        {entry &&
        (entry.repositoryUrl ||
          entry.websiteUrl ||
          entry.license ||
          entry.authors.length > 0) ? (
          <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-label-caps text-on-surface-variant">
            {entry.repositoryUrl ? (
              <a
                className="inline-flex items-center gap-1 hover:text-on-surface"
                href={entry.repositoryUrl}
                rel="noreferrer"
                target="_blank"
              >
                <GitBranch aria-hidden className="size-3.5" />
                仓库
              </a>
            ) : null}
            {entry.websiteUrl ? (
              <a
                className="inline-flex items-center gap-1 hover:text-on-surface"
                href={entry.websiteUrl}
                rel="noreferrer"
                target="_blank"
              >
                <Globe2 aria-hidden className="size-3.5" />
                官网
              </a>
            ) : null}
            {entry.license ? (
              entry.licenseUrl ? (
                <a
                  className="hover:text-on-surface"
                  href={entry.licenseUrl}
                  rel="noreferrer"
                  target="_blank"
                >
                  许可证 · {entry.license}
                </a>
              ) : (
                <span>许可证 · {entry.license}</span>
              )
            ) : null}
            {entry.authors.length > 0 ? (
              <span>作者 · {entry.authors.join("、")}</span>
            ) : null}
          </div>
        ) : null}

        {entry && managedInstall ? (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            {!row.installed ? (
              <Button
                disabled={targetLocked || !effectiveDist}
                onClick={() => effectiveDist && onInstall(effectiveDist)}
                size="sm"
                variant="default"
              >
                {targetLocked ? (
                  <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
                ) : (
                  <Download aria-hidden className="mr-1.5 size-4" />
                )}
                {effectiveDist
                  ? `安装（${distributionLabel(effectiveDist)}）`
                  : "当前平台无可用安装包"}
              </Button>
            ) : null}

            {row.installed && entry.managed && updatable ? (
              <Button
                disabled={targetLocked || !effectiveDist}
                onClick={() => effectiveDist && onUpgrade(effectiveDist)}
                size="sm"
                variant="default"
              >
                {targetLocked ? (
                  <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
                ) : (
                  <ArrowUpCircle aria-hidden className="mr-1.5 size-4" />
                )}
                升级到 v{entry.version}
              </Button>
            ) : null}

            <Button
              disabled={targetLocked || checkingMarket}
              onClick={onCheckUpdate}
              size="sm"
              variant="outline"
            >
              {checkingMarket ? (
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <RefreshCw aria-hidden className="mr-1.5 size-4" />
              )}
              检查更新
            </Button>

            {row.installed && entry.managed ? (
              <Button
                disabled={targetLocked}
                onClick={onRequestUninstall}
                size="sm"
                variant="destructive"
              >
                <Trash2 aria-hidden className="mr-1.5 size-4" />
                安全卸载
              </Button>
            ) : null}
          </div>
        ) : entry && !managedInstall ? (
          <div className="mt-4 flex flex-col gap-2">
            <p className="text-label-caps text-on-surface-variant">
              该引擎由官方安装器维护，应用只探测系统环境与本地版本，不会覆盖或删除其可执行文件。
            </p>
            {entry.installGuideUrl ? (
              <div>
                <a
                  className="inline-flex h-9 items-center gap-1.5 rounded-xl border border-theme-control-border/80 bg-theme-control/70 px-3 text-body-sm text-theme-control-fg transition-all hover:-translate-y-px"
                  href={entry.installGuideUrl}
                  rel="noreferrer"
                  target="_blank"
                >
                  <Globe2 aria-hidden className="size-4" />
                  官方安装指引
                </a>
              </div>
            ) : null}
          </div>
        ) : null}

        {activeTask ? (
          <div className="mt-3 rounded-xl border border-primary/30 bg-primary/10 px-3 py-2.5">
            <div className="flex items-center gap-2 text-body-sm font-medium text-primary">
              <Loader2 aria-hidden className="size-4 animate-spin" />
              <span>后台任务：{formatTaskStageSummary(activeTask)}</span>
            </div>
            {activeTask.stages.length > 0 ? (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {activeTask.stages.map((stage) => (
                  <Badge
                    key={stage.id}
                    tone={
                      stage.status === "succeeded"
                        ? "create"
                        : stage.status === "running"
                          ? "primary"
                          : stage.status === "failed"
                            ? "remove"
                            : "neutral"
                    }
                  >
                    {stage.name}
                  </Badge>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}
      </Panel>

      {row.installed && ledger ? (
        <>
          <Panel className="shrink-0" padding="md">
            <h3 className="text-label-caps uppercase text-on-surface-variant">
              本机运行时台账
            </h3>
            <dl className="mt-3 grid gap-1.5 text-body-sm">
              <EngineFact
                label="可执行文件"
                value={
                  ledger.binaryPath
                    ? abbreviateHomePath(ledger.binaryPath)
                    : null
                }
              />
              <EngineFact
                label="受管目录"
                value={
                  ledger.managedDir
                    ? abbreviateHomePath(ledger.managedDir)
                    : null
                }
              />
              <EngineFact
                label="默认启动参数"
                value={
                  ledger.launchArgs.length > 0
                    ? ledger.launchArgs.join(" ")
                    : null
                }
              />
              <EngineFact
                label="关联账号"
                value={`${ledger.enabledAccountCount} 个已启用 / 共 ${ledger.accountCount} 个`}
              />
            </dl>

            <div className="mt-4 flex flex-wrap items-center gap-2">
              <Button
                onClick={() => onOpenAccounts({ brand: ledger.brand })}
                size="sm"
                variant="outline"
              >
                在「账号凭证」中查看该引擎
              </Button>
              {ledger.instanceIds.length === 1 ? (
                <Button
                  onClick={() =>
                    onOpenAccounts({
                      brand: ledger.brand,
                      instanceId: ledger.instanceIds[0],
                    })
                  }
                  size="sm"
                  variant="ghost"
                >
                  定位唯一账号
                </Button>
              ) : null}
            </div>
          </Panel>

          <Panel className="shrink-0" padding="md">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h3 className="text-label-caps uppercase text-on-surface-variant">
                  就地探活
                </h3>
                <p className="mt-0.5 text-label-caps text-on-surface-variant">
                  使用选定已启用账号的凭据就地发起握手与能力/模型刷新。
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                {accountOptions.length > 0 && probeInstanceId ? (
                  <div className="min-w-48">
                    <SimpleSelect
                      ariaLabel="选择探活账号"
                      disabled={probing}
                      onChange={(value) =>
                        onSelectProbeInstance(ledger.driver, value)
                      }
                      options={accountOptions}
                      placeholder="选择探活账号"
                      size="sm"
                      value={probeInstanceId}
                    />
                  </div>
                ) : null}
                <Button
                  disabled={!probeInstanceId || probing}
                  onClick={() => {
                    if (probeInstanceId) onProbe(probeInstanceId);
                  }}
                  size="sm"
                  variant="default"
                >
                  {probing ? (
                    <Loader2
                      aria-hidden
                      className="mr-1.5 size-4 animate-spin"
                    />
                  ) : (
                    <RefreshCw aria-hidden className="mr-1.5 size-4" />
                  )}
                  立即探活
                </Button>
              </div>
            </div>

            {!probeInstanceId ? (
              <p className="mt-2 text-label-caps text-on-surface-variant">
                当前引擎没有已启用账号，无法发起探活；请先在「账号凭证」中启用或新增一个账号。
              </p>
            ) : null}

            {probeTask ? (
              <div className="mt-2 flex items-center gap-2 rounded-xl border border-primary/30 bg-primary/10 px-3 py-1.5 text-body-sm text-primary">
                <Loader2 aria-hidden className="size-3.5 animate-spin" />
                <span>后台探活：{formatTaskStageSummary(probeTask)}</span>
              </div>
            ) : null}
          </Panel>

          <RuntimeCapabilityMatrix
            capabilities={displayCapabilities}
            probeState={displayProbeState}
            probedVersion={displayProbedVersion}
          />
        </>
      ) : null}

      {entry && managedInstall ? (
        <Panel className="shrink-0" padding="md">
          <h3 className="text-label-caps uppercase text-on-surface-variant">
            分发形态与平台兼容性
          </h3>
          <p className="mt-1 text-label-caps text-on-surface-variant">
            支持按分发方式选择安装来源；安装后应用会在受管目录隔离落盘，并在卸载时校验活跃会话租约。
          </p>
          <div className="mt-3 flex flex-col gap-2">
            {entry.distributions.map((dist) => {
              const available = isDistributionUsable(dist);
              const selected = effectiveDist === dist.kind;
              return (
                <div
                  key={dist.kind}
                  className="flex items-center justify-between gap-3 rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2.5"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-body-sm font-semibold text-on-surface">
                        {distributionLabel(dist.kind)}
                      </span>
                      <Badge tone={available ? "create" : "neutral"}>
                        {available ? "当前平台可用" : "当前平台不可用"}
                      </Badge>
                    </div>
                    <div className="mt-1 text-label-caps text-on-surface-variant">
                      <TruncatedText className="font-mono">
                        {dist.package ?? dist.command ?? "—"}
                        {dist.args.length > 0 ? ` ${dist.args.join(" ")}` : ""}
                      </TruncatedText>
                    </div>
                  </div>
                  {available ? (
                    <Button
                      disabled={targetLocked}
                      onClick={() => setSelectedDist(dist.kind)}
                      size="sm"
                      variant={selected ? "default" : "outline"}
                    >
                      {selected ? (
                        <>
                          <CheckCircle2 aria-hidden className="mr-1 size-3.5" />
                          已选定
                        </>
                      ) : (
                        "选用此形态"
                      )}
                    </Button>
                  ) : null}
                </div>
              );
            })}
          </div>
        </Panel>
      ) : null}
      </div>
    </ColumnPanel>
  );
}

function EngineFact({ label, value }: { label: string; value: string | null }) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <dt className="w-28 shrink-0 text-on-surface-variant">{label}</dt>
      <dd className="min-w-0 flex-1">
        <TruncatedText className="font-mono text-label-caps">
          {value ?? "—"}
        </TruncatedText>
      </dd>
    </div>
  );
}
