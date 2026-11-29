import React, { useState, useMemo } from "react";
import {
  Search,
  Check,
  Edit2,
  X,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Database,
  Sparkles,
  Link2,
  RotateCcw,
  Unlock,
  EyeOff,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { ModelPriceEntry, ModelTagDefinition } from "@/types/usage";
import {
  getRawModelName,
  getReferenceModelId,
  matchesModelPricingQuery,
  ModelRebindPickerDialog,
} from "./ModelRebindPickerDialog";
import { ModelTagCell } from "./ModelTagCell";

const PAGE_SIZE = 15;

interface ModelPricingTableProps {
  localModels: ModelPriceEntry[];
  modelTags?: ModelTagDefinition[];
  onSaveModel: (entry: ModelPriceEntry) => Promise<void>;
  onRebindModel?: (
    rawModel: string,
    targetModelId: string | null,
  ) => Promise<void>;
  onSetPriceLock?: (modelId: string, locked: boolean) => Promise<void>;
  onSetModelIgnored?: (
    rawModel: string,
    provider: string | null,
    ignored: boolean,
  ) => Promise<void>;
  onSetModelTags?: (modelId: string, tagIds: string[]) => Promise<void>;
  onOpenCreateTag?: () => void;
  savingModel: boolean;
  notice: string | null;
}

function getMatchSourceMeta(entry: ModelPriceEntry): {
  label: string;
  tone: "neutral" | "primary" | "create" | "update";
} {
  if (entry.isIgnored || entry.matchSource === "ignored") {
    return { label: "已忽略", tone: "neutral" };
  }
  if (entry.isManualRebind || entry.matchSource === "manual_rebind") {
    return { label: "手动改绑", tone: "primary" };
  }
  if (entry.matchSource === "user_override") {
    return { label: "自定义锁定", tone: "primary" };
  }
  if (entry.matchSource === "auto_matched") {
    return { label: "自动匹配", tone: "create" };
  }
  return { label: "未匹配", tone: "update" };
}

function getLocalPricingStatusMeta(entry: ModelPriceEntry): {
  label: string;
  tone: "create" | "update";
} {
  if (entry.isIgnored) {
    return { label: "已定价（免费）", tone: "create" };
  }
  if (
    entry.priceLocked &&
    entry.inputPerMillion === 0 &&
    entry.outputPerMillion === 0
  ) {
    return { label: "已定价（免费）", tone: "create" };
  }
  if (
    !entry.matchedModelId ||
    entry.matchSource === "unmatched" ||
    (!entry.priceLocked &&
      entry.inputPerMillion === 0 &&
      entry.outputPerMillion === 0)
  ) {
    return { label: "未定价", tone: "update" };
  }
  return { label: "已生效", tone: "create" };
}

export const ModelPricingTable: React.FC<ModelPricingTableProps> = ({
  localModels,
  modelTags = [],
  onSaveModel,
  onRebindModel,
  onSetPriceLock,
  onSetModelIgnored,
  onSetModelTags,
  onOpenCreateTag,
  savingModel,
  notice,
}) => {
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [page, setPage] = useState<number>(1);
  const [editingKey, setEditingKey] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<{
    inputPerMillion: string;
    outputPerMillion: string;
    cacheReadPerMillion: string;
  } | null>(null);
  const [localError, setLocalError] = useState<string | null>(null);

  // Searchable base-model picker state
  const [pickerTargetEntry, setPickerTargetEntry] =
    useState<ModelPriceEntry | null>(null);
  const [pickerError, setPickerError] = useState<string | null>(null);

  const handleStartEdit = (entry: ModelPriceEntry) => {
    if (entry.isIgnored) return;
    const key = `${entry.provider}::${getRawModelName(entry)}`;
    setEditingKey(key);
    setEditDraft({
      inputPerMillion: String(entry.inputPerMillion),
      outputPerMillion: String(entry.outputPerMillion),
      cacheReadPerMillion: String(entry.cacheReadPerMillion),
    });
    setLocalError(null);
  };

  const handleCancelEdit = () => {
    setEditingKey(null);
    setEditDraft(null);
    setLocalError(null);
  };

  const handleSave = async (original: ModelPriceEntry) => {
    if (!editDraft) return;
    const inputVal = parseFloat(editDraft.inputPerMillion);
    const outputVal = parseFloat(editDraft.outputPerMillion);
    const cacheVal = parseFloat(editDraft.cacheReadPerMillion);

    if (
      isNaN(inputVal) ||
      isNaN(outputVal) ||
      isNaN(cacheVal) ||
      inputVal < 0 ||
      outputVal < 0 ||
      cacheVal < 0
    ) {
      setLocalError("单价值必须为非负有效数字");
      return;
    }

    try {
      const updated: ModelPriceEntry = {
        ...original,
        inputPerMillion: inputVal,
        outputPerMillion: outputVal,
        cacheReadPerMillion: cacheVal,
      };
      await onSaveModel(updated);
      setEditingKey(null);
      setEditDraft(null);
      setLocalError(null);
    } catch (err) {
      setLocalError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleOpenPicker = (entry: ModelPriceEntry) => {
    setPickerTargetEntry(entry);
    setPickerError(null);
    setLocalError(null);
  };

  const handleClosePicker = () => {
    setPickerTargetEntry(null);
    setPickerError(null);
  };

  const handleSelectPickerModel = async (targetModelId: string | null) => {
    if (!pickerTargetEntry || !onRebindModel) return;
    const rawName = getRawModelName(pickerTargetEntry);
    try {
      await onRebindModel(rawName, targetModelId);
      setPickerTargetEntry(null);
      setPickerError(null);
      setLocalError(null);
    } catch (err) {
      setPickerError(err instanceof Error ? err.message : String(err));
    }
  };

  const filteredModels = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return localModels;
    return localModels.filter((m) =>
      matchesModelPricingQuery(m, query, modelTags),
    );
  }, [localModels, searchQuery, modelTags]);

  const totalPages = Math.max(1, Math.ceil(filteredModels.length / PAGE_SIZE));
  const currentPage = Math.min(page, totalPages);
  const pagedModels = useMemo(() => {
    const start = (currentPage - 1) * PAGE_SIZE;
    return filteredModels.slice(start, start + PAGE_SIZE);
  }, [filteredModels, currentPage]);

  return (
    <Panel variant="default" className="p-5 rounded-2xl flex flex-col gap-4">
      {/* 头部：标题与检索 */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <span className="grid size-8 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
            <Database className="h-4 w-4" />
          </span>
          <div>
            <h3 className="text-body-md font-semibold text-on-surface">
              本地模型资费设置
            </h3>
            <p className="text-caption text-on-surface-variant">
              聚焦本地会话实际使用的原始模型，支持底座改绑、锁定单价（🔒）及忽略异常文本（元/百万
              tokens）。
            </p>
          </div>
        </div>

        <div className="relative w-full sm:w-60">
          <Search className="absolute left-3 top-1/2 -translate-y-1/2 h-4 w-4 text-outline" />
          <Input
            value={searchQuery}
            onChange={(e) => {
              setSearchQuery(e.target.value);
              setPage(1);
            }}
            placeholder="搜索模型或厂商..."
            className="pl-9 h-9 rounded-xl bg-theme-control border-theme-control-border text-caption"
          />
        </div>
      </div>

      {(notice || localError) && (
        <div
          className={`flex items-center gap-2 rounded-xl border p-3 text-caption ${
            localError
              ? "border-destructive/30 bg-destructive/10 text-destructive"
              : "border-primary/30 bg-primary/10 text-primary"
          }`}
        >
          <CheckCircle2 className="h-4 w-4 shrink-0" />
          <span>{localError || notice}</span>
        </div>
      )}

      {/* 表格主体 */}
      <div
        tabIndex={0}
        role="region"
        aria-label="本地模型资费表"
        className="overflow-x-auto rounded-xl border border-theme-card-border/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
      >
        <table className="w-full text-left text-body-sm border-collapse">
          <thead>
            <tr className="border-b border-theme-card-border/60 bg-theme-card-header/60 text-caption font-medium text-on-surface-variant">
              <th scope="col" className="py-2.5 px-3">
                厂商
              </th>
              <th scope="col" className="py-2.5 px-3">
                原始模型名
              </th>
              <th scope="col" className="py-2.5 px-3">
                匹配模型
              </th>
              <th scope="col" className="py-2.5 px-3">
                标签
              </th>
              <th scope="col" className="py-2.5 px-3 text-right">
                输入单价 (¥/1M)
              </th>
              <th scope="col" className="py-2.5 px-3 text-right">
                输出单价 (¥/1M)
              </th>
              <th scope="col" className="py-2.5 px-3 text-right">
                缓存读单价 (¥/1M)
              </th>
              <th scope="col" className="py-2.5 px-3 text-center">
                状态
              </th>
              <th scope="col" className="py-2.5 px-3 text-center">
                操作
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-theme-card-border/40">
            {pagedModels.length === 0 ? (
              <tr>
                <td
                  colSpan={9}
                  className="py-10 text-center text-on-surface-variant text-caption"
                >
                  <div className="flex flex-col items-center justify-center gap-2">
                    <Sparkles className="h-6 w-6 text-primary/40" />
                    <p className="font-medium text-on-surface">
                      暂无本地使用的模型记录
                    </p>
                    <p className="text-on-surface-variant max-w-sm">
                      当您在会话中产生交互用量，或从外部数据源导入历史会话后，模型将自动收录于此。
                    </p>
                  </div>
                </td>
              </tr>
            ) : (
              pagedModels.map((entry) => {
                const rawName = getRawModelName(entry);
                // 每行必须独立成条（同一底座 N 条原始写法），行 key 只由厂商+原始名决定。
                const key = `${entry.provider}::${rawName}`;
                const rowEditKey = `${entry.provider}::${rawName}`;
                const isEditing = editingKey === rowEditKey;
                const matchMeta = getMatchSourceMeta(entry);
                const statusMeta = getLocalPricingStatusMeta(entry);
                const baseModelId = getReferenceModelId(entry);
                const isUnmatchedOrDirty =
                  !entry.isIgnored &&
                  (!entry.matchedModelId || entry.matchSource === "unmatched");

                return (
                  <tr
                    key={key}
                    className="hover:bg-theme-control/40 transition-colors"
                  >
                    <td className="py-2.5 px-3 align-middle">
                      <Badge
                        tone="neutral"
                        className="rounded-full px-2 py-0.5 text-caption font-mono uppercase bg-theme-control/60"
                      >
                        {entry.provider}
                      </Badge>
                    </td>

                    {/* 原始模型名 */}
                    <td className="py-2.5 px-3 align-middle font-mono text-code-sm text-on-surface font-medium max-w-[210px]">
                      <TruncatedText>{rawName}</TruncatedText>
                    </td>

                    {/* 匹配模型 + 搜索选底座 + 恢复自动 */}
                    <td className="py-2.5 px-3 align-middle">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <TruncatedText
                          className="font-mono text-code-sm text-on-surface max-w-[180px]"
                          tooltip={entry.matchedModelId || "未匹配"}
                        >
                          {entry.matchedModelId ||
                            (entry.isIgnored ? "已忽略" : "未匹配")}
                        </TruncatedText>
                        <Badge
                          tone={matchMeta.tone}
                          className="rounded-full px-2 py-0.5 text-[11px] font-medium normal-case"
                        >
                          {matchMeta.label}
                        </Badge>
                        {!entry.isIgnored && onRebindModel && (
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={savingModel}
                            onClick={() => handleOpenPicker(entry)}
                            className="h-7 rounded-xl px-2 text-caption"
                            aria-label={`改绑 ${rawName}`}
                          >
                            <Link2 className="h-3 w-3 mr-1" />
                            改绑
                          </Button>
                        )}
                        {entry.isManualRebind &&
                          !entry.isIgnored &&
                          onRebindModel && (
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={savingModel}
                              onClick={() => void onRebindModel(rawName, null)}
                              className="h-7 rounded-xl px-2 text-caption text-on-surface-variant hover:text-primary"
                              aria-label={`恢复自动 ${rawName}`}
                            >
                              <RotateCcw className="h-3 w-3 mr-1" />
                              恢复自动
                            </Button>
                          )}
                      </div>
                    </td>

                    {/* 标签 */}
                    <td className="py-2.5 px-3 align-middle">
                      <ModelTagCell
                        entry={entry}
                        modelTags={modelTags}
                        saving={savingModel}
                        onSetModelTags={onSetModelTags}
                        onOpenCreateTag={onOpenCreateTag}
                      />
                    </td>

                    <td className="py-2.5 px-3 align-middle text-right font-mono">
                      {isEditing && editDraft ? (
                        <Input
                          type="number"
                          step="0.01"
                          min="0"
                          value={editDraft.inputPerMillion}
                          onChange={(e) =>
                            setEditDraft((d) =>
                              d
                                ? { ...d, inputPerMillion: e.target.value }
                                : null,
                            )
                          }
                          className="h-8 w-24 ml-auto text-right text-code-sm rounded-xl"
                        />
                      ) : (
                        <span className="text-on-surface">
                          ¥{entry.inputPerMillion.toFixed(2)}
                        </span>
                      )}
                    </td>

                    <td className="py-2.5 px-3 align-middle text-right font-mono">
                      {isEditing && editDraft ? (
                        <Input
                          type="number"
                          step="0.01"
                          min="0"
                          value={editDraft.outputPerMillion}
                          onChange={(e) =>
                            setEditDraft((d) =>
                              d
                                ? { ...d, outputPerMillion: e.target.value }
                                : null,
                            )
                          }
                          className="h-8 w-24 ml-auto text-right text-code-sm rounded-xl"
                        />
                      ) : (
                        <span className="text-on-surface">
                          ¥{entry.outputPerMillion.toFixed(2)}
                        </span>
                      )}
                    </td>

                    <td className="py-2.5 px-3 align-middle text-right font-mono">
                      {isEditing && editDraft ? (
                        <Input
                          type="number"
                          step="0.01"
                          min="0"
                          value={editDraft.cacheReadPerMillion}
                          onChange={(e) =>
                            setEditDraft((d) =>
                              d
                                ? { ...d, cacheReadPerMillion: e.target.value }
                                : null,
                            )
                          }
                          className="h-8 w-24 ml-auto text-right text-code-sm rounded-xl"
                        />
                      ) : (
                        <span className="text-on-surface-variant">
                          ¥{entry.cacheReadPerMillion.toFixed(2)}
                        </span>
                      )}
                    </td>

                    <td className="py-2.5 px-3 align-middle text-center">
                      <div className="flex flex-wrap items-center justify-center gap-1.5">
                        <Badge
                          tone={statusMeta.tone}
                          className="rounded-full px-2 py-0.5 text-caption font-medium normal-case"
                        >
                          {statusMeta.label}
                        </Badge>
                        {entry.isIgnored && (
                          <Badge
                            tone="neutral"
                            className="rounded-full px-2 py-0.5 text-[11px] font-medium normal-case"
                          >
                            已忽略
                          </Badge>
                        )}
                        {!entry.isIgnored && (
                          <Badge
                            tone={entry.priceLocked ? "primary" : "neutral"}
                            className="rounded-full px-2 py-0.5 text-[11px] font-medium normal-case"
                          >
                            {entry.priceLocked ? "🔒 已锁定" : "🔓 未锁定"}
                          </Badge>
                        )}
                      </div>
                    </td>

                    <td className="py-2.5 px-3 align-middle text-center">
                      {isEditing ? (
                        <div className="flex items-center justify-center gap-1">
                          <Tooltip>
                            <TooltipTrigger asChild>
                              <Button
                                variant="default"
                                size="sm"
                                onClick={() => void handleSave(entry)}
                                disabled={savingModel}
                                className="h-8 w-8 p-0 rounded-xl shadow-sm"
                                aria-label="保存"
                              >
                                <Check className="h-3.5 w-3.5" />
                              </Button>
                            </TooltipTrigger>
                            <TooltipContent>保存</TooltipContent>
                          </Tooltip>
                          <Tooltip>
                            <TooltipTrigger asChild>
                              <Button
                                variant="outline"
                                size="sm"
                                onClick={handleCancelEdit}
                                disabled={savingModel}
                                className="h-8 w-8 p-0 rounded-xl"
                                aria-label="取消"
                              >
                                <X className="h-3.5 w-3.5" />
                              </Button>
                            </TooltipTrigger>
                            <TooltipContent>取消</TooltipContent>
                          </Tooltip>
                        </div>
                      ) : (
                        <div className="flex items-center justify-center gap-1">
                          {!entry.isIgnored && (
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={savingModel}
                              onClick={() => handleStartEdit(entry)}
                              className="h-8 px-2 text-caption rounded-xl text-on-surface-variant hover:text-primary"
                            >
                              <Edit2 className="h-3.5 w-3.5 mr-1" />
                              编辑
                            </Button>
                          )}
                          {entry.priceLocked &&
                            !entry.isIgnored &&
                            onSetPriceLock && (
                              <Button
                                variant="outline"
                                size="sm"
                                disabled={savingModel}
                                onClick={() =>
                                  void onSetPriceLock(baseModelId, false)
                                }
                                className="h-8 px-2 text-caption rounded-xl"
                                aria-label="解锁并回落参考单价"
                              >
                                <Unlock className="h-3.5 w-3.5 mr-1" />
                                解锁
                              </Button>
                            )}
                          {isUnmatchedOrDirty && onSetModelIgnored && (
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={savingModel}
                              onClick={() =>
                                void onSetModelIgnored(
                                  rawName,
                                  entry.provider || null,
                                  true,
                                )
                              }
                              className="h-8 px-2 text-caption rounded-xl text-on-surface-variant hover:text-destructive"
                              aria-label="忽略该原始模型（不计费）"
                            >
                              <EyeOff className="h-3.5 w-3.5 mr-1" />
                              忽略
                            </Button>
                          )}
                          {entry.isIgnored && onSetModelIgnored && (
                            <Button
                              variant="outline"
                              size="sm"
                              disabled={savingModel}
                              onClick={() =>
                                void onSetModelIgnored(
                                  rawName,
                                  entry.provider || null,
                                  false,
                                )
                              }
                              className="h-8 px-2 text-caption rounded-xl"
                              aria-label="恢复该原始模型参与计价"
                            >
                              <RotateCcw className="h-3.5 w-3.5 mr-1" />
                              恢复
                            </Button>
                          )}
                        </div>
                      )}
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      {totalPages > 1 && (
        <div className="flex items-center justify-between pt-2">
          <span className="text-caption text-on-surface-variant">
            显示 {(currentPage - 1) * PAGE_SIZE + 1} -{" "}
            {Math.min(currentPage * PAGE_SIZE, filteredModels.length)} 条，共{" "}
            {filteredModels.length} 款
          </span>
          <div className="flex items-center gap-1.5">
            <Button
              variant="outline"
              size="sm"
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              disabled={currentPage <= 1}
              className="h-8 w-8 p-0 rounded-xl"
              aria-label="上一页"
            >
              <ChevronLeft className="h-4 w-4" />
            </Button>
            <span className="text-caption font-mono px-2 text-on-surface">
              {currentPage} / {totalPages}
            </span>
            <Button
              variant="outline"
              size="sm"
              onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              disabled={currentPage >= totalPages}
              className="h-8 w-8 p-0 rounded-xl"
              aria-label="下一页"
            >
              <ChevronRight className="h-4 w-4" />
            </Button>
          </div>
        </div>
      )}

      {/* Searchable Base-Model Picker Dialog */}
      {pickerTargetEntry && (
        <ModelRebindPickerDialog
          targetEntry={pickerTargetEntry}
          localModels={localModels}
          saving={savingModel}
          error={pickerError}
          onSelect={handleSelectPickerModel}
          onClose={handleClosePicker}
        />
      )}
    </Panel>
  );
};
