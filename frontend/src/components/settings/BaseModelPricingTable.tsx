import React, { useMemo, useState } from "react";
import { Check, Database, Edit2, Lock, Unlock, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { PillTabs, type PillTabItem } from "@/components/common/PillTabs";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import type { BaseModelEntry, ModelPriceEntry } from "@/types/usage";
import {
  buildBaseModelPriceSavePayload,
  getBasePricingStatusMeta,
  isBaseModelUnpriced,
  matchesBaseModelQuery,
} from "./modelManagementAdapters";
import { BaseModelAliasesCell } from "./BaseModelAliasesCell";
import {
  PricingPanelNotice,
  TablePaginationFooter,
  UnmatchedBindingsBanner,
} from "./ModelManagementPrimitives";

const PAGE_SIZE = 15;

export type BasePricingFilter = "all" | "unpriced" | "locked";

interface BaseModelPricingTableProps {
  baseModels: BaseModelEntry[];
  unmatchedRawCount: number;
  savingModel: boolean;
  notice: string | null;
  onOpenBindings?: () => void;
  onSaveModel: (entry: ModelPriceEntry) => Promise<void>;
  onSetPriceLock: (modelId: string, locked: boolean) => Promise<void>;
}

export const BaseModelPricingTable: React.FC<BaseModelPricingTableProps> = ({
  baseModels,
  unmatchedRawCount,
  savingModel,
  notice,
  onOpenBindings,
  onSaveModel,
  onSetPriceLock,
}) => {
  const [filter, setFilter] = useState<BasePricingFilter>("all");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [page, setPage] = useState<number>(1);
  const [editingBaseId, setEditingBaseId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<{
    inputPerMillion: string;
    outputPerMillion: string;
    cacheReadPerMillion: string;
  } | null>(null);
  const [localError, setLocalError] = useState<string | null>(null);

  const counts = useMemo(() => {
    let unpriced = 0;
    let locked = 0;
    for (const base of baseModels) {
      if (isBaseModelUnpriced(base)) unpriced += 1;
      if (base.priceLocked) locked += 1;
    }
    return {
      all: baseModels.length,
      unpriced,
      locked,
    };
  }, [baseModels]);

  const tabItems = useMemo<PillTabItem<BasePricingFilter>[]>(
    () => [
      { id: "all", label: "全部", count: counts.all },
      { id: "unpriced", label: "未定价", count: counts.unpriced },
      { id: "locked", label: "已锁定", count: counts.locked },
    ],
    [counts],
  );

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return baseModels.filter((base) => {
      if (filter === "unpriced" && !isBaseModelUnpriced(base)) return false;
      if (filter === "locked" && !base.priceLocked) return false;
      return matchesBaseModelQuery(base, q);
    });
  }, [baseModels, filter, searchQuery]);

  const totalPages = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE));
  const safePage = Math.min(page, totalPages);
  const paginated = useMemo(() => {
    const start = (safePage - 1) * PAGE_SIZE;
    return filtered.slice(start, start + PAGE_SIZE);
  }, [filtered, safePage]);

  const handleStartEdit = (base: BaseModelEntry) => {
    setEditingBaseId(base.baseModelId);
    setEditDraft({
      inputPerMillion: String(base.inputPerMillion),
      outputPerMillion: String(base.outputPerMillion),
      cacheReadPerMillion: String(base.cacheReadPerMillion),
    });
    setLocalError(null);
  };

  const handleCancelEdit = () => {
    setEditingBaseId(null);
    setEditDraft(null);
    setLocalError(null);
  };

  const handleSave = async (base: BaseModelEntry) => {
    if (!editDraft) return;
    const inputVal = parseFloat(editDraft.inputPerMillion);
    const outputVal = parseFloat(editDraft.outputPerMillion);
    const cacheVal = parseFloat(editDraft.cacheReadPerMillion);

    if (
      Number.isNaN(inputVal) ||
      Number.isNaN(outputVal) ||
      Number.isNaN(cacheVal) ||
      inputVal < 0 ||
      outputVal < 0 ||
      cacheVal < 0
    ) {
      setLocalError("单价必须为大于等于 0 的有效数字");
      return;
    }

    setLocalError(null);
    try {
      await onSaveModel(
        buildBaseModelPriceSavePayload(base, {
          inputPerMillion: inputVal,
          outputPerMillion: outputVal,
          cacheReadPerMillion: cacheVal,
        }),
      );
      setEditingBaseId(null);
      setEditDraft(null);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleUnlock = async (baseModelId: string) => {
    setLocalError(null);
    try {
      await onSetPriceLock(baseModelId, false);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="flex flex-col gap-4">
      <UnmatchedBindingsBanner
        unmatchedCount={unmatchedRawCount}
        actionHint="完成绑定后即可在此统一维护单价。"
        onOpenBindings={onOpenBindings}
      />

      <Panel variant="muted" padding="lg" className="flex flex-col gap-4">
        <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
              <Database className="size-4" />
            </span>
            <div>
              <h3 className="text-body-md font-semibold text-on-surface">
                规范底座价格台账
              </h3>
              <p className="text-caption text-on-surface-variant">
                按唯一规范底座去重成行。行内改价保存后自动锁定，解锁即回落参考价。
              </p>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <PillTabs
            size="sm"
            ariaLabel="底座价格筛选"
            items={tabItems}
            activeId={filter}
            onSelect={(next) => {
              setFilter(next);
              setPage(1);
            }}
          />
          <ToolbarSearch
            value={searchQuery}
            onChange={(value) => {
              setSearchQuery(value);
              setPage(1);
            }}
            placeholder="搜索底座模型、关联原始模型或厂商..."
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
                <th className="px-3.5 py-2.5 whitespace-nowrap">底座模型</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">关联原始模型</th>
                <th className="px-3.5 py-2.5 text-right whitespace-nowrap">
                  输入单价 (¥/1M)
                </th>
                <th className="px-3.5 py-2.5 text-right whitespace-nowrap">
                  输出单价 (¥/1M)
                </th>
                <th className="px-3.5 py-2.5 text-right whitespace-nowrap">
                  缓存读单价 (¥/1M)
                </th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">状态</th>
                <th className="px-3.5 py-2.5 text-right whitespace-nowrap">
                  操作
                </th>
              </tr>
            </thead>
            <tbody>
              {paginated.length === 0 ? (
                <tr>
                  <td
                    colSpan={8}
                    className="px-4 py-10 text-center text-caption text-on-surface-variant"
                  >
                    暂无符合条件的规范底座模型
                  </td>
                </tr>
              ) : (
                paginated.map((base) => {
                  const isEditing = editingBaseId === base.baseModelId;
                  const statusMeta = getBasePricingStatusMeta(base);
                  return (
                    <tr
                      key={base.baseModelId}
                      className="border-b border-theme-card-border/45 last:border-b-0 hover:bg-theme-control/35"
                    >
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        <Badge
                          tone="neutral"
                          className="font-mono uppercase"
                        >
                          {base.provider || "local"}
                        </Badge>
                      </td>
                      <td className="px-3.5 py-2.5">
                        <TruncatedText className="max-w-44 font-mono text-body-sm font-medium text-on-surface">
                          {base.baseModelId}
                        </TruncatedText>
                      </td>
                      <td className="px-3.5 py-2.5">
                        <BaseModelAliasesCell rawModels={base.rawModels} />
                      </td>
                      <td className="px-3.5 py-2.5 text-right font-mono tabular-nums whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <Input
                            type="number"
                            step="0.01"
                            aria-label={`${base.baseModelId} 输入单价`}
                            value={editDraft.inputPerMillion}
                            onChange={(e) =>
                              setEditDraft({
                                ...editDraft,
                                inputPerMillion: e.target.value,
                              })
                            }
                            className="ml-auto h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                          />
                        ) : (
                          `¥${base.inputPerMillion.toFixed(2)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 text-right font-mono tabular-nums whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <Input
                            type="number"
                            step="0.01"
                            aria-label={`${base.baseModelId} 输出单价`}
                            value={editDraft.outputPerMillion}
                            onChange={(e) =>
                              setEditDraft({
                                ...editDraft,
                                outputPerMillion: e.target.value,
                              })
                            }
                            className="ml-auto h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                          />
                        ) : (
                          `¥${base.outputPerMillion.toFixed(2)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 text-right font-mono tabular-nums whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <Input
                            type="number"
                            step="0.01"
                            aria-label={`${base.baseModelId} 缓存读单价`}
                            value={editDraft.cacheReadPerMillion}
                            onChange={(e) =>
                              setEditDraft({
                                ...editDraft,
                                cacheReadPerMillion: e.target.value,
                              })
                            }
                            className="ml-auto h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                          />
                        ) : (
                          `¥${base.cacheReadPerMillion.toFixed(2)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        <Badge
                          tone={statusMeta.tone}
                          className="gap-1 normal-case tracking-normal"
                        >
                          {statusMeta.locked ? (
                            <Lock className="size-3 shrink-0" />
                          ) : null}
                          <span>{statusMeta.label}</span>
                        </Badge>
                      </td>
                      <td className="px-3.5 py-2.5 text-right whitespace-nowrap">
                        <div className="inline-flex items-center justify-end gap-1.5">
                          {isEditing ? (
                            <>
                              <Button
                                type="button"
                                variant="default"
                                size="sm"
                                disabled={savingModel}
                                onClick={() => void handleSave(base)}
                              >
                                <Check className="size-3.5" />
                                保存
                              </Button>
                              <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={savingModel}
                                onClick={handleCancelEdit}
                              >
                                <X className="size-3.5" />
                                取消
                              </Button>
                            </>
                          ) : (
                            <>
                              <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={savingModel}
                                onClick={() => handleStartEdit(base)}
                              >
                                <Edit2 className="size-3.5" />
                                编辑
                              </Button>
                              {base.priceLocked ? (
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  disabled={savingModel}
                                  onClick={() =>
                                    void handleUnlock(base.baseModelId)
                                  }
                                >
                                  <Unlock className="size-3.5" />
                                  解锁
                                </Button>
                              ) : null}
                            </>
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
          unitLabel="个规范底座"
          page={safePage}
          totalPages={totalPages}
          onPageChange={setPage}
        />
      </Panel>
    </div>
  );
};
