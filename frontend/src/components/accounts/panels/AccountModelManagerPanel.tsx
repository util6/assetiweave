import { Eye, EyeOff, RefreshCw, Save } from "lucide-react";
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
  busy,
  onProbe,
  onSaveCustomModels,
  onSavePreferences,
  onSetDefaultModel,
  onVerifyModel,
  row,
  verificationResult = null,
  verifyTask = null,
  verifying = false,
}: {
  busy: boolean;
  onProbe?: () => void;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  onSetDefaultModel?: (slug: string) => void;
  onVerifyModel?: (model: string) => void;
  row: ProviderRuntimeRow;
  verificationResult?: ModelVerificationResult | null;
  verifyTask?: TaskView | null;
  verifying?: boolean;
}) {
  const nextCustomKey = useRowKeys("custom-model");
  const prefSyncedKey = useMemo(
    () =>
      JSON.stringify({
        instanceId: row.instanceId,
        models: row.models.map((m) => m.slug),
        prefs: row.modelPreferences,
      }),
    [row.instanceId, row.models, row.modelPreferences],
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
    rows: preferenceDraftFromRow(row),
  }));
  const [customState, setCustomState] = useState(() => ({
    syncedKey: customSyncedKey,
    rows: customDraftFromRow(row, nextCustomKey),
  }));
  if (prefState.syncedKey !== prefSyncedKey) {
    setPrefState({
      syncedKey: prefSyncedKey,
      rows: preferenceDraftFromRow(row),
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
  const modelCount = row.models.length;
  const discoveredCount = row.models.filter((model) => !model.is_custom).length;
  const isUnprobed =
    (row.capabilities.probe_state ?? "unprobed") === "unprobed" &&
    discoveredCount === 0;

  const modelBySlug = useMemo(
    () => new Map(row.models.map((model) => [model.slug, model])),
    [row.models],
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
    setPreferences(movePreference(preferences, visiblePreferences, slug, delta));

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
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          模型管理
        </h3>
        <span className="text-label-caps text-on-surface-variant">
          共 {modelCount} · 收藏 {favoriteCount} · 隐藏 {hiddenCount}
        </span>
      </div>

      {isUnprobed ? (
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2">
          <span className="text-body-sm text-on-surface-variant">
            尚未探活：未探测账号不预置静态猜测模型，仅展示已探活发现或自定义补充的模型。
          </span>
          {onProbe ? (
            <Button
              disabled={busy}
              onClick={onProbe}
              size="sm"
              variant="outline"
            >
              <RefreshCw aria-hidden className="mr-1.5 size-3.5" />
              立即探活
            </Button>
          ) : null}
        </div>
      ) : null}

      <ModelPreferenceList
        busy={busy}
        defaultModel={row.defaultModel}
        entries={visiblePreferences}
        isUnprobed={isUnprobed}
        modelCount={modelCount}
        models={row.models}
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
            批量隐藏内置模型
          </Button>
          <Button
            disabled={busy}
            onClick={() => bulkSetHidden(false)}
            size="sm"
            variant="ghost"
          >
            <Eye aria-hidden className="mr-1.5 size-4" />
            显示全部内置模型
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
          row={row}
          verificationResult={verificationResult}
          verifyTask={verifyTask}
          verifying={verifying}
        />
      ) : null}
    </Panel>
  );
}
