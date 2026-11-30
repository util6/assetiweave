import React, { useMemo, useState } from "react";
import { Eye, EyeOff, Link2, RotateCcw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { PillTabs, type PillTabItem } from "@/components/common/PillTabs";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import type { BaseModelEntry, RawModelBindingEntry } from "@/types/usage";
import {
  classifyRawBinding,
  getRawMatchSourceMeta,
  matchesRawBindingQuery,
} from "./modelManagementAdapters";
import { ModelRebindPickerDialog } from "./ModelRebindPickerDialog";
import {
  PricingPanelNotice,
  TablePaginationFooter,
} from "./ModelManagementPrimitives";

const PAGE_SIZE = 15;

export type RawBindingsFilter =
  | "all"
  | "unmatched"
  | "manual_rebind"
  | "ignored";

interface ModelBindingsTableProps {
  rawModels: RawModelBindingEntry[];
  baseModels: BaseModelEntry[];
  savingModel: boolean;
  notice: string | null;
  onRebindModel: (
    rawModel: string,
    targetModelId: string | null,
  ) => Promise<void>;
  onSetModelIgnored: (
    rawModel: string,
    provider: string | null,
    ignored: boolean,
  ) => Promise<void>;
}

export const ModelBindingsTable: React.FC<ModelBindingsTableProps> = ({
  rawModels,
  baseModels,
  savingModel,
  notice,
  onRebindModel,
  onSetModelIgnored,
}) => {
  const [filter, setFilter] = useState<RawBindingsFilter>("all");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [page, setPage] = useState<number>(1);
  const [localError, setLocalError] = useState<string | null>(null);
  const [pickerTarget, setPickerTarget] =
    useState<RawModelBindingEntry | null>(null);
  const [pickerError, setPickerError] = useState<string | null>(null);

  const counts = useMemo(() => {
    let unmatched = 0;
    let manualRebind = 0;
    let ignored = 0;
    for (const item of rawModels) {
      const category = classifyRawBinding(item);
      if (category === "ignored") ignored += 1;
      else if (category === "unmatched") unmatched += 1;
      else if (category === "manual_rebind") manualRebind += 1;
    }
    return {
      all: rawModels.length,
      unmatched,
      manualRebind,
      ignored,
    };
  }, [rawModels]);

  const tabItems = useMemo<PillTabItem<RawBindingsFilter>[]>(
    () => [
      { id: "all", label: "全部", count: counts.all },
      { id: "unmatched", label: "未匹配", count: counts.unmatched },
      { id: "manual_rebind", label: "手动改绑", count: counts.manualRebind },
      { id: "ignored", label: "已忽略", count: counts.ignored },
    ],
    [counts],
  );

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return rawModels.filter((entry) => {
      const category = classifyRawBinding(entry);
      if (filter !== "all" && category !== filter) return false;
      return matchesRawBindingQuery(entry, q);
    });
  }, [rawModels, filter, searchQuery]);

  const totalPages = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE));
  const safePage = Math.min(page, totalPages);
  const paginated = useMemo(() => {
    const start = (safePage - 1) * PAGE_SIZE;
    return filtered.slice(start, start + PAGE_SIZE);
  }, [filtered, safePage]);

  const handleFilterChange = (next: RawBindingsFilter) => {
    setFilter(next);
    setPage(1);
  };

  const handleSearchChange = (value: string) => {
    setSearchQuery(value);
    setPage(1);
  };

  const handlePickerSelect = async (targetModelId: string | null) => {
    if (!pickerTarget) return;
    setPickerError(null);
    try {
      await onRebindModel(pickerTarget.rawModel, targetModelId);
      setPickerTarget(null);
    } catch (err) {
      setPickerError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleResetAuto = async (rawModel: string) => {
    setLocalError(null);
    try {
      await onRebindModel(rawModel, null);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleIgnoreToggle = async (
    entry: RawModelBindingEntry,
    ignored: boolean,
  ) => {
    setLocalError(null);
    try {
      await onSetModelIgnored(
        entry.rawModel,
        entry.provider || null,
        ignored,
      );
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <>
      <Panel variant="muted" padding="lg" className="flex flex-col gap-4">
        <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
              <Link2 className="size-4" />
            </span>
            <div>
              <h3 className="text-body-md font-semibold text-on-surface">
                原始模型与底座匹配
              </h3>
              <p className="text-caption text-on-surface-variant">
                仅展示本地真实出现的原始模型，支持手动改绑规范底座或对任意非忽略原始模型执行忽略与恢复。
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Badge
              tone="primary"
              className="font-mono tabular-nums normal-case tracking-normal"
            >
              原始模型: {counts.all} 条
            </Badge>
            {counts.unmatched > 0 && (
              <Badge
                tone="conflict"
                className="font-mono tabular-nums normal-case tracking-normal"
              >
                未匹配: {counts.unmatched} 条
              </Badge>
            )}
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <PillTabs
            size="sm"
            ariaLabel="原始模型匹配筛选"
            items={tabItems}
            activeId={filter}
            onSelect={handleFilterChange}
          />
          <ToolbarSearch
            value={searchQuery}
            onChange={handleSearchChange}
            placeholder="搜索原始模型、匹配底座或厂商..."
          />
        </div>

        {notice ? (
          <PricingPanelNotice notice={{ type: "success", text: notice }} />
        ) : null}
        {localError ? (
          <PricingPanelNotice notice={{ type: "error", text: localError }} />
        ) : null}

        <div className="overflow-x-auto rounded-2xl border border-theme-card-border/75 bg-theme-card-header/45">
          <table className="w-full border-collapse text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/75 bg-theme-control/45 text-caption font-medium text-on-surface-variant">
                <th className="px-3.5 py-2.5 whitespace-nowrap">厂商</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">原始模型名</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">匹配底座模型</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">匹配方式</th>
                <th className="px-3.5 py-2.5 text-right whitespace-nowrap">
                  操作
                </th>
              </tr>
            </thead>
            <tbody>
              {paginated.length === 0 ? (
                <tr>
                  <td
                    colSpan={5}
                    className="px-4 py-10 text-center text-caption text-on-surface-variant"
                  >
                    暂无符合条件的原始模型记录
                  </td>
                </tr>
              ) : (
                paginated.map((entry) => {
                  const category = classifyRawBinding(entry);
                  const sourceMeta = getRawMatchSourceMeta(entry);
                  const isIgnored = category === "ignored";
                  const isManual = category === "manual_rebind";
                  return (
                    <tr
                      key={`${entry.provider}::${entry.rawModel}`}
                      className="border-b border-theme-card-border/45 last:border-b-0 hover:bg-theme-control/35"
                    >
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        <Badge
                          tone="neutral"
                          className="font-mono uppercase"
                        >
                          {entry.provider || "local"}
                        </Badge>
                      </td>
                      <td className="px-3.5 py-2.5">
                        <TruncatedText className="max-w-56 font-mono text-body-sm text-on-surface">
                          {entry.rawModel}
                        </TruncatedText>
                      </td>
                      <td className="px-3.5 py-2.5">
                        {entry.matchedModelId ? (
                          <TruncatedText className="max-w-52 font-mono text-body-sm text-on-surface-variant">
                            {entry.matchedModelId}
                          </TruncatedText>
                        ) : (
                          <span className="text-caption text-outline">—</span>
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        <Badge
                          tone={sourceMeta.tone}
                          className="normal-case tracking-normal"
                        >
                          {sourceMeta.label}
                        </Badge>
                      </td>
                      <td className="px-3.5 py-2.5 text-right whitespace-nowrap">
                        <div className="inline-flex items-center justify-end gap-1.5">
                          {!isIgnored && (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={savingModel}
                              onClick={() => {
                                setPickerError(null);
                                setPickerTarget(entry);
                              }}
                            >
                              <Link2 className="size-3.5" />
                              改绑
                            </Button>
                          )}
                          {isManual && (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={savingModel}
                              onClick={() => void handleResetAuto(entry.rawModel)}
                            >
                              <RotateCcw className="size-3.5" />
                              恢复自动
                            </Button>
                          )}
                          {isIgnored ? (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={savingModel}
                              onClick={() =>
                                void handleIgnoreToggle(entry, false)
                              }
                            >
                              <Eye className="size-3.5" />
                              恢复
                            </Button>
                          ) : (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              disabled={savingModel}
                              onClick={() =>
                                void handleIgnoreToggle(entry, true)
                              }
                            >
                              <EyeOff className="size-3.5" />
                              忽略
                            </Button>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>

        <TablePaginationFooter
          totalItems={filtered.length}
          unitLabel="条记录"
          page={safePage}
          totalPages={totalPages}
          onPageChange={setPage}
        />
      </Panel>

      {pickerTarget && (
        <ModelRebindPickerDialog
          targetEntry={pickerTarget}
          baseModels={baseModels}
          saving={savingModel}
          error={pickerError}
          onSelect={handlePickerSelect}
          onClose={() => {
            setPickerTarget(null);
            setPickerError(null);
          }}
        />
      )}
    </>
  );
};
