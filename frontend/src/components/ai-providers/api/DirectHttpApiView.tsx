import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Globe2,
  LayoutGrid,
  List,
  Plus,
  RefreshCw,
  Sparkles,
} from "lucide-react";

import {
  accountUsageSourcesQueryOptions,
  providerInstancesQueryOptions,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../../app/query/providerQueries";
import type { AccountUsageSource } from "../../../types/agentProviders";
import { ConfirmDialog } from "../../common/ConfirmDialog";
import {
  DataToolbar,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarSearch,
  ToolbarViewToggle,
  type ToolbarViewOption,
} from "../../common/DataToolbar";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { RenderSafeScrollSurface } from "../../common/rendering/RenderSafeScrollSurface";
import { WorkspaceToolbarSlot } from "../../common/WorkspacePageShell";
import { EmptyState } from "../../foundation/EmptyState";
import { AppSkeleton } from "../../foundation/skeleton";
import { Button } from "../../ui/button";
import type { AccountItemProps } from "../../accounts/AccountAtomicParts";
import { AccountGridCard } from "../../accounts/AccountGridCard";
import { AccountListRow } from "../../accounts/AccountListRow";
import { toMessage } from "../../accounts/accountVerification";
import {
  accountStatusFilters,
  buildAccountRows,
  filterAccountRows,
  type AccountRow,
  type AccountStatusFilter,
  type AccountViewMode,
} from "../../accounts/accountsModel";
import { AccountInfoDialog } from "../../accounts/dialogs/AccountInfoDialog";
import { AccountModelsDialog } from "../../accounts/dialogs/AccountModelsDialog";
import { AccountRuntimeDialog } from "../../accounts/dialogs/AccountRuntimeDialog";
import { useAccountActions } from "../../accounts/useAccountActions";

const VIEW_OPTIONS: ToolbarViewOption<AccountViewMode>[] = [
  {
    icon: <LayoutGrid aria-hidden className="size-4" />,
    label: "卡片网格",
    value: "grid",
  },
  {
    icon: <List aria-hidden className="size-4" />,
    label: "紧凑列表",
    value: "list",
  },
];

export interface DirectHttpApiViewProps {
  focusInstanceId?: string | null;
  onAddEndpoint: () => void;
}

type DialogState = {
  kind: "models" | "runtime" | "info";
  instanceId: string;
};

/**
 * 「AI 接入 → API」一等视图（#532）：
 * 专注管理零本地二进制的 OpenAI 家族 Direct HTTP 端点，与 ACP 市场完全解耦。
 */
export function DirectHttpApiView({
  focusInstanceId = null,
  onAddEndpoint,
}: DirectHttpApiViewProps) {
  const statuses = useQuery(providerStatusesQueryOptions());
  const instances = useQuery(providerInstancesQueryOptions());
  const runtimes = useQuery(providerRuntimesQueryOptions());
  const usageSources = useQuery(accountUsageSourcesQueryOptions());
  const actions = useAccountActions();

  const [query, setQuery] = useState("");
  const [status, setStatus] = useState<AccountStatusFilter>("all");
  const [viewMode, setViewMode] = useState<AccountViewMode>("grid");
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<string | null>(null);

  useEffect(() => {
    if (!focusInstanceId) return;
    setDialog({ kind: "info", instanceId: focusInstanceId });
  }, [focusInstanceId]);

  const usageByInstance = useMemo(() => {
    const map = new Map<string, AccountUsageSource>();
    for (const source of usageSources.data ?? []) {
      map.set(source.instance_id, source);
    }
    return map;
  }, [usageSources.data]);

  const rows = useMemo(
    () =>
      buildAccountRows({
        statuses: statuses.data ?? [],
        instances: instances.data ?? [],
        runtimes: runtimes.data ?? [],
      }).filter((row) => row.brand === "direct_http"),
    [instances.data, runtimes.data, statuses.data],
  );

  const visibleRows = useMemo(
    () => filterAccountRows(rows, { query, status }),
    [query, rows, status],
  );

  const enabledIds = useMemo(
    () => visibleRows.filter((row) => row.enabled).map((row) => row.instanceId),
    [visibleRows],
  );

  const itemProps = useCallback(
    (row: AccountRow): AccountItemProps => ({
      busy: actions.busy.isMutating(row.instanceId),
      onOpenInfo: () => setDialog({ kind: "info", instanceId: row.instanceId }),
      onOpenModels: () =>
        setDialog({ kind: "models", instanceId: row.instanceId }),
      onOpenRuntime: () =>
        setDialog({ kind: "runtime", instanceId: row.instanceId }),
      onProbe: () => void actions.probe(row.instanceId),
      onRefreshQuota: () => void actions.refreshQuota(row.instanceId),
      onSetDefault: () => actions.setDefault(row.driver, row.instanceId),
      onToggleEnabled: () => actions.toggleEnabled(row.instanceId, row.enabled),
      probing: actions.busy.isProbing(row.instanceId),
      quotaRefreshing: actions.busy.isRefreshingQuota(row.instanceId),
      row,
      usage: usageByInstance.get(row.instanceId) ?? null,
    }),
    [actions, usageByInstance],
  );

  const statusItems: PillTabItem<AccountStatusFilter>[] =
    accountStatusFilters().map((item) => ({ id: item.id, label: item.label }));

  const loading =
    statuses.isLoading || instances.isLoading || runtimes.isLoading;
  const loadError = statuses.error ?? instances.error ?? runtimes.error;
  const dialogRow = dialog
    ? (rows.find((row) => row.instanceId === dialog.instanceId) ?? null)
    : null;

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <WorkspaceToolbarSlot>
        <DataToolbar
          actions={
            <>
              {enabledIds.length > 0 ? (
                <ToolbarActionButton
                  disabled={actions.busy.isBatchProbing()}
                  icon={
                    <Sparkles
                      aria-hidden
                      className={`size-4 ${actions.busy.isBatchProbing() ? "animate-pulse" : ""}`}
                    />
                  }
                  label="批量探活"
                  onClick={() =>
                    void actions.probeBatch({
                      instanceIds: enabledIds,
                      onlyAttention: status === "attention",
                    })
                  }
                  text="批量探活"
                />
              ) : null}
              <ToolbarActionButton
                icon={<RefreshCw aria-hidden className="size-4" />}
                label="刷新"
                onClick={() => void actions.invalidate()}
                text="刷新"
              />
              <ToolbarViewToggle
                ariaLabel="API 视图切换"
                onChange={setViewMode}
                options={VIEW_OPTIONS}
                value={viewMode}
              />
            </>
          }
          ariaLabel="Direct HTTP API 工具栏"
          leading={
            <>
              <ToolbarSearch
                ariaLabel="搜索 API 端点"
                onChange={(value) => setQuery(value)}
                placeholder="搜索端点名称 / 实例 ID"
                value={query}
              />
              <ToolbarCluster ariaLabel="状态筛选">
                <PillTabs<AccountStatusFilter>
                  activeId={status}
                  ariaLabel="API 端点状态筛选"
                  items={statusItems}
                  onSelect={(id) => setStatus(id)}
                  size="sm"
                />
              </ToolbarCluster>
            </>
          }
        />
      </WorkspaceToolbarSlot>

      {loading ? (
        <AppSkeleton label="Loading" layout="cards" />
      ) : loadError ? (
        <EmptyState
          description={toMessage(loadError)}
          icon={<Globe2 className="size-5" />}
          title="读取 Direct HTTP API 端点失败"
        />
      ) : rows.length === 0 ? (
        <EmptyState
          actions={
            <Button onClick={onAddEndpoint} size="sm" variant="default">
              <Plus aria-hidden className="mr-1.5 size-4" />
              添加 API 端点
            </Button>
          }
          description="尚未配置任何 OpenAI 家族 Direct HTTP 端点。零本地二进制，配置后即可直接用于无状态能力路由。"
          icon={<Globe2 className="size-5" />}
          title="暂无 API 端点"
        />
      ) : visibleRows.length === 0 ? (
        <EmptyState
          description="没有匹配当前筛选条件的 API 端点。"
          icon={<Globe2 className="size-5" />}
          title="没有匹配的端点"
        />
      ) : (
        <RenderSafeScrollSurface
          aria-label="Direct HTTP API 列表"
          className="min-h-0 flex-1 overflow-y-auto pr-1"
          scrollRole="primary"
          tabIndex={0}
        >
          {viewMode === "grid" ? (
            <div className="grid grid-cols-1 gap-3 xl:grid-cols-2 2xl:grid-cols-3">
              {visibleRows.map((row) => (
                <AccountGridCard key={row.instanceId} {...itemProps(row)} />
              ))}
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              {visibleRows.map((row) => (
                <AccountListRow key={row.instanceId} {...itemProps(row)} />
              ))}
            </div>
          )}
        </RenderSafeScrollSurface>
      )}

      {dialogRow && dialog?.kind === "models" ? (
        <AccountModelsDialog
          activeProbeTask={actions.nonVerifyTaskFor(dialogRow.instanceId)}
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onProbe={() => void actions.probe(dialogRow.instanceId)}
          onSaveCustomModels={(models) =>
            actions.saveCustomModels(dialogRow.instanceId, models)
          }
          onSavePreferences={(preferences) =>
            actions.savePreferences(dialogRow.instanceId, preferences)
          }
          onSetDefaultModel={(slug) =>
            void actions.saveRuntimeParams({
              instanceId: dialogRow.instanceId,
              binaryOverridePath: dialogRow.binaryOverridePath,
              launchArgs: dialogRow.launchArgs,
              defaultModel: slug,
              driverConfig: dialogRow.driverConfig,
            })
          }
          onVerifyModel={(model) =>
            void actions.verifyModel(dialogRow.instanceId, model)
          }
          probing={
            actions.busy.isProbing(dialogRow.instanceId) ||
            Boolean(actions.nonVerifyTaskFor(dialogRow.instanceId))
          }
          row={dialogRow}
          verificationResult={actions.verificationResultFor(
            dialogRow.instanceId,
          )}
          verifyTask={actions.verifyTaskFor(dialogRow.instanceId)}
          verifying={
            actions.busy.isVerifying(dialogRow.instanceId) ||
            Boolean(actions.verifyTaskFor(dialogRow.instanceId))
          }
        />
      ) : null}

      {dialogRow && dialog?.kind === "runtime" ? (
        <AccountRuntimeDialog
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onSaveAndProbe={(input) => void actions.saveAndProbe(input)}
          onSaveEnvVars={(vars) =>
            actions.saveEnvVars(dialogRow.instanceId, vars)
          }
          onSaveRuntimeParams={(input) => void actions.saveRuntimeParams(input)}
          row={dialogRow}
        />
      ) : null}

      {dialogRow && dialog?.kind === "info" ? (
        <AccountInfoDialog
          activeTask={actions.nonVerifyTaskFor(dialogRow.instanceId)}
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onRefreshQuota={() => void actions.refreshQuota(dialogRow.instanceId)}
          onRequestDelete={() => setDeleteTarget(dialogRow.instanceId)}
          onSaveIdentity={(input) => actions.saveIdentity(input)}
          quotaRefreshing={actions.busy.isRefreshingQuota(dialogRow.instanceId)}
          row={dialogRow}
          usage={usageByInstance.get(dialogRow.instanceId) ?? null}
        />
      ) : null}

      <ConfirmDialog
        busy={deleteTarget !== null && actions.busy.isDeleting(deleteTarget)}
        confirmLabel="确认删除"
        layer="top"
        message="将物理删除该 API 端点及其 0600 密钥文件，操作不可撤销。"
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => {
          const target = deleteTarget;
          if (!target) return;
          setDeleteTarget(null);
          setDialog((current) =>
            current?.instanceId === target ? null : current,
          );
          actions.remove(target);
        }}
        open={deleteTarget !== null}
        title="删除 API 端点"
        tone="danger"
      />
    </div>
  );
}
