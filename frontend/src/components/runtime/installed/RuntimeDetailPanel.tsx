import {
  ArrowUpCircle,
  Check,
  Cpu,
  Loader2,
  Power,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { useRef, useState } from "react";
import { VirtualizedCollection } from "../../common/rendering";
import {
  RuntimeBrandIcon,
  isBrandRuntimeDriver,
} from "../../common/RuntimeBrandIcon";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { controlRecipe } from "../../../theme/recipes";
import type {
  AcpMarketEntryView,
  ProviderModelDescriptor,
  ProviderRuntimeRow,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { abbreviateHomePath } from "../../../utils/path";
import { Button } from "../../ui/button";
import {
  capabilityBadges,
  driverMonogram,
  formatCheckedAt,
  healthLabel,
  healthTone,
  isFirstPartyDriver,
  resolveUpdateBadge,
  runtimeFormLabel,
  runtimeOriginLabel,
  splitModels,
  updateBadgeLabel,
  updateBadgeTone,
} from "../runtimeModel";
import { formatTaskStageSummary } from "../useProviderTaskProgress";

function ModelItemRow({ model }: { model: ProviderModelDescriptor }) {
  return (
    <div className="flex items-center gap-2 rounded-xl border border-transparent px-2 py-1.5 text-body-sm hover:border-theme-control-border hover:bg-theme-nav-hover">
      <Cpu aria-hidden className="size-3.5 shrink-0 text-on-surface-variant" />
      <TruncatedText className="min-w-0 flex-1">
        {model.name || model.slug}
      </TruncatedText>
      {model.is_default ? <Badge tone="primary">默认</Badge> : null}
      <span className="text-label-caps text-on-surface-variant">
        {model.slug}
      </span>
    </div>
  );
}

/**
 * 右侧详情面板：健康诊断、能力徽章、模型清单与两项主动操作同屏呈现。
 */
export function RuntimeDetailPanel({
  activeTask,
  busy,
  marketEntry,
  onCheckUpdate,
  onProbe,
  onRequestUninstall,
  onSaveCustomModels,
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
  onSaveCustomModels: (slugs: string[]) => void;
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
  const modelListScrollRef = useRef<HTMLDivElement>(null);
  const initialCustomText = custom.map((model) => model.slug).join("\n");
  const [draftState, setDraftState] = useState({
    instanceId: row.instanceId,
    text: initialCustomText,
  });
  if (draftState.instanceId !== row.instanceId) {
    setDraftState({ instanceId: row.instanceId, text: initialCustomText });
  }
  const customDraft = draftState.text;
  const setCustomDraft = (text: string) =>
    setDraftState({ instanceId: row.instanceId, text });

  const draftSlugs = customDraft
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  const draftDirty =
    draftSlugs.join("\n") !== custom.map((model) => model.slug).join("\n");

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto pr-1">
      <Panel className="shrink-0" padding="md">
        <div className="flex items-start gap-3">
          <span
            aria-hidden
            className="grid size-11 shrink-0 place-items-center rounded-2xl border border-primary/35 bg-primary/10 text-body-sm font-semibold text-primary"
          >
            {isBrandRuntimeDriver(row.driver) ? (
              <RuntimeBrandIcon driver={row.driver} size={24} />
            ) : (
              driverMonogram(row.driver)
            )}
          </span>
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 items-center gap-2">
              <TruncatedText className="text-body-md font-semibold text-on-surface">
                {row.displayName}
              </TruncatedText>
              <Badge tone={healthTone(row.state)}>{healthLabel(row.state)}</Badge>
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
          <Badge tone={row.authStatus === "authenticated" ? "create" : "neutral"}>
            {row.authStatus === "authenticated"
              ? "已登录"
              : row.authStatus === "unauthenticated"
                ? "未登录"
                : "登录态未知"}
          </Badge>
          <span className="text-label-caps text-on-surface-variant">
            最近探活：{formatCheckedAt(row.checkedAt)}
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
          {isManagedAcp &&
          update.kind === "update_available" &&
          onUpgrade ? (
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

      <Panel className="shrink-0" padding="md">
        <div className="flex items-center justify-between">
          <h3 className="text-label-caps uppercase text-on-surface-variant">
            模型清单
          </h3>
          <span className="text-label-caps text-on-surface-variant">
            握手发现 {discovered.length} · 自定义 {custom.length}
          </span>
        </div>
        {row.modelsRetained ? (
          <p className="mt-1 text-label-caps text-on-surface-variant">
            当前离线，展示的是上一次成功探测的缓存清单。
          </p>
        ) : null}
        {discovered.length === 0 ? (
          <p className="mt-2 text-body-sm text-on-surface-variant">
            还没有发现模型。点「主动探活」触发握手与动态模型刷新。
          </p>
        ) : discovered.length > 12 ? (
          <div
            ref={modelListScrollRef}
            className="mt-2 max-h-64 overflow-y-auto pr-1"
          >
            <VirtualizedCollection
              deferredRenderingEnabled={false}
              estimateSize={36}
              gap={4}
              getItemKey={(model) => model.slug}
              items={discovered}
              minItems={13}
              renderItem={(model) => <ModelItemRow model={model} />}
              scrollElementRef={modelListScrollRef}
            />
          </div>
        ) : (
          <ul className="mt-2 flex flex-col gap-1">
            {discovered.map((model) => (
              <li key={model.slug}>
                <ModelItemRow model={model} />
              </li>
            ))}
          </ul>
        )}
      </Panel>

      <Panel className="shrink-0" padding="md">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          自定义补充模型
        </h3>
        <p className="mt-1 text-label-caps text-on-surface-variant">
          每行一个模型 ID，用于接入内置清单与动态发现之外的私有模型。
        </p>
        <textarea
          className={`${controlRecipe({ variant: "textarea" })} mt-2 w-full`}
          onChange={(event) => setCustomDraft(event.target.value)}
          placeholder={"my-private-model\nmy-local-variant"}
          spellCheck={false}
          value={customDraft}
        />
        <div className="mt-2 flex justify-end">
          <Button
            disabled={!draftDirty || saving}
            onClick={() => onSaveCustomModels(draftSlugs)}
            size="sm"
            variant="default"
          >
            {saving ? (
              <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
            ) : (
              <Check aria-hidden className="mr-1.5 size-4" />
            )}
            保存补充模型
          </Button>
        </div>
      </Panel>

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
