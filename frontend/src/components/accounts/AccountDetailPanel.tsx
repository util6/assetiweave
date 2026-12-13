import { useMemo } from "react";
import { Loader2, Power, RefreshCw, Star, Trash2 } from "lucide-react";

import { Badge } from "../foundation/Badge";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { abbreviateHomePath } from "../../utils/path";
import type {
  AccountUsageSource,
  ModelVerificationResult,
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  UpdateProviderInstanceInput,
} from "../../types/agentProviders";
import type { TaskView } from "../../types/taskCenter";
import { formatTaskStageSummary } from "../runtime/useProviderTaskProgress";
import {
  healthLabel,
  healthTone,
} from "../runtime/runtimeModel";
import { authMethodLabel, storageLayoutLabel, type AccountRow } from "./accountsModel";
import { AccountIdentityPanel } from "./AccountIdentityPanel";
import { AccountEnvVarsPanel } from "./panels/AccountEnvVarsPanel";
import { AccountLaunchParamsPanel } from "./panels/AccountLaunchParamsPanel";
import { AccountModelManagerPanel } from "./panels/AccountModelManagerPanel";
import { AccountQuotaPanel } from "./quota/AccountQuotaPanel";

export interface AccountDetailPanelProps {
  activeTask?: TaskView | null;
  busy: boolean;
  onDelete: () => void;
  onProbe: () => void;
  onSaveEnvVars: (vars: ProviderEnvVarInput[]) => void;
  onSaveIdentity: (input: UpdateProviderInstanceInput) => void;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  onSaveRuntimeParams: (input: ProviderRuntimeParamsInput) => void;
  onSaveAndProbe: (input: ProviderRuntimeParamsInput) => void;
  onSetDefault?: () => void;
  onSetDefaultModel?: (slug: string) => void;
  onToggleEnabled: () => void;
  onRefreshQuota: () => void;
  onVerifyModel?: (model: string) => void;
  probing: boolean;
  quotaRefreshing: boolean;
  row: AccountRow;
  usage: AccountUsageSource | null;
  verificationResult?: ModelVerificationResult | null;
  verifyTask?: TaskView | null;
  verifying?: boolean;
}

/**
 * 右栏账号详情：身份与职责、单账号零污染探活、实例级启动参数、0600 敏感环境变量、
 * 模型收藏/隐藏/自定义模型，以及安全删除受管账号。
 *
 * 本机默认槽位是这台机器该引擎唯一的原生凭据位：控制面会拒绝删除它，
 * 面板因此只提供「停用」，绝不假装删除可行。
 */
export function AccountDetailPanel({
  activeTask = null,
  busy,
  onDelete,
  onProbe,
  onSaveCustomModels,
  onSaveEnvVars,
  onSaveIdentity,
  onSavePreferences,
  onSaveRuntimeParams,
  onSaveAndProbe,
  onSetDefault,
  onSetDefaultModel,
  onToggleEnabled,
  onRefreshQuota,
  onVerifyModel,
  probing,
  quotaRefreshing,
  row,
  usage,
  verificationResult = null,
  verifyTask = null,
  verifying = false,
}: AccountDetailPanelProps) {
  const locked = busy || probing || Boolean(activeTask);
  // 倒计时按分钟粒度展示即可：整页不需要为秒级跳动付出重渲染成本。
  const now = useMemo(() => new Date(), [activeTask, usage]);

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <Panel className="shrink-0" padding="md">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <TruncatedText className="text-body-md font-semibold text-on-surface">
            {row.displayName}
          </TruncatedText>
          <Badge tone={healthTone(row.state)}>{healthLabel(row.state)}</Badge>
          {row.isDefaultForDriver ? (
            <Badge tone="create">默认账号</Badge>
          ) : null}
          {row.planLabel ? <Badge tone="neutral">{row.planLabel}</Badge> : null}
          <Badge tone={row.isNativeSlot ? "primary" : "neutral"}>
            {storageLayoutLabel(row.storageLayout)}
          </Badge>
          <Badge tone="neutral">{authMethodLabel(row.authMethod)}</Badge>
          {!row.enabled ? <Badge tone="neutral">已停用</Badge> : null}
        </div>

        <dl className="mt-3 grid gap-1.5 text-body-sm">
          <AccountFact
            label="账号标识"
            value={row.accountIdentifier ?? "未登记"}
          />
          <AccountFact
            label="受管目录"
            value={row.isolatedDir ? abbreviateHomePath(row.isolatedDir) : null}
          />
          <AccountFact
            label="共享原厂目录"
            value={
              row.sharedHomeDir ? abbreviateHomePath(row.sharedHomeDir) : null
            }
          />
          <AccountFact label="导入来源" value={row.importSource ?? null} />
          <AccountFact label="区域" value={row.region ?? null} />
        </dl>

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button
            disabled={locked}
            onClick={onProbe}
            size="sm"
            variant="default"
          >
            {probing ? (
              <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
            ) : (
              <RefreshCw aria-hidden className="mr-1.5 size-4" />
            )}
            单账号探活
          </Button>
          {!row.isDefaultForDriver && row.enabled && onSetDefault ? (
            <Button
              disabled={locked}
              onClick={onSetDefault}
              size="sm"
              variant="outline"
            >
              <Star aria-hidden className="mr-1.5 size-4" />
              设为默认账号
            </Button>
          ) : null}
          <Button
            disabled={locked}
            onClick={onToggleEnabled}
            size="sm"
            variant="outline"
          >
            <Power aria-hidden className="mr-1.5 size-4" />
            {row.enabled ? "停用账号" : "启用账号"}
          </Button>
          <Button
            disabled={locked || row.isNativeSlot}
            onClick={onDelete}
            size="sm"
            variant="destructive"
          >
            <Trash2 aria-hidden className="mr-1.5 size-4" />
            删除受管账号
          </Button>
        </div>

        {row.isNativeSlot ? (
          <p className="mt-2 text-label-caps text-on-surface-variant">
            本机默认槽位是这台机器该引擎唯一的原生凭据位，不可删除；需要让位时请先停用。
          </p>
        ) : null}

        {activeTask ? (
          <div className="mt-3 rounded-xl border border-primary/30 bg-primary/10 px-3 py-2">
            <div className="flex items-center gap-2 text-body-sm font-medium text-primary">
              <Loader2 aria-hidden className="size-4 animate-spin" />
              <span>后台任务：{formatTaskStageSummary(activeTask)}</span>
            </div>
          </div>
        ) : null}

        {row.message ? (
          <p className="mt-3 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-body-sm text-status-update">
            {row.message}
          </p>
        ) : null}

        {row.errorCode ? (
          <p className="mt-2 text-label-caps text-status-remove">
            诊断码：{row.errorCode}
          </p>
        ) : null}
      </Panel>

      <AccountQuotaPanel
        busy={locked}
        now={now}
        onRefresh={onRefreshQuota}
        refreshing={quotaRefreshing}
        source={usage}
      />

      <AccountIdentityPanel busy={locked} onSave={onSaveIdentity} row={row} />

      <AccountLaunchParamsPanel
        busy={locked}
        onSave={onSaveRuntimeParams}
        onSaveAndProbe={onSaveAndProbe}
        row={row}
      />

      <AccountEnvVarsPanel busy={locked} onSave={onSaveEnvVars} row={row} />

      <AccountModelManagerPanel
        busy={locked}
        onProbe={onProbe}
        onSaveCustomModels={onSaveCustomModels}
        onSavePreferences={onSavePreferences}
        onSetDefaultModel={onSetDefaultModel}
        onVerifyModel={onVerifyModel}
        row={row}
        verificationResult={verificationResult}
        verifyTask={verifyTask}
        verifying={verifying}
      />
    </div>
  );
}

function AccountFact({
  label,
  value,
}: {
  label: string;
  value: string | null;
}) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <dt className="w-24 shrink-0 text-on-surface-variant">{label}</dt>
      <dd className="min-w-0 flex-1">
        <TruncatedText className="font-mono text-label-caps">
          {value ?? "—"}
        </TruncatedText>
      </dd>
    </div>
  );
}

/** 未选中任何账号时的右栏空态。 */
export function AccountDetailEmpty() {
  return (
    <EmptyState
      description="在左栏选择一个账号，查看并编辑它的身份、职责、模型偏好与敏感环境变量。"
      title="选择一个账号查看详情"
    />
  );
}
