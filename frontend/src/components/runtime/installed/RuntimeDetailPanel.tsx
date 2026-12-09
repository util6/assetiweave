import {
  ArrowUpCircle,
  Loader2,
  Pencil,
  Power,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { useAppUiStore } from "../../../store/ui/appUiStore";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import type {
  AcpMarketEntryView,
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  ProviderRuntimeRow,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { abbreviateHomePath } from "../../../utils/path";
import { Button } from "../../ui/button";
import {
  capabilityBadges,
  formatCheckedAt,
  healthLabel,
  healthTone,
  isFirstPartyDriver,
  resolveRuntimeBrandKey,
  resolveUpdateBadge,
  runtimeFormLabel,
  runtimeOriginLabel,
  splitModels,
  updateBadgeLabel,
  updateBadgeTone,
} from "../runtimeModel";
import { formatTaskStageSummary } from "../useProviderTaskProgress";
import { RuntimeLaunchParamsPanel } from "./panels/RuntimeLaunchParamsPanel";
import { RuntimeEnvVarsPanel } from "./panels/RuntimeEnvVarsPanel";
import { RuntimeModelManagerPanel } from "./panels/RuntimeModelManagerPanel";

/**
 * 右侧详情面板：身份/健康诊断、三大配置区块（运行参数 / 环境变量 / 模型管理）、
 * 安装来源与诊断码。区块全部拆成子组件，本文件只做拼装与状态机。
 */
export function RuntimeDetailPanel({
  activeTask,
  busy,
  marketEntry,
  onCheckUpdate,
  onProbe,
  onRequestUninstall,
  onSaveAndProbe,
  onSaveCustomModels,
  onSaveEnvVars,
  onSavePreferences,
  onSaveRuntimeParams,
  onToggleEnabled,
  onUpgrade,
  probing,
  row,
  saving,
}: {
  activeTask?: TaskView | null;
  busy: boolean;
  marketEntry?: AcpMarketEntryView | null;
  onCheckUpdate?: () => void;
  onProbe: () => void;
  onRequestUninstall?: () => void;
  onSaveAndProbe: (input: ProviderRuntimeParamsInput) => void;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSaveEnvVars: (vars: ProviderEnvVarInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  onSaveRuntimeParams: (input: ProviderRuntimeParamsInput) => void;
  onToggleEnabled: () => void;
  onUpgrade?: () => void;
  probing: boolean;
  row: ProviderRuntimeRow;
  saving: boolean;
}) {
  const { discovered, custom } = splitModels(row.models);
  const capabilities = capabilityBadges(row.capabilities);
  const update = resolveUpdateBadge(row, marketEntry?.update);
  const originLabel = runtimeOriginLabel(row.source, row.form);
  const formLabel =
    row.form && row.form !== "custom_command"
      ? runtimeFormLabel(row.form)
      : null;
  const isManagedAcp =
    row.source === "managed" && !isFirstPartyDriver(row.driver);
  const targetLocked = busy || probing || Boolean(activeTask);

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto pr-1">
      <Panel className="shrink-0" padding="md">
        <div className="flex items-start gap-3">
          <Button
            aria-label={`自定义 ${row.displayName} 图标`}
            className="group relative h-auto shrink-0 rounded-2xl p-0 hover:bg-transparent"
            onClick={() =>
              useAppUiStore
                .getState()
                .openIconCenterForBrand(resolveRuntimeBrandKey(row))
            }
            type="button"
            variant="ghost"
          >
            <AppBrandBadge
              appKind={resolveRuntimeBrandKey(row)}
              className="size-11 shrink-0 rounded-2xl"
              displayName={row.displayName}
              iconClassName="size-6"
              tone={isFirstPartyDriver(row.driver) ? "theme" : "brand"}
            />
            <span
              aria-hidden="true"
              className="pointer-events-none absolute -bottom-1 -right-1 grid size-5 place-items-center rounded-full border border-theme-control-border bg-theme-card text-on-surface-variant opacity-0 shadow-sm transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100"
            >
              <Pencil className="size-2.5" />
            </span>
          </Button>
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 items-center gap-2">
              <TruncatedText className="text-body-md font-semibold text-on-surface">
                {row.displayName}
              </TruncatedText>
              <Badge tone={healthTone(row.state)}>
                {healthLabel(row.state)}
              </Badge>
              <Badge tone={updateBadgeTone(update)}>
                {updateBadgeLabel(update)}
              </Badge>
            </div>
            <p className="mt-1 text-body-sm text-on-surface-variant">
              {isFirstPartyDriver(row.driver)
                ? "内置主力 Provider · 自动检测本机环境"
                : "通用 ACP 运行时"}
              {" · "}
              {row.version ?? "版本未知"}
            </p>
          </div>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-2">
          {originLabel ? (
            <Badge tone="neutral">{originLabel}</Badge>
          ) : (
            <Badge tone="neutral">未登记运行时</Badge>
          )}
          {formLabel ? <Badge tone="neutral">{formLabel}</Badge> : null}
          <Badge
            tone={row.authStatus === "authenticated" ? "create" : "neutral"}
          >
            {row.authStatus === "authenticated"
              ? "已登录"
              : row.authStatus === "unauthenticated"
                ? "未登录"
                : "登录态未知"}
          </Badge>
          <span className="text-label-caps text-on-surface-variant">
            最近探活：{formatCheckedAt(row.checkedAt)}
          </span>
          <span className="text-label-caps text-on-surface-variant">
            握手发现 {discovered.length} · 自定义 {custom.length}
          </span>
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button
            disabled={targetLocked}
            onClick={onProbe}
            size="sm"
            variant="default"
          >
            {probing ? (
              <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
            ) : (
              <RefreshCw aria-hidden className="mr-1.5 size-4" />
            )}
            主动探活
          </Button>
          <Button
            disabled={targetLocked}
            onClick={onToggleEnabled}
            size="sm"
            variant="outline"
          >
            <Power aria-hidden className="mr-1.5 size-4" />
            {row.enabled ? "停用运行时" : "启用运行时"}
          </Button>
          {isManagedAcp && onCheckUpdate ? (
            <Button
              disabled={targetLocked}
              onClick={onCheckUpdate}
              size="sm"
              variant="outline"
            >
              <RefreshCw aria-hidden className="mr-1.5 size-4" />
              检查更新
            </Button>
          ) : null}
          {isManagedAcp && update.kind === "update_available" && onUpgrade ? (
            <Button
              disabled={targetLocked}
              onClick={onUpgrade}
              size="sm"
              variant="default"
            >
              <ArrowUpCircle aria-hidden className="mr-1.5 size-4" />
              一键升级{update.version ? ` (v${update.version})` : ""}
            </Button>
          ) : null}
          {isManagedAcp && onRequestUninstall ? (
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
      </Panel>

      <Panel className="shrink-0" padding="md">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          协议能力
        </h3>
        <div className="mt-2 flex flex-wrap gap-1.5">
          {capabilities.length === 0 ? (
            <span className="text-body-sm text-on-surface-variant">
              该运行时尚未上报协议能力（先做一次主动探活）。
            </span>
          ) : (
            capabilities.map((label) => (
              <Badge key={label} tone="primary">
                {label}
              </Badge>
            ))
          )}
        </div>
      </Panel>

      <RuntimeLaunchParamsPanel
        busy={targetLocked || saving}
        onSave={onSaveRuntimeParams}
        onSaveAndProbe={onSaveAndProbe}
        row={row}
      />

      <RuntimeEnvVarsPanel
        busy={targetLocked || saving}
        onSave={onSaveEnvVars}
        row={row}
      />

      <RuntimeModelManagerPanel
        busy={targetLocked || saving}
        onSaveCustomModels={onSaveCustomModels}
        onSavePreferences={onSavePreferences}
        row={row}
      />

      <Panel className="shrink-0" padding="md">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          安装来源
        </h3>
        <dl className="mt-2 grid gap-1.5 text-body-sm">
          <RuntimeFact
            label="可执行文件"
            value={row.binaryPath ? abbreviateHomePath(row.binaryPath) : null}
          />
          <RuntimeFact
            label="路径覆盖"
            value={
              row.binaryOverridePath
                ? abbreviateHomePath(row.binaryOverridePath)
                : null
            }
          />
          <RuntimeFact
            label="受管目录"
            value={row.managedDir ? abbreviateHomePath(row.managedDir) : null}
          />
          <RuntimeFact
            label="启动参数"
            value={row.launchArgs.length > 0 ? row.launchArgs.join(" ") : null}
          />
        </dl>
      </Panel>

      {row.errorCode ? (
        <p className="text-label-caps text-status-remove">
          诊断码：{row.errorCode}
        </p>
      ) : null}
    </div>
  );
}

function RuntimeFact({
  label,
  value,
}: {
  label: string;
  value: string | null;
}) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <dt className="w-20 shrink-0 text-on-surface-variant">{label}</dt>
      <dd className="min-w-0 flex-1">
        <TruncatedText className="font-mono text-label-caps">
          {value ?? "—"}
        </TruncatedText>
      </dd>
    </div>
  );
}
