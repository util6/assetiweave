import React, { useMemo, useState } from "react";
import { Check, Copy, Database, Edit2, Eraser, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { PillTabs, type PillTabItem } from "@/components/common/PillTabs";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import { formatMoneyAmount } from "@/types/usage";
import type { BaseModelEntry, ModelPriceEntry } from "@/types/usage";
import { notify } from "@/store/notifications/notificationStore";
import {
  buildBaseModelPriceSavePayload,
  defaultCustomCurrencyForBase,
  getBasePricingStatusMeta,
  isBaseModelUnpriced,
  matchesBaseModelQuery,
  parseMoneyInput,
  type CustomFivePrices,
  type CustomPriceCurrency,
} from "./modelManagementAdapters";
import { BaseModelAliasesCell } from "./BaseModelAliasesCell";
import { TablePaginationFooter } from "./ModelManagementPrimitives";

const PAGE_SIZE = 15;

export type BasePricingFilter = "all" | "unpriced" | "custom";

interface EditDraft {
  currency: CustomPriceCurrency;
  inputPerMillion: string;
  outputPerMillion: string;
  cacheReadPerMillion: string;
  exactFivePrices: CustomFivePrices | null;
}

interface BaseModelPricingTableProps {
  baseModels: BaseModelEntry[];
  savingModel: boolean;
  onSaveModel: (entry: ModelPriceEntry) => Promise<void>;
  onClearCustomPrice: (modelId: string) => Promise<void>;
  onFillMissingCustomPrices: () => Promise<void>;
}

export const BaseModelPricingTable: React.FC<BaseModelPricingTableProps> = ({
  baseModels,
  savingModel,
  onSaveModel,
  onClearCustomPrice,
  onFillMissingCustomPrices,
}) => {
  const [filter, setFilter] = useState<BasePricingFilter>("all");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [page, setPage] = useState<number>(1);
  const [editingBaseId, setEditingBaseId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<EditDraft | null>(null);

  const counts = useMemo(() => {
    let unpriced = 0;
    let custom = 0;
    let fillable = 0;
    for (const base of baseModels) {
      if (isBaseModelUnpriced(base)) unpriced += 1;
      if (base.hasCustomPrice) custom += 1;
      if (!base.hasCustomPrice && base.hasApiPrice) fillable += 1;
    }
    return {
      all: baseModels.length,
      unpriced,
      custom,
      fillable,
    };
  }, [baseModels]);

  const tabItems = useMemo<PillTabItem<BasePricingFilter>[]>(
    () => [
      { id: "all", label: "全部", count: counts.all },
      { id: "unpriced", label: "未定价", count: counts.unpriced },
      { id: "custom", label: "已自定义", count: counts.custom },
    ],
    [counts],
  );

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return baseModels.filter((base) => {
      if (filter === "unpriced" && !isBaseModelUnpriced(base)) return false;
      if (filter === "custom" && !base.hasCustomPrice) return false;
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
    if (base.hasCustomPrice) {
      const currency = defaultCustomCurrencyForBase(base);
      const exact: CustomFivePrices = {
        inputPerMillion: base.customInputPerMillion ?? base.inputPerMillion,
        cacheReadPerMillion:
          base.customCacheReadPerMillion ?? base.cacheReadPerMillion,
        cacheWritePerMillion:
          base.customCacheWritePerMillion ?? base.cacheWritePerMillion,
        reasoningPerMillion:
          base.customReasoningPerMillion ?? base.reasoningPerMillion,
        outputPerMillion: base.customOutputPerMillion ?? base.outputPerMillion,
      };
      setEditDraft({
        currency,
        inputPerMillion: formatMoneyAmount(exact.inputPerMillion),
        outputPerMillion: formatMoneyAmount(exact.outputPerMillion),
        cacheReadPerMillion: formatMoneyAmount(exact.cacheReadPerMillion),
        exactFivePrices: exact,
      });
      return;
    }
    if (base.hasApiPrice) {
      const currency = defaultCustomCurrencyForBase(base);
      const inputVal = base.apiRawInputPerMillion ?? base.inputPerMillion;
      const outputVal = base.apiRawOutputPerMillion ?? base.outputPerMillion;
      const cacheReadVal =
        base.apiRawCacheReadPerMillion ?? base.cacheReadPerMillion;
      setEditDraft({
        currency,
        inputPerMillion: formatMoneyAmount(inputVal),
        outputPerMillion: formatMoneyAmount(outputVal),
        cacheReadPerMillion: formatMoneyAmount(cacheReadVal),
        exactFivePrices: null,
      });
      return;
    }
    setEditDraft({
      currency: "CNY",
      inputPerMillion: "0.00",
      outputPerMillion: "0.00",
      cacheReadPerMillion: "0.00",
      exactFivePrices: null,
    });
  };

  const handleFillRowFromApi = (base: BaseModelEntry) => {
    if (!base.hasApiPrice) return;
    const apiCur = base.apiRawCurrency?.trim().toUpperCase();
    const currency: CustomPriceCurrency = apiCur === "CNY" ? "CNY" : "USD";
    const exact: CustomFivePrices = {
      inputPerMillion: base.apiRawInputPerMillion ?? 0,
      cacheReadPerMillion: base.apiRawCacheReadPerMillion ?? 0,
      cacheWritePerMillion: base.apiRawCacheWritePerMillion ?? 0,
      reasoningPerMillion: base.apiRawReasoningPerMillion ?? 0,
      outputPerMillion: base.apiRawOutputPerMillion ?? 0,
    };
    setEditingBaseId(base.baseModelId);
    setEditDraft({
      currency,
      inputPerMillion: formatMoneyAmount(exact.inputPerMillion),
      outputPerMillion: formatMoneyAmount(exact.outputPerMillion),
      cacheReadPerMillion: formatMoneyAmount(exact.cacheReadPerMillion),
      exactFivePrices: exact,
    });
  };

  const handleCancelEdit = () => {
    setEditingBaseId(null);
    setEditDraft(null);
  };

  const handleSave = async (base: BaseModelEntry) => {
    if (!editDraft) return;
    const inputVal = parseMoneyInput(editDraft.inputPerMillion);
    const outputVal = parseMoneyInput(editDraft.outputPerMillion);
    const cacheVal = parseMoneyInput(editDraft.cacheReadPerMillion);

    if (inputVal === null || outputVal === null || cacheVal === null) {
      notify.error("单价必须为大于等于 0 的数字，且最多保留 6 位小数", {
        dedupeKey: "model-pricing-save-error",
      });
      return;
    }

    try {
      await onSaveModel(
        buildBaseModelPriceSavePayload(base, {
          currency: editDraft.currency,
          inputPerMillion: inputVal,
          outputPerMillion: outputVal,
          cacheReadPerMillion: cacheVal,
          exactFivePrices: editDraft.exactFivePrices,
        }),
      );
      setEditingBaseId(null);
      setEditDraft(null);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-save-error",
      });
    }
  };

  const handleClear = async (baseModelId: string) => {
    try {
      await onClearCustomPrice(baseModelId);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-clear-error",
      });
    }
  };

  const handleFillMissing = async () => {
    try {
      await onFillMissingCustomPrices();
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-fill-error",
      });
    }
  };

  return (
    <div className="flex flex-col gap-4">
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
                自定义价与 API 参考价彼此独立，互不覆盖；保存自定义价时支持选择
                USD 或 CNY 原币，并随全局汇率实时折算。
              </p>
            </div>
          </div>

          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={savingModel || counts.fillable === 0}
            onClick={() => void handleFillMissing()}
          >
            <Copy className="size-3.5" />
            未自定义项从 API 价填入
          </Button>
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

        <div className="overflow-x-auto rounded-2xl border border-theme-card-border/75 bg-theme-card-header/45">
          <table className="w-full border-collapse text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/75 bg-theme-control/45 text-caption font-medium text-on-surface-variant">
                <th className="px-3.5 py-2.5 whitespace-nowrap">厂商</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">底座模型</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">
                  关联原始模型
                </th>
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
                  const currencySymbol =
                    editDraft?.currency === "USD" ? "$" : "¥";
                  return (
                    <tr
                      key={base.baseModelId}
                      className="border-b border-theme-card-border/45 last:border-b-0 hover:bg-theme-control/35"
                    >
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        <Badge tone="neutral" className="font-mono uppercase">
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
                          <div className="inline-flex items-center justify-end gap-1">
                            <span className="text-caption text-on-surface-variant">
                              {currencySymbol}
                            </span>
                            <Input
                              type="number"
                              step="0.000001"
                              aria-label={`${base.baseModelId} 输入单价`}
                              value={editDraft.inputPerMillion}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  inputPerMillion: e.target.value,
                                  exactFivePrices: null,
                                })
                              }
                              className="h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                            />
                          </div>
                        ) : (
                          `¥${formatMoneyAmount(base.inputPerMillion)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 text-right font-mono tabular-nums whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <div className="inline-flex items-center justify-end gap-1">
                            <span className="text-caption text-on-surface-variant">
                              {currencySymbol}
                            </span>
                            <Input
                              type="number"
                              step="0.000001"
                              aria-label={`${base.baseModelId} 输出单价`}
                              value={editDraft.outputPerMillion}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  outputPerMillion: e.target.value,
                                  exactFivePrices: null,
                                })
                              }
                              className="h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                            />
                          </div>
                        ) : (
                          `¥${formatMoneyAmount(base.outputPerMillion)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 text-right font-mono tabular-nums whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <div className="inline-flex items-center justify-end gap-1">
                            <span className="text-caption text-on-surface-variant">
                              {currencySymbol}
                            </span>
                            <Input
                              type="number"
                              step="0.000001"
                              aria-label={`${base.baseModelId} 缓存读单价`}
                              value={editDraft.cacheReadPerMillion}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  cacheReadPerMillion: e.target.value,
                                  exactFivePrices: null,
                                })
                              }
                              className="h-9 w-24 rounded-xl text-right font-mono tabular-nums"
                            />
                          </div>
                        ) : (
                          `¥${formatMoneyAmount(base.cacheReadPerMillion)}`
                        )}
                      </td>
                      <td className="px-3.5 py-2.5 whitespace-nowrap">
                        {isEditing && editDraft ? (
                          <div
                            className="inline-flex items-center rounded-full border border-theme-control-border bg-theme-control/70 p-0.5"
                            role="group"
                            aria-label={`${base.baseModelId} 原币种`}
                          >
                            {(["CNY", "USD"] as const).map((cur) => {
                              const active = editDraft.currency === cur;
                              return (
                                <Button
                                  key={cur}
                                  type="button"
                                  variant="ghost"
                                  size="sm"
                                  aria-pressed={active}
                                  onClick={() =>
                                    setEditDraft({
                                      ...editDraft,
                                      currency: cur,
                                      exactFivePrices: null,
                                    })
                                  }
                                  className={`h-6 rounded-full px-2 text-[11px] font-mono font-semibold ${
                                    active
                                      ? "bg-primary/15 text-primary shadow-xs"
                                      : "text-on-surface-variant hover:text-on-surface"
                                  }`}
                                >
                                  {cur}
                                </Button>
                              );
                            })}
                          </div>
                        ) : (
                          <Badge
                            tone={statusMeta.tone}
                            className="normal-case tracking-normal"
                          >
                            <span>{statusMeta.label}</span>
                          </Badge>
                        )}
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
                              {base.hasCustomPrice ? (
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  disabled={savingModel}
                                  onClick={() =>
                                    void handleClear(base.baseModelId)
                                  }
                                >
                                  <Eraser className="size-3.5" />
                                  清空自定义
                                </Button>
                              ) : base.hasApiPrice ? (
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  disabled={savingModel}
                                  onClick={() => handleFillRowFromApi(base)}
                                >
                                  <Copy className="size-3.5" />从 API 价填入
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
