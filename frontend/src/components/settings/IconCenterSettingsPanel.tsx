import {
  Globe2,
  Loader2,
  Palette,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import {
  brandIconRegistryQueryOptions,
  iconRegistrySettingsQueryOptions,
  useResetBrandIconOverride,
  useResetIconRegistrySource,
  useSetIconRegistrySource,
  useSyncIconRegistry,
} from "../../app/query/brandIconQueries";
import { resolveAppIdentity } from "../../config/appIdentity";
import { useBrandIconRegistry } from "../../hooks/useBrandIconRegistry";
import {
  normalizeBrandKey,
  resolveBrandIcon,
} from "../../store/brandIcons/brandIconStore";
import { notify } from "../../store/notifications/notificationStore";
import { useAppUiStore } from "../../store/ui/appUiStore";
import type {
  BrandIconEntry,
  BrandIconSource,
  IconRegistryOrigin,
} from "../../types/brandIcons";
import { AppBrandBadge } from "../apps/AppBrandBadge";
import { PillTabs, type PillTabItem } from "../common/PillTabs";
import { Badge } from "../foundation/Badge";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { IconCenterOverrideModal } from "./IconCenterOverrideModal";

type IconFilterTab = "all" | "builtin" | "acp" | "user";

const ORIGIN_BADGE_LABELS: Record<IconRegistryOrigin, string> = {
  default: "默认",
  database: "自定义配置",
  env: "环境变量",
};

const SOURCE_BADGE_META: Record<
  BrandIconSource,
  { label: string; tone: "neutral" | "create" | "update" }
> = {
  builtin: { label: "内置", tone: "neutral" },
  remote: { label: "远程", tone: "update" },
  acp_market: { label: "ACP 缓存", tone: "neutral" },
  user: { label: "已自定义", tone: "create" },
};

function formatSyncTimestamp(value: string | null): string {
  if (!value) return "尚未同步";
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return value;
  return parsed.toLocaleString("zh-CN", { hour12: false });
}

function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function isBuiltinEntry(entry: BrandIconEntry): boolean {
  return entry.source === "builtin" || Boolean(resolveAppIdentity(entry.brandKey));
}

function isAcpEntry(entry: BrandIconEntry): boolean {
  return (
    entry.source === "acp_market" ||
    entry.source === "remote" ||
    !resolveAppIdentity(entry.brandKey)
  );
}

/**
 * 全局设置 -> 工作区「图标中心」面板（Issue 394）。
 *
 * 上半区管理远程图标清单源（`default / database / env` 来源、保存、恢复默认、立即同步），
 * 下半区展示全量合并后的品牌与 ACP 运行时图标，支持搜索、分类过滤、自定义编辑器与直达定位。
 */
export function IconCenterSettingsPanel() {
  const settingsQuery = useQuery(iconRegistrySettingsQueryOptions());
  const registryQuery = useQuery(brandIconRegistryQueryOptions());
  const localRegistry = useBrandIconRegistry();

  const setSourceMutation = useSetIconRegistrySource();
  const resetSourceMutation = useResetIconRegistrySource();
  const syncMutation = useSyncIconRegistry();
  const resetOverrideMutation = useResetBrandIconOverride();
  const taskCenter = useOptionalTaskCenter();

  const iconCenterTargetBrand = useAppUiStore(
    (state) => state.iconCenterTargetBrand,
  );
  const clearIconCenterTargetBrand = useAppUiStore(
    (state) => state.clearIconCenterTargetBrand,
  );

  const [sourceDraft, setSourceDraft] = useState("");
  const [sourceError, setSourceError] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [activeFilter, setActiveFilter] = useState<IconFilterTab>("all");
  const [highlightedBrandKey, setHighlightedBrandKey] = useState<string | null>(
    null,
  );
  const [editingEntry, setEditingEntry] = useState<BrandIconEntry | null>(null);
  const [createBrandKey, setCreateBrandKey] = useState<string | null>(null);
  const [modalOpen, setModalOpen] = useState(false);

  const itemRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const lastLoadedSourceRef = useRef<string | null>(null);

  const sourceView = settingsQuery.data;
  useEffect(() => {
    if (!sourceView) return;
    if (lastLoadedSourceRef.current !== sourceView.source) {
      lastLoadedSourceRef.current = sourceView.source;
      setSourceDraft(sourceView.source);
    }
  }, [sourceView]);

  const icons = useMemo(
    () => registryQuery.data?.icons ?? localRegistry.icons,
    [localRegistry.icons, registryQuery.data?.icons],
  );

  // 处理来自「已装运行时详情页」的一键定位跳转。
  useEffect(() => {
    if (!iconCenterTargetBrand) return;
    const normalized = normalizeBrandKey(iconCenterTargetBrand);
    const matched = resolveBrandIcon(normalized, {
      byKey: new Map(
        icons.flatMap((entry) => [
          [normalizeBrandKey(entry.brandKey), entry],
          ...entry.aliases.map((alias) => [normalizeBrandKey(alias), entry] as const),
        ]),
      ),
      icons,
      tenantId: "",
    });
    const resolvedKey = matched?.brandKey ?? normalized;
    setActiveFilter("all");
    setSearchQuery("");
    setHighlightedBrandKey(resolvedKey);
    clearIconCenterTargetBrand();
    if (!matched && resolvedKey) {
      setEditingEntry(null);
      setCreateBrandKey(resolvedKey);
      setModalOpen(true);
    } else {
      const targetNode = itemRefs.current.get(resolvedKey);
      targetNode?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
    }
  }, [clearIconCenterTargetBrand, iconCenterTargetBrand, icons]);

  const activeSyncTask = useMemo(
    () =>
      taskCenter?.activeTasks.find(
        (task) =>
          task.kind?.toLowerCase() === "brandiconsync" ||
          task.category === "system/brand_icons",
      ) ?? null,
    [taskCenter?.activeTasks],
  );

  const counts = useMemo(
    () => ({
      all: icons.length,
      builtin: icons.filter(isBuiltinEntry).length,
      acp: icons.filter(isAcpEntry).length,
      user: icons.filter((entry) => entry.customized).length,
    }),
    [icons],
  );

  const filterTabs: PillTabItem<IconFilterTab>[] = useMemo(
    () => [
      { id: "all", label: "全部", count: counts.all },
      { id: "builtin", label: "内置应用", count: counts.builtin },
      { id: "acp", label: "ACP 运行时", count: counts.acp },
      { id: "user", label: "已自定义", count: counts.user },
    ],
    [counts],
  );

  const filteredIcons = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return icons.filter((entry) => {
      if (activeFilter === "builtin" && !isBuiltinEntry(entry)) return false;
      if (activeFilter === "acp" && !isAcpEntry(entry)) return false;
      if (activeFilter === "user" && !entry.customized) return false;
      if (!q) return true;
      return (
        entry.brandKey.toLowerCase().includes(q) ||
        entry.displayName.toLowerCase().includes(q) ||
        entry.aliases.some((alias) => alias.toLowerCase().includes(q))
      );
    });
  }, [activeFilter, icons, searchQuery]);

  const effectiveSource = sourceView?.source ?? "";
  const trimmedDraft = sourceDraft.trim();
  const sourceDirty = trimmedDraft !== effectiveSource && trimmedDraft.length > 0;
  const sourceBusy =
    setSourceMutation.isPending ||
    resetSourceMutation.isPending ||
    syncMutation.isPending ||
    activeSyncTask !== null;

  const handleSaveSource = async () => {
    setSourceError(null);
    try {
      const updated = await setSourceMutation.mutateAsync(trimmedDraft);
      lastLoadedSourceRef.current = updated.source;
      setSourceDraft(updated.source);
      notify.success("远程图标源已保存");
    } catch (error) {
      const msg = errorMessage(error);
      setSourceError(msg);
      notify.error(msg, { dedupeKey: "settings:icon-registry-source" });
    }
  };

  const handleResetSource = async () => {
    setSourceError(null);
    try {
      const reset = await resetSourceMutation.mutateAsync();
      lastLoadedSourceRef.current = reset.source;
      setSourceDraft(reset.source);
      notify.success("已恢复默认图标源配置");
    } catch (error) {
      const msg = errorMessage(error);
      setSourceError(msg);
      notify.error(msg, { dedupeKey: "settings:icon-registry-source" });
    }
  };

  const handleSyncNow = async () => {
    setSourceError(null);
    try {
      await syncMutation.mutateAsync();
      notify.success("已提交远程图标同步任务");
    } catch (error) {
      const msg = errorMessage(error);
      setSourceError(msg);
      notify.error(msg, { dedupeKey: "settings:icon-registry-sync" });
    }
  };

  const handleResetBrand = async (brandKey: string) => {
    try {
      await resetOverrideMutation.mutateAsync(brandKey);
      notify.success(`已恢复 ${brandKey} 默认图标`);
    } catch (error) {
      notify.error(errorMessage(error));
    }
  };

  const openEditorForEntry = (entry: BrandIconEntry) => {
    setEditingEntry(entry);
    setCreateBrandKey(null);
    setModalOpen(true);
  };

  const openCreatorForBrand = (initialKey = "") => {
    setEditingEntry(null);
    setCreateBrandKey(initialKey);
    setModalOpen(true);
  };

  return (
    <div className="flex flex-col gap-5">
      <Panel className="overflow-hidden p-0" variant="default">
        <div className="flex items-start justify-between gap-4 border-b border-theme-card-border px-5 py-4">
          <div className="flex items-start gap-3">
            <span className="mt-0.5 text-primary-strong">
              <Globe2 size={18} />
            </span>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="text-body-md font-semibold text-on-surface">
                  远程图标清单源
                </h3>
                <Badge tone="neutral">
                  {ORIGIN_BADGE_LABELS[sourceView?.origin ?? "default"]}
                </Badge>
              </div>
              <p className="mt-1 text-caption text-on-surface-variant">
                留空时静默运行于内置种子与 ACP 离线缓存之上；支持 `https://` 或本地调试 `localhost` / `127.0.0.1` / `file://`。
              </p>
            </div>
          </div>
        </div>

        <div className="flex flex-col gap-3 px-5 py-4">
          <div className="flex flex-wrap items-center gap-2">
            <Input
              aria-label="远程图标清单 URL"
              className="min-w-64 flex-1"
              disabled={sourceView?.origin === "env"}
              onChange={(event) => {
                setSourceDraft(event.target.value);
                setSourceError(null);
              }}
              placeholder="https://example.com/icon-registry.json"
              value={sourceDraft}
            />
            <Button
              className="h-10 shrink-0"
              disabled={
                !sourceDirty || sourceBusy || sourceView?.origin === "env"
              }
              onClick={handleSaveSource}
              type="button"
              variant="outline"
            >
              保存
            </Button>
            <Button
              className="h-10 shrink-0 gap-1.5"
              disabled={sourceBusy || !sourceView?.storedSource}
              onClick={handleResetSource}
              type="button"
              variant="outline"
            >
              <RotateCcw className="size-3.5" />
              恢复默认
            </Button>
            <Button
              className="h-10 shrink-0 gap-1.5"
              disabled={sourceBusy}
              onClick={handleSyncNow}
              type="button"
              variant="default"
            >
              {syncMutation.isPending || activeSyncTask ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <RefreshCw className="size-3.5" />
              )}
              立即同步
            </Button>
          </div>

          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-caption text-on-surface-variant">
            <span>
              上次同步：{formatSyncTimestamp(sourceView?.lastSyncedAt ?? null)}
            </span>
            {typeof sourceView?.lastSyncedCount === "number" ? (
              <span>已同步：{sourceView.lastSyncedCount} 项</span>
            ) : null}
            {sourceError || sourceView?.lastError ? (
              <span className="text-status-delete" role="alert">
                {sourceError ?? sourceView?.lastError}
              </span>
            ) : null}
          </div>
        </div>
      </Panel>

      <Panel className="overflow-hidden p-0" variant="default">
        <div className="flex flex-col gap-3 border-b border-theme-card-border px-5 py-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <Palette className="size-4 text-primary-strong" />
              <h3 className="text-body-md font-semibold text-on-surface">
                品牌与运行时图标库
              </h3>
            </div>
            <Button
              className="h-9 gap-1.5 rounded-xl px-3 text-body-sm"
              onClick={() => openCreatorForBrand("")}
              type="button"
              variant="outline"
            >
              <Plus className="size-3.5" />
              自定义品牌 / ACP 实例
            </Button>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3">
            <PillTabs
              activeId={activeFilter}
              ariaLabel="图标分类筛选"
              items={filterTabs}
              onSelect={setActiveFilter}
              size="sm"
            />
            <div className="relative w-full sm:w-64">
              <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-on-surface-variant" />
              <Input
                aria-label="搜索图标品牌"
                className="pl-8"
                onChange={(event) => setSearchQuery(event.target.value)}
                placeholder="搜索品牌 ID、名称或别名"
                value={searchQuery}
              />
            </div>
          </div>
        </div>

        {filteredIcons.length === 0 ? (
          <div className="p-6">
            <EmptyState
              actions={
                searchQuery.trim() ? (
                  <Button
                    className="h-9 rounded-xl"
                    onClick={() =>
                      openCreatorForBrand(normalizeBrandKey(searchQuery))
                    }
                    type="button"
                    variant="outline"
                  >
                    <Plus className="mr-1.5 size-3.5" />
                    为「{normalizeBrandKey(searchQuery)}」创建自定义图标
                  </Button>
                ) : null
              }
              description="没有匹配的品牌或运行时条目，你可以直接为任意自定义 ACP 实例创建独立图标。"
              title="暂无匹配图标"
            />
          </div>
        ) : (
          <div className="divide-y divide-theme-card-border">
            {filteredIcons.map((entry) => {
              const sourceMeta = SOURCE_BADGE_META[entry.source];
              const isHighlighted = highlightedBrandKey === entry.brandKey;
              return (
                <div
                  className={
                    isHighlighted
                      ? "flex items-center justify-between gap-4 bg-primary/10 px-5 py-3.5 ring-1 ring-inset ring-primary/40"
                      : "flex items-center justify-between gap-4 px-5 py-3.5 transition-colors hover:bg-theme-nav-hover/60"
                  }
                  data-brand-key={entry.brandKey}
                  data-highlighted={isHighlighted ? "true" : undefined}
                  key={entry.brandKey}
                  ref={(node) => {
                    if (node) {
                      itemRefs.current.set(entry.brandKey, node);
                    } else {
                      itemRefs.current.delete(entry.brandKey);
                    }
                  }}
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3.5">
                    <AppBrandBadge
                      appKind={entry.brandKey}
                      className="size-10 shrink-0 rounded-xl"
                      displayName={entry.displayName}
                      tone="brand"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex min-w-0 flex-wrap items-center gap-2">
                        <TruncatedText className="text-body-sm font-semibold text-on-surface">
                          {entry.displayName}
                        </TruncatedText>
                        <Badge tone="neutral">{entry.brandKey}</Badge>
                        <Badge tone={sourceMeta.tone}>{sourceMeta.label}</Badge>
                      </div>
                      {entry.aliases.length > 0 ? (
                        <TruncatedText className="mt-0.5 text-caption text-on-surface-variant">
                          别名：{entry.aliases.join(" · ")}
                        </TruncatedText>
                      ) : null}
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    {entry.customized ? (
                      <Button
                        className="h-9 rounded-xl px-3 text-caption"
                        disabled={resetOverrideMutation.isPending}
                        onClick={() => handleResetBrand(entry.brandKey)}
                        type="button"
                        variant="outline"
                      >
                        恢复默认
                      </Button>
                    ) : null}
                    <Button
                      className="h-9 rounded-xl px-3.5 text-caption"
                      onClick={() => openEditorForEntry(entry)}
                      type="button"
                      variant={isHighlighted ? "default" : "outline"}
                    >
                      编辑
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </Panel>

      <IconCenterOverrideModal
        entry={editingEntry}
        initialBrandKey={createBrandKey ?? ""}
        onClose={() => {
          setModalOpen(false);
          setEditingEntry(null);
          setCreateBrandKey(null);
        }}
        open={modalOpen}
      />
    </div>
  );
}
