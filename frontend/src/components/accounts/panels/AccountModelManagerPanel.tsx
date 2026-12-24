import {
  AlertTriangle,
  Eye,
  EyeOff,
  Loader2,
  RefreshCw,
  Save,
} from "lucide-react";
import { useMemo, useState } from "react";

import { Panel } from "../../foundation/Panel";
import { Button } from "../../ui/button";
import type {
  ModelVerificationResult,
  ProviderCustomModelInput,
  ProviderModelPreference,
  ProviderRuntimeRow,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { formatCheckedAt } from "../../runtime/runtimeModel";
import { formatTaskStageSummary } from "../../runtime/useProviderTaskProgress";
import {
  resolveAccountConnectivity,
  visibleModelsForAccount,
} from "../accountConnectivity";
import { useRowKeys } from "./useRowKeys";
import {
  customDraftFromRow,
  movePreference,
  preferenceDraftFromRow,
  type CustomDraft,
  type PreferenceDraft,
} from "./modelManager/modelManagerDrafts";
import { CustomModelsSection } from "./modelManager/CustomModelsSection";
import { ModelPreferenceList } from "./modelManager/ModelPreferenceList";
import { ModelVerificationSection } from "./modelManager/ModelVerificationSection";

/**
 * 「模型管理与验证」弹窗的内容区（工单 431 拆分后只负责编排）。
 *
 * 清单真值只来自探活发现与自定义补充模型：未探活时给空态与一键探活引导，
 * 绝不用静态猜测列表充数。
 */
export function AccountModelManagerPanel({
  activeProbeTask = null,
  busy,
  onProbe,
  onSaveCustomModels,
  onSavePreferences,
  onSetDefaultModel,
  onVerifyModel,
  probing = false,
  row,
  verificationResult = null,
  verifyTask = null,
  verifying = false,
}: {
  activeProbeTask?: TaskView | null;
  busy: boolean;
  onProbe?: () => void;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  onSetDefaultModel?: (slug: string) => void;
  onVerifyModel?: (model: string) => void;
  probing?: boolean;
  row: ProviderRuntimeRow;
  verificationResult?: ModelVerificationResult | null;
  verifyTask?: TaskView | null;
  verifying?: boolean;
}) {
  const nextCustomKey = useRowKeys("custom-model");
  const connectivity = useMemo(() => resolveAccountConnectivity(row), [row]);
  const visibleModels = useMemo(() => visibleModelsForAccount(row), [row]);
  const modelRow = useMemo(
    () =>
      visibleModels === row.models ? row : { ...row, models: visibleModels },
    [row, visibleModels],
  );
  const isUnprobed =
    (row.capabilities.probe_state ?? "unprobed") === "unprobed";
  const isRefreshing = probing || Boolean(activeProbeTask);
  const showWarningBanner =
    row.modelsRetained ||
    Boolean(row.errorCode) ||
    connectivity.status === "auth_required" ||
    (!isUnprobed && connectivity.status === "error");
  const isHardFailure =
    connectivity.status === "auth_required" ||
    Boolean(row.errorCode) ||
    (!isUnprobed && connectivity.status === "error");

  const prefSyncedKey = useMemo(
    () =>
      JSON.stringify({
        instanceId: modelRow.instanceId,
        models: modelRow.models.map((m) => m.slug),
        prefs: modelRow.modelPreferences,
      }),
    [modelRow.instanceId, modelRow.models, modelRow.modelPreferences],
  );
  const customSyncedKey = useMemo(
    () =>
      JSON.stringify({
        instanceId: row.instanceId,
        custom: row.models
          .filter((m) => m.is_custom)
          .map((m) => [m.slug, m.name]),
      }),
    [row.instanceId, row.models],
  );
  const [prefState, setPrefState] = useState(() => ({
    syncedKey: prefSyncedKey,
    rows: preferenceDraftFromRow(modelRow),
  }));
  const [customState, setCustomState] = useState(() => ({
    syncedKey: customSyncedKey,
    rows: customDraftFromRow(row, nextCustomKey),
  }));
  if (prefState.syncedKey !== prefSyncedKey) {
    setPrefState({
      syncedKey: prefSyncedKey,
      rows: preferenceDraftFromRow(modelRow),
    });
  }
  if (customState.syncedKey !== customSyncedKey) {
    setCustomState({
      syncedKey: customSyncedKey,
      rows: customDraftFromRow(row, nextCustomKey),
    });
  }

  const [query, setQuery] = useState("");
  const preferences = prefState.rows;
  const customRows = customState.rows;
  const modelCount = visibleModels.length;

  const modelBySlug = useMemo(
    () => new Map(visibleModels.map((model) => [model.slug, model])),
    [visibleModels],
  );
  const normalizedQuery = query.trim().toLowerCase();
  const visiblePreferences = normalizedQuery
    ? preferences.filter((entry) => {
        const model = modelBySlug.get(entry.slug);
        return `${entry.slug} ${model?.name ?? ""}`
          .toLowerCase()
          .includes(normalizedQuery);
      })
    : preferences;

  const setPreferences = (next: PreferenceDraft[]) =>
    setPrefState({ syncedKey: prefState.syncedKey, rows: next });
  const patchPreference = (slug: string, patch: Partial<PreferenceDraft>) =>
    setPreferences(
      preferences.map((entry) =>
        entry.slug === slug ? { ...entry, ...patch } : entry,
      ),
    );
  const move = (slug: string, delta: number) =>
    setPreferences(
      movePreference(preferences, visiblePreferences, slug, delta),
    );

  const bulkSetHidden = (hidden: boolean) =>
    setPreferences(
      preferences.map((entry) =>
        modelBySlug.get(entry.slug)?.is_custom ? entry : { ...entry, hidden },
      ),
    );

  const hiddenCount = preferences.filter((entry) => entry.hidden).length;
  const favoriteCount = preferences.filter((entry) => entry.favorite).length;

  const setCustomRows = (next: CustomDraft[]) =>
    setCustomState({ syncedKey: customState.syncedKey, rows: next });

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          模型管理
        </h3>
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-label-caps text-on-surface-variant">
            共 {modelCount} · 收藏 {favoriteCount} · 隐藏 {hiddenCount}
          </span>
          {onProbe ? (
            <Button
              disabled={busy || isRefreshing}
              onClick={onProbe}
              size="sm"
              type="button"
              variant="outline"
            >
              {isRefreshing ? (
                <Loader2 aria-hidden className="mr-1.5 size-3.5 animate-spin" />
              ) : (
                <RefreshCw aria-hidden className="mr-1.5 size-3.5" />
              )}
              刷新模型列表
            </Button>
          ) : null}
        </div>
      </div>

      {activeProbeTask ? (
        <div className="mt-2 flex items-center gap-2 rounded-xl border border-primary/30 bg-primary/10 px-3 py-1.5 text-body-sm text-primary">
          <Loader2 aria-hidden className="size-3.5 shrink-0 animate-spin" />
          <span>
            正在探活与刷新模型：{formatTaskStageSummary(activeProbeTask)}
          </span>
        </div>
      ) : null}

      {showWarningBanner ? (
        <div
          className={`mt-2 flex flex-wrap items-center justify-between gap-2 rounded-xl border px-3 py-2 text-body-sm ${
            isHardFailure
              ? "border-status-remove/30 bg-status-remove/10 text-status-remove"
              : "border-status-update/30 bg-status-update/10 text-status-update"
          }`}
        >
          <div className="flex min-w-0 flex-1 items-start gap-2">
            <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0" />
            <div className="flex min-w-0 flex-col gap-0.5">
              {connectivity.detail ? (
                <span className="break-words">{connectivity.detail}</span>
              ) : null}
              {connectivity.cooldownActive && row.cooldownUntil ? (
                <span className="text-label-caps">
                  限流冷却至 {formatCheckedAt(row.cooldownUntil)}
                </span>
              ) : null}
              {row.modelsRetained ? (
                <span className="text-label-caps">
                  当前列表为历史缓存，非实时模型
                </span>
              ) : !connectivity.detail && !connectivity.cooldownActive ? (
                <span>账号连接异常，请重新刷新确认最新可用模型。</span>
              ) : null}
            </div>
          </div>
          {onProbe ? (
            <Button
              disabled={busy || isRefreshing}
              onClick={onProbe}
              size="sm"
              type="button"
              variant="outline"
            >
              <RefreshCw
                aria-hidden
                className={`mr-1.5 size-3.5 ${isRefreshing ? "animate-spin" : ""}`}
              />
              重新刷新
            </Button>
          ) : null}
        </div>
      ) : isUnprobed ? (
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2">
          <span className="text-body-sm text-on-surface-variant">
            尚未探活：未探测账号不预置静态猜测模型，仅展示已探活发现或自定义补充的模型。
          </span>
          {onProbe ? (
            <Button
              disabled={busy || isRefreshing}
              onClick={onProbe}
              size="sm"
              type="button"
              variant="outline"
            >
              <RefreshCw
                aria-hidden
                className={`mr-1.5 size-3.5 ${isRefreshing ? "animate-spin" : ""}`}
              />
              立即探活
            </Button>
          ) : null}
        </div>
      ) : connectivity.status === "connected" && !row.modelsRetained ? (
        <div className="mt-2 flex items-center justify-between gap-2 rounded-xl border border-status-create/30 bg-status-create/10 px-3 py-1.5 text-label-caps text-status-create">
          <span>ACP 实时真值 · 上次刷新 {formatCheckedAt(row.checkedAt)}</span>
        </div>
      ) : null}

      <ModelPreferenceList
        busy={busy}
        defaultModel={row.defaultModel}
        entries={visiblePreferences}
        isUnprobed={isUnprobed}
        modelCount={modelCount}
        modelVerifications={row.modelVerifications}
        models={visibleModels}
        onMove={move}
        onPatch={patchPreference}
        onQueryChange={setQuery}
        onSetDefaultModel={onSetDefaultModel}
        query={query}
      />

      <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Button
            disabled={busy}
            onClick={() => bulkSetHidden(true)}
            size="sm"
            variant="ghost"
          >
            <EyeOff aria-hidden className="mr-1.5 size-4" />
            批量隐藏探活模型
          </Button>
          <Button
            disabled={busy}
            onClick={() => bulkSetHidden(false)}
            size="sm"
            variant="ghost"
          >
            <Eye aria-hidden className="mr-1.5 size-4" />
            显示全部探活模型
          </Button>
        </div>
        <Button
          disabled={busy}
          onClick={() => onSavePreferences(preferences)}
          size="sm"
          variant="outline"
        >
          <Save aria-hidden className="mr-1.5 size-4" />
          保存模型偏好
        </Button>
      </div>

      <CustomModelsSection
        busy={busy}
        driver={row.driver}
        nextKey={nextCustomKey}
        onChange={setCustomRows}
        onSave={onSaveCustomModels}
        rows={customRows}
        runtimeDriver={row.runtimeDriver}
      />

      {onVerifyModel ? (
        <ModelVerificationSection
          busy={busy}
          onVerifyModel={onVerifyModel}
          row={modelRow}
          verificationResult={verificationResult}
          verifyTask={verifyTask}
          verifying={verifying}
        />
      ) : null}
    </Panel>
  );
}
