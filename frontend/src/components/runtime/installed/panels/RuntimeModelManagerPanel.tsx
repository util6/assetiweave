import {
  ArrowDown,
  ArrowUp,
  Eye,
  EyeOff,
  Plus,
  Save,
  Search,
  Star,
  Trash2,
} from "lucide-react";
import { useMemo, useState } from "react";

import { Badge } from "../../../foundation/Badge";
import { Panel } from "../../../foundation/Panel";
import { TruncatedText } from "../../../foundation/TruncatedText";
import { Input } from "../../../ui/input";
import { Button } from "../../../ui/button";
import type {
  ProviderCustomModelInput,
  ProviderModelPreference,
  ProviderModelDescriptor,
  ProviderOptionDescriptor,
  ProviderRuntimeRow,
} from "../../../../types/agentProviders";
import { groupModelsByPreference } from "../../runtimeModel";
import { useRowKeys } from "./useRowKeys";

interface PreferenceDraft {
  slug: string;
  favorite: boolean;
  hidden: boolean;
}

interface CustomDraft {
  key: string;
  slug: string;
  displayName: string;
}

/** 草稿顺序 = 收藏置顶 → 偏好顺序 → 其余发现顺序（含隐藏项，便于撤销）。 */
export function preferenceDraftFromRow(
  row: ProviderRuntimeRow,
): PreferenceDraft[] {
  const ordered = groupModelsByPreference(
    row.models,
    row.modelPreferences,
    true,
  );
  const index = new Map(
    row.modelPreferences.map((entry) => [entry.slug, entry]),
  );
  return ordered.map((model) => {
    const pref = index.get(model.slug);
    return {
      slug: model.slug,
      favorite: pref?.favorite ?? false,
      hidden: pref?.hidden ?? false,
    };
  });
}

export function customDraftFromRow(
  row: ProviderRuntimeRow,
  nextKey: () => string,
): CustomDraft[] {
  return row.models
    .filter((model) => model.is_custom)
    .map((model) => ({
      key: nextKey(),
      slug: model.slug,
      displayName: model.name === model.slug ? "" : model.name,
    }));
}

export function buildCustomModels(rows: CustomDraft[]): ProviderCustomModelInput[] {
  return rows
    .map((row) => ({
      slug: row.slug.trim(),
      displayName: row.displayName.trim() || null,
    }))
    .filter((row) => row.slug.length > 0);
}

function optionBadgeTone(
  option: ProviderOptionDescriptor,
): "primary" | "update" | "neutral" {
  const hint = `${option.id} ${option.label}`.toLowerCase();
  if (
    (option.type === "select" && option.role === "reasoning") ||
    /reason|think|effort/.test(hint)
  ) {
    return "primary";
  }
  if (/fast|speed|turbo/.test(hint)) {
    return "update";
  }
  return "neutral";
}

function customModelPlaceholders(
  driver: string,
  runtimeDriver: string,
): { slug: string; displayName: string } {
  const target = (driver === "generic_acp" ? runtimeDriver : driver).toLowerCase();
  switch (target) {
    case "codex":
      return {
        slug: "gpt-5.4-custom",
        displayName: "Codex 私有模型（可留空）",
      };
    case "claude":
      return {
        slug: "claude-sonnet-4-6",
        displayName: "Claude 私有模型（可留空）",
      };
    case "antigravity":
      return {
        slug: "gemini-2.5-pro",
        displayName: "Antigravity 私有模型（可留空）",
      };
    default:
      return {
        slug: "provider/model-id",
        displayName: "ACP 私有模型（可留空）",
      };
  }
}

function CapabilityBadges({ model }: { model: ProviderModelDescriptor }) {
  return (
    <>
      {model.is_default ? <Badge tone="primary">默认</Badge> : null}
      {model.is_custom ? <Badge tone="update">自定义</Badge> : null}
      {model.badge ? <Badge tone="neutral">{model.badge}</Badge> : null}
      {model.option_descriptors?.map((option) => (
        <Badge key={option.id} tone={optionBadgeTone(option)}>
          {option.label || option.id}
        </Badge>
      ))}
      {model.context_window ? (
        <Badge tone="neutral">
          {(model.context_window / 1000).toFixed(0)}k ctx
        </Badge>
      ) : null}
      {model.supports_text_generation ? (
        <Badge tone="create">文本</Badge>
      ) : null}
    </>
  );
}

export function RuntimeModelManagerPanel({
  busy,
  onSaveCustomModels,
  onSavePreferences,
  row,
}: {
  busy: boolean;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  row: ProviderRuntimeRow;
}) {
  const nextCustomKey = useRowKeys("custom-model");
  const [prefState, setPrefState] = useState(() => ({
    instanceId: row.instanceId,
    rows: preferenceDraftFromRow(row),
  }));
  const [customState, setCustomState] = useState(() => ({
    instanceId: row.instanceId,
    rows: customDraftFromRow(row, nextCustomKey),
  }));
  if (prefState.instanceId !== row.instanceId) {
    setPrefState({
      instanceId: row.instanceId,
      rows: preferenceDraftFromRow(row),
    });
  }
  if (customState.instanceId !== row.instanceId) {
    setCustomState({
      instanceId: row.instanceId,
      rows: customDraftFromRow(row, nextCustomKey),
    });
  }

  const [query, setQuery] = useState("");
  const preferences = prefState.rows;
  const customRows = customState.rows;
  const modelCount = row.models.length;

  const modelBySlug = useMemo(
    () => new Map(row.models.map((model) => [model.slug, model])),
    [row.models],
  );

  const normalizedQuery = query.trim().toLowerCase();
  const visiblePreferences = normalizedQuery
    ? preferences.filter((entry) => {
        const model = modelBySlug.get(entry.slug);
        const haystack = `${entry.slug} ${model?.name ?? ""}`.toLowerCase();
        return haystack.includes(normalizedQuery);
      })
    : preferences;

  const setPreferences = (next: PreferenceDraft[]) =>
    setPrefState({ instanceId: prefState.instanceId, rows: next });
  const patchPreference = (slug: string, patch: Partial<PreferenceDraft>) =>
    setPreferences(
      preferences.map((entry) =>
        entry.slug === slug ? { ...entry, ...patch } : entry,
      ),
    );

  /**
   * 在「过滤后」的可见顺序里上移 / 下移。
   *
   * 搜索时可见列表是 `preferences` 的子集，用可见下标直接去重排全量列表会搬错行，
   * 所以先按 slug 找到被让位的相邻可见项，再交换两者在全量列表里的真实位置。
   */
  const move = (slug: string, delta: number) => {
    const visibleIndex = visiblePreferences.findIndex(
      (entry) => entry.slug === slug,
    );
    if (visibleIndex < 0) return;
    const neighbour = visiblePreferences[visibleIndex + delta];
    if (!neighbour) return;
    const from = preferences.findIndex((entry) => entry.slug === slug);
    const to = preferences.findIndex((entry) => entry.slug === neighbour.slug);
    if (from < 0 || to < 0 || from === to) return;
    const next = preferences.slice();
    [next[from], next[to]] = [next[to], next[from]];
    setPreferences(next);
  };

  const bulkSetHidden = (hidden: boolean) =>
    setPreferences(
      preferences.map((entry) =>
        modelBySlug.get(entry.slug)?.is_custom
          ? entry
          : { ...entry, hidden },
      ),
    );

  const hiddenCount = preferences.filter((entry) => entry.hidden).length;
  const favoriteCount = preferences.filter((entry) => entry.favorite).length;

  const setCustomRows = (next: CustomDraft[]) =>
    setCustomState({ instanceId: customState.instanceId, rows: next });
  const placeholders = customModelPlaceholders(row.driver, row.runtimeDriver);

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

      {modelCount >= 8 ? (
        <div className="mt-2 flex items-center gap-2">
          <Search
            aria-hidden
            className="size-3.5 shrink-0 text-on-surface-variant"
          />
          <Input
            aria-label="搜索模型"
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索模型 slug / 名称"
            spellCheck={false}
            value={query}
          />
        </div>
      ) : null}

      <div className="mt-2 flex max-h-72 flex-col gap-1 overflow-y-auto pr-1">
        {visiblePreferences.length === 0 ? (
          <p className="text-body-sm text-on-surface-variant">
            {modelCount === 0
              ? "还没有发现模型。点「主动探活」触发握手与动态模型刷新。"
              : "没有匹配的模型。"}
          </p>
        ) : (
          visiblePreferences.map((entry, index) => {
            const model = modelBySlug.get(entry.slug);
            return (
              <div
                className="flex flex-wrap items-center gap-1.5 rounded-xl border border-transparent px-2 py-1.5 hover:border-theme-control-border hover:bg-theme-nav-hover"
                key={entry.slug}
              >
                <Button
                  aria-label={`${entry.favorite ? "取消收藏" : "收藏"} ${entry.slug}`}
                  disabled={busy}
                  onClick={() =>
                    patchPreference(entry.slug, {
                      favorite: !entry.favorite,
                    })
                  }
                  size="icon-sm"
                  variant="ghost"
                >
                  <Star
                    aria-hidden
                    className={`size-3.5 ${entry.favorite ? "text-primary" : "text-on-surface-variant"}`}
                  />
                </Button>
                <TruncatedText className="min-w-0 flex-[1_1_8rem] text-body-sm">
                  {model?.name || entry.slug}
                </TruncatedText>
                <span className="text-label-caps text-on-surface-variant">
                  {entry.slug}
                </span>
                {model ? <CapabilityBadges model={model} /> : null}
                <div className="ml-auto flex items-center gap-1">
                  <Button
                    aria-label={`${entry.hidden ? "显示" : "隐藏"} ${entry.slug}`}
                    disabled={busy}
                    onClick={() =>
                      patchPreference(entry.slug, { hidden: !entry.hidden })
                    }
                    size="icon-sm"
                    variant="ghost"
                  >
                    {entry.hidden ? (
                      <EyeOff aria-hidden className="size-3.5" />
                    ) : (
                      <Eye aria-hidden className="size-3.5" />
                    )}
                  </Button>
                  <Button
                    aria-label={`上移 ${entry.slug}`}
                    disabled={busy || index === 0}
                    onClick={() => move(entry.slug, -1)}
                    size="icon-sm"
                    variant="ghost"
                  >
                    <ArrowUp aria-hidden className="size-3.5" />
                  </Button>
                  <Button
                    aria-label={`下移 ${entry.slug}`}
                    disabled={busy || index === visiblePreferences.length - 1}
                    onClick={() => move(entry.slug, 1)}
                    size="icon-sm"
                    variant="ghost"
                  >
                    <ArrowDown aria-hidden className="size-3.5" />
                  </Button>
                </div>
              </div>
            );
          })
        )}
      </div>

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

      <div className="mt-4 border-t border-theme-card-border/60 pt-3">
        <div className="flex items-center justify-between">
          <h4 className="text-label-caps uppercase text-on-surface-variant">
            自定义补充模型
          </h4>
          <Button
            disabled={busy}
            onClick={() =>
              setCustomRows([
                ...customRows,
                { key: nextCustomKey(), slug: "", displayName: "" },
              ])
            }
            size="sm"
            variant="ghost"
          >
            <Plus aria-hidden className="mr-1.5 size-4" />
            新增模型
          </Button>
        </div>
        <p className="mt-1 text-label-caps text-on-surface-variant">
          接入内置清单与动态发现之外的私有模型：模型 Slug + 显示名称。
        </p>
        <div className="mt-2 flex flex-col gap-2">
          {customRows.length === 0 ? (
            <p className="text-body-sm text-on-surface-variant">
              还没有自定义模型。
            </p>
          ) : (
            customRows.map((entry) => (
              <div className="flex flex-wrap items-center gap-2" key={entry.key}>
                <Input
                  aria-label="模型 Slug"
                  onChange={(event) =>
                    setCustomRows(
                      customRows.map((row) =>
                        row.key === entry.key
                          ? { ...row, slug: event.target.value }
                          : row,
                      ),
                    )
                  }
                  placeholder={placeholders.slug}
                  spellCheck={false}
                  value={entry.slug}
                />
                <Input
                  aria-label="显示名称"
                  onChange={(event) =>
                    setCustomRows(
                      customRows.map((row) =>
                        row.key === entry.key
                          ? { ...row, displayName: event.target.value }
                          : row,
                      ),
                    )
                  }
                  placeholder={placeholders.displayName}
                  spellCheck={false}
                  value={entry.displayName}
                />
                <Button
                  aria-label={`删除自定义模型 ${entry.slug || "未命名"}`}
                  disabled={busy}
                  onClick={() =>
                    setCustomRows(
                      customRows.filter((row) => row.key !== entry.key),
                    )
                  }
                  size="icon-sm"
                  variant="ghost"
                >
                  <Trash2 aria-hidden className="size-3.5" />
                </Button>
              </div>
            ))
          )}
        </div>
        <div className="mt-2 flex justify-end">
          <Button
            disabled={busy}
            onClick={() => onSaveCustomModels(buildCustomModels(customRows))}
            size="sm"
            variant="default"
          >
            <Save aria-hidden className="mr-1.5 size-4" />
            保存自定义模型
          </Button>
        </div>
      </div>
    </Panel>
  );
}
