import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ChevronRight,
  Cpu,
  Loader2,
  Plus,
  RefreshCw,
  ServerCog,
} from "lucide-react";

import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import {
  providerInstancesQueryOptions,
  providerKeys,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../app/query/providerQueries";
import { notify } from "../../store/notifications/notificationStore";
import {
  checkProviderRuntime,
  registerCustomProviderRuntime,
} from "../../services/agentProviders";
import { abbreviateHomePath } from "../../utils/path";
import { AppBrandBadge } from "../apps/AppBrandBadge";
import { PageMetrics } from "../common/PageMetrics";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { AppSkeleton } from "../foundation/skeleton";
import { TruncatedText } from "../foundation/TruncatedText";
import { Badge } from "../foundation/Badge";
import { ResizableColumns } from "../layout/ResizableColumns";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import { Button } from "../ui/button";
import { SimpleSelect } from "../ui/select";
import type {
  CapabilityProbeState,
  ProviderCapabilities,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import type { TaskView } from "../../types/taskCenter";
import { CustomAcpCommandDialog } from "./CustomAcpCommandDialog";
import { RuntimeCapabilityMatrix } from "./RuntimeCapabilityMatrix";
import {
  buildEngineLedger,
  engineOriginLabel,
  type EngineLedgerRow,
} from "./engineLedgerModel";
import {
  formatTaskStageSummary,
  useProviderTaskProgress,
} from "./useProviderTaskProgress";

export interface RuntimeEngineLedgerViewProps {
  /** 双向深链：引擎台账 → 一级「账号」并过滤到对应品牌。 */
  onOpenAccounts?: (target: {
    brand?: string | null;
    instanceId?: string | null;
  }) => void;
}

function toMessage(cause: unknown): string {
  if (typeof cause === "string") return cause;
  if (cause instanceof Error) return cause.message;
  return "操作失败，请稍后重试。";
}

/**
 * 「已装运行时」引擎台账（工单 417 瘦身）。
 *
 * 每类驱动恰好一行：二进制来源、可执行路径、当前版本、工单 404 协议能力真值矩阵、
 * 引擎级默认启动参数，以及该引擎下已启用的账号数。账号级凭据 / 模型偏好 /
 * 敏感环境变量 / 实例级启动参数全部归一级「账号」工作区，这里不再出现第二套实例表单。
 */
export function RuntimeEngineLedgerView({
  onOpenAccounts,
}: RuntimeEngineLedgerViewProps) {
  const queryClient = useQueryClient();
  const statuses = useQuery(providerStatusesQueryOptions());
  const instances = useQuery(providerInstancesQueryOptions());
  const runtimes = useQuery(providerRuntimesQueryOptions());

  const [selectedDriver, setSelectedDriver] = useState<string | null>(null);
  const [selectedAccountByDriver, setSelectedAccountByDriver] = useState<
    Record<string, string>
  >({});
  const [probingInstanceId, setProbingInstanceId] = useState<string | null>(
    null,
  );
  const [dialogOpen, setDialogOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const { activeProviderTasks, trackSubmittedTask } = useProviderTaskProgress();

  useEffect(() => {
    const clear = () => setProbingInstanceId(null);
    const u1 = taskInvalidationRegistry.register("providerops", clear);
    const u2 = taskInvalidationRegistry.register("provider/ops", clear);
    return () => {
      u1();
      u2();
    };
  }, []);

  const rows = useMemo(
    () =>
      buildEngineLedger({
        statuses: statuses.data ?? [],
        instances: instances.data ?? [],
        runtimes: runtimes.data ?? [],
      }),
    [statuses.data, instances.data, runtimes.data],
  );

  const activeRow: EngineLedgerRow | null =
    rows.find((row) => row.driver === selectedDriver) ?? rows[0] ?? null;

  const invalidate = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: providerKeys.root() });
  }, [queryClient]);

  const handleRegisterCustom = useCallback(
    async (input: {
      args: string[];
      displayName: string;
      executable: string;
    }) => {
      setBusy(true);
      try {
        const created = await registerCustomProviderRuntime(input);
        await invalidate();
        setSelectedDriver(created.runtimeDriver ?? created.driver);
        setDialogOpen(false);
        notify.success(`已登记「${input.displayName}」。`, {
          dedupeKey: "runtime:ledger:register-custom",
        });
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: "runtime:ledger:register-custom:error",
        });
      } finally {
        setBusy(false);
      }
    },
    [invalidate],
  );

  const handleProbeEngineAccount = useCallback(
    async (instanceId: string) => {
      setProbingInstanceId(instanceId);
      try {
        const task = await checkProviderRuntime(instanceId);
        trackSubmittedTask(`probe:${instanceId}`, task);
      } catch (cause) {
        setProbingInstanceId(null);
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:ledger:probe:${instanceId}:error`,
        });
      }
    },
    [trackSubmittedTask],
  );

  const loading =
    statuses.isLoading || instances.isLoading || runtimes.isLoading;
  const loadError = statuses.error ?? instances.error ?? runtimes.error;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 items-center justify-between gap-3">
        <PageMetrics
          metrics={[
            { label: "引擎", value: rows.length },
            {
              label: "已装",
              value: rows.filter((row) => row.installed).length,
            },
            {
              label: "启用账号",
              value: rows.reduce((sum, row) => sum + row.enabledAccountCount, 0),
            },
          ]}
        />
        <div className="flex items-center gap-2">
          <Button
            onClick={() => void invalidate()}
            size="sm"
            variant="outline"
          >
            <RefreshCw aria-hidden className="mr-1.5 size-4" />
            刷新
          </Button>
          <Button onClick={() => setDialogOpen(true)} size="sm" variant="default">
            <Plus aria-hidden className="mr-1.5 size-4" />
            添加本地自定义 ACP 命令
          </Button>
        </div>
      </div>

      {loading ? (
        <AppSkeleton label="Loading" layout="columns" />
      ) : loadError ? (
        <EmptyState
          description={toMessage(loadError)}
          icon={<ServerCog className="size-5" />}
          title="读取引擎台账失败"
        />
      ) : rows.length === 0 ? (
        <EmptyState
          description="控制面里还没有登记任何引擎。"
          icon={<Cpu className="size-5" />}
          title="暂无引擎"
        />
      ) : (
        <ResizableColumns
          ariaLabel="已装运行时引擎台账"
          className="min-h-0 flex-1"
          columns={[{ defaultWeight: 40 }, { defaultWeight: 60 }]}
          minimumWidth={720}
          storageKey="runtime.ledger.columns"
        >
          <RenderSafeScrollSurface
            className="flex h-full min-h-0 flex-col gap-1.5 overflow-y-auto pr-1"
            scrollRole="local"
          >
            {rows.map((row) => (
              <EngineLedgerListRow
                active={row.driver === activeRow?.driver}
                key={row.driver}
                onSelect={() => setSelectedDriver(row.driver)}
                row={row}
              />
            ))}
          </RenderSafeScrollSurface>
          {activeRow ? (() => {
            const preferredId = selectedAccountByDriver[activeRow.driver];
            const probeInstanceId = activeRow.enabledInstances.some(
              (item) => item.instanceId === preferredId,
            )
              ? preferredId!
              : activeRow.defaultInstanceId;
            const selectedStatus = probeInstanceId
              ? ((statuses.data ?? []).find(
                  (status) => status.instance_id === probeInstanceId,
                ) ?? null)
              : null;
            const probeTask = probeInstanceId
              ? (activeProviderTasks.find((task) => {
                  const raw = (task.metadata ??
                    task.stages?.find((stage) => stage.metadata)?.metadata ??
                    {}) as Record<string, unknown>;
                  const action =
                    typeof raw.action === "string" ? raw.action : undefined;
                  const instanceId =
                    typeof raw.instanceId === "string"
                      ? raw.instanceId
                      : undefined;
                  return (
                    instanceId === probeInstanceId &&
                    (action === "probe" || !action)
                  );
                }) ?? null)
              : null;
            return (
              <EngineLedgerDetail
                onOpenAccounts={onOpenAccounts}
                onProbe={(instanceId) => void handleProbeEngineAccount(instanceId)}
                onSelectProbeInstance={(driver, instanceId) =>
                  setSelectedAccountByDriver((prev) => ({
                    ...prev,
                    [driver]: instanceId,
                  }))
                }
                probeInstanceId={probeInstanceId}
                probeTask={probeTask}
                probing={
                  Boolean(probeInstanceId) &&
                  (probingInstanceId === probeInstanceId || Boolean(probeTask))
                }
                row={activeRow}
                selectedStatus={selectedStatus}
              />
            );
          })() : (
            <EmptyState title="选择一个引擎查看详情" />
          )}
        </ResizableColumns>
      )}

      <CustomAcpCommandDialog
        busy={busy}
        onClose={() => setDialogOpen(false)}
        onSubmit={(input) => void handleRegisterCustom(input)}
        open={dialogOpen}
      />
    </div>
  );
}

function EngineLedgerListRow({
  active,
  onSelect,
  row,
}: {
  active: boolean;
  onSelect: () => void;
  row: EngineLedgerRow;
}) {
  return (
    <Button
      aria-current={active ? "true" : undefined}
      className={
        active
          ? "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border border-theme-nav-active-border bg-theme-nav-active px-3 py-2.5 text-left font-normal text-theme-nav-active-fg shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] hover:bg-theme-nav-active"
          : "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border border-transparent px-3 py-2.5 text-left font-normal text-on-surface transition-all hover:border-theme-control-border hover:bg-theme-nav-hover"
      }
      onClick={onSelect}
      type="button"
      variant="ghost"
    >
      <AppBrandBadge
        appKind={row.brand}
        className="size-9 shrink-0 rounded-xl"
        displayName={row.label}
        iconClassName="size-5"
      />
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <TruncatedText className="text-body-sm font-semibold">
            {row.label}
          </TruncatedText>
          <Badge tone="neutral">
            {engineOriginLabel(row.source, row.form)}
          </Badge>
        </span>
        <span className="mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
          <TruncatedText className="max-w-40">
            {row.version ?? "版本未知"}
          </TruncatedText>
          <Badge tone={row.enabledAccountCount > 0 ? "create" : "neutral"}>
            启用账号 {row.enabledAccountCount}
          </Badge>
        </span>
      </span>
      <ChevronRight
        aria-hidden
        className="size-4 shrink-0 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
      />
    </Button>
  );
}

function EngineLedgerDetail({
  onOpenAccounts,
  onProbe,
  onSelectProbeInstance,
  probeInstanceId,
  probeTask,
  probing,
  row,
  selectedStatus,
}: {
  onOpenAccounts?: RuntimeEngineLedgerViewProps["onOpenAccounts"];
  onProbe: (instanceId: string) => void;
  onSelectProbeInstance: (driver: string, instanceId: string) => void;
  probeInstanceId: string | null;
  probeTask: TaskView | null;
  probing: boolean;
  row: EngineLedgerRow;
  selectedStatus: ProviderStatusSnapshot | null;
}) {
  const displayCapabilities: ProviderCapabilities =
    selectedStatus?.capabilities ?? row.capabilities;
  const displayProbeState: CapabilityProbeState =
    selectedStatus?.capabilities?.probe_state ??
    (selectedStatus ? "unprobed" : row.probeState);
  const displayProbedVersion: string | null = selectedStatus
    ? (selectedStatus.probed_version ?? null)
    : row.probedVersion;
  const accountOptions = row.enabledInstances.map((item) => ({
    value: item.instanceId,
    label: item.isDefault ? `${item.label}（默认）` : item.label,
  }));
  return (
    <RenderSafeScrollSurface
      className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto pr-1"
      scrollRole="primary"
    >
      <Panel className="shrink-0" padding="md">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <AppBrandBadge
            appKind={row.brand}
            className="size-9 shrink-0 rounded-xl"
            displayName={row.label}
            iconClassName="size-5"
          />
          <TruncatedText className="text-body-md font-semibold text-on-surface">
            {row.label}
          </TruncatedText>
          <Badge tone="neutral">
            {engineOriginLabel(row.source, row.form)}
          </Badge>
          <Badge tone={row.installed ? "create" : "neutral"}>
            {row.installed ? "已安装" : "未探测到二进制"}
          </Badge>
        </div>

        <dl className="mt-3 grid gap-1.5 text-body-sm">
          <EngineFact
            label="可执行文件"
            value={row.binaryPath ? abbreviateHomePath(row.binaryPath) : null}
          />
          <EngineFact
            label="受管目录"
            value={row.managedDir ? abbreviateHomePath(row.managedDir) : null}
          />
          <EngineFact label="当前版本" value={row.version} />
          <EngineFact
            label="默认启动参数"
            value={row.launchArgs.length > 0 ? row.launchArgs.join(" ") : null}
          />
          <EngineFact
            label="关联账号"
            value={`${row.enabledAccountCount} 个已启用 / 共 ${row.accountCount} 个`}
          />
        </dl>

        {onOpenAccounts ? (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button
              onClick={() => onOpenAccounts({ brand: row.brand })}
              size="sm"
              variant="default"
            >
              在「账号」中查看该引擎
            </Button>
            {row.instanceIds.length === 1 ? (
              <Button
                onClick={() =>
                  onOpenAccounts({
                    brand: row.brand,
                    instanceId: row.instanceIds[0],
                  })
                }
                size="sm"
                variant="outline"
              >
                定位唯一账号
              </Button>
            ) : null}
          </div>
        ) : null}
      </Panel>

      <Panel className="shrink-0" padding="md">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 className="text-label-caps uppercase text-on-surface-variant">
              就地探活
            </h3>
            <p className="mt-0.5 text-label-caps text-on-surface-variant">
              使用选定已启用账号的凭据就地发起一次握手与能力/模型刷新，默认选中该引擎默认账号。
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {accountOptions.length > 0 && probeInstanceId ? (
              <div className="min-w-48">
                <SimpleSelect
                  ariaLabel="选择探活账号"
                  disabled={probing}
                  onChange={(value) => onSelectProbeInstance(row.driver, value)}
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
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <RefreshCw aria-hidden className="mr-1.5 size-4" />
              )}
              立即探活
            </Button>
          </div>
        </div>

        {!probeInstanceId ? (
          <p className="mt-2 text-label-caps text-on-surface-variant">
            当前引擎没有已启用账号，无法发起探活；请先在「账号」中启用或新增一个账号。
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
    </RenderSafeScrollSurface>
  );
}

function EngineFact({
  label,
  value,
}: {
  label: string;
  value: string | null;
}) {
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
