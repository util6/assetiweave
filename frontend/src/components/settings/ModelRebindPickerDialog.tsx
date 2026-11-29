import React, { useMemo, useState } from "react";
import {
  AlertCircle,
  Link2,
  PenLine,
  RotateCcw,
  Search,
  Sparkles,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/foundation/Badge";
import { DialogFrame } from "@/components/foundation/DialogFrame";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import type { ModelPriceEntry, ModelTagDefinition } from "@/types/usage";

export function getRawModelName(entry: ModelPriceEntry): string {
  return entry.rawModel || entry.modelPatterns[0] || "";
}

export function getReferenceModelId(entry: ModelPriceEntry): string {
  return entry.matchedModelId || entry.rawModel || entry.modelPatterns[0] || "";
}

export function matchesModelPricingQuery(
  entry: ModelPriceEntry,
  normalizedQuery: string,
  modelTags?: ModelTagDefinition[],
): boolean {
  if (!normalizedQuery) return true;
  if (
    entry.provider.toLowerCase().includes(normalizedQuery) ||
    (entry.rawModel ?? "").toLowerCase().includes(normalizedQuery) ||
    (entry.matchedModelId ?? "").toLowerCase().includes(normalizedQuery) ||
    entry.modelPatterns.some((p) => p.toLowerCase().includes(normalizedQuery))
  ) {
    return true;
  }
  if (modelTags && modelTags.length > 0 && entry.tagIds && entry.tagIds.length > 0) {
    const tagMap = new Map(modelTags.map((t) => [t.id, t.name.toLowerCase()]));
    return entry.tagIds.some((id) => tagMap.get(id)?.includes(normalizedQuery));
  }
  return false;
}

function isSelectableLocalTarget(
  candidate: ModelPriceEntry,
  targetEntry: ModelPriceEntry,
): boolean {
  if (candidate.isIgnored || candidate.matchSource === "ignored") {
    return false;
  }
  if (
    candidate.matchSource === "unmatched" ||
    !candidate.matchedModelId?.trim()
  ) {
    return false;
  }
  const sameProvider =
    candidate.provider.trim().toLowerCase() ===
    targetEntry.provider.trim().toLowerCase();
  const sameRawModel =
    getRawModelName(candidate).trim().toLowerCase() ===
    getRawModelName(targetEntry).trim().toLowerCase();
  return !(sameProvider && sameRawModel);
}

/**
 * 改绑候选按「规范底座」聚合：同一底座的多条原始写法只保留一个可选项，
 * 避免列表里出现指向同一目标底座的冗余展示名变体。
 *
 * 保留优先级（数值越小越优先）：原始名已与底座同名（已规范）> 已锁定价格 >
 * 已有非零生效单价。这样优先展示信息最完整、且与用户预期一致的条目。
 */
function selectableCandidateRank(candidate: ModelPriceEntry): number {
  const raw = getRawModelName(candidate).trim().toLowerCase();
  const base = getReferenceModelId(candidate).trim().toLowerCase();
  let rank = 0;
  if (raw !== base) rank += 4;
  if (!candidate.priceLocked) rank += 2;
  if (
    candidate.inputPerMillion <= 0 &&
    candidate.outputPerMillion <= 0 &&
    candidate.cacheReadPerMillion <= 0
  ) {
    rank += 1;
  }
  return rank;
}

interface ModelRebindPickerDialogProps {
  targetEntry: ModelPriceEntry;
  localModels: ModelPriceEntry[];
  saving: boolean;
  error?: string | null;
  onSelect: (targetModelId: string | null) => Promise<void>;
  onClose: () => void;
}

export const ModelRebindPickerDialog: React.FC<
  ModelRebindPickerDialogProps
> = ({ targetEntry, localModels, saving, error, onSelect, onClose }) => {
  const selectableLocalModels = useMemo(() => {
    const deduped = new Map<string, ModelPriceEntry>();
    for (const candidate of localModels) {
      if (!isSelectableLocalTarget(candidate, targetEntry)) continue;
      const baseKey = getReferenceModelId(candidate).trim().toLowerCase();
      const existing = deduped.get(baseKey);
      if (
        !existing ||
        selectableCandidateRank(candidate) < selectableCandidateRank(existing)
      ) {
        deduped.set(baseKey, candidate);
      }
    }
    return Array.from(deduped.values());
  }, [localModels, targetEntry]);

  const [pickerSearch, setPickerSearch] = useState<string>("");
  const [manualTargetId, setManualTargetId] = useState<string>("");

  const normalizedQuery = pickerSearch.trim().toLowerCase();
  const normalizedManualId = manualTargetId.trim();

  const filteredLocalModels = useMemo(() => {
    if (!normalizedQuery) return selectableLocalModels;
    return selectableLocalModels.filter((m) =>
      matchesModelPricingQuery(m, normalizedQuery),
    );
  }, [selectableLocalModels, normalizedQuery]);

  return (
    <DialogFrame
      title="选择匹配底座模型"
      description={`原始模型名：${getRawModelName(targetEntry)}`}
      icon={<Link2 className="h-4 w-4" />}
      layer="nested"
      size="md"
      busy={saving}
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div>
            {targetEntry.isManualRebind && (
              <Button
                variant="outline"
                disabled={saving}
                className="h-10 rounded-xl"
                onClick={() => void onSelect(null)}
              >
                <RotateCcw className="mr-1.5 h-4 w-4" />
                恢复自动匹配
              </Button>
            )}
          </div>
          <Button
            variant="outline"
            disabled={saving}
            className="h-10 rounded-xl"
            onClick={onClose}
          >
            取消
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="relative">
          <Search className="absolute left-3 top-1/2 -translate-y-1/2 h-4 w-4 text-outline" />
          <Input
            value={pickerSearch}
            onChange={(e) => setPickerSearch(e.target.value)}
            placeholder="搜索本地已用模型名、匹配底座或厂商..."
            className="pl-9 h-10 rounded-xl bg-theme-control border-theme-control-border text-body-sm"
            autoFocus
          />
        </div>

        {error && (
          <div
            className="flex items-center gap-2 rounded-xl border border-destructive/30 bg-destructive/10 p-3 text-caption text-destructive"
            role="alert"
          >
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <div className="max-h-64 overflow-y-auto flex flex-col gap-1.5 pr-1">
          {filteredLocalModels.length === 0 ? (
            <div className="py-6 flex flex-col items-center justify-center gap-2 text-center text-caption text-on-surface-variant">
              <Sparkles className="h-5 w-5 text-primary/40" />
              <span>
                {selectableLocalModels.length === 0
                  ? "暂无可用于改绑的已定价本地模型，可在下方直接输入底座 ID"
                  : "本地已用模型中未找到匹配项，可在下方直接输入底座 ID"}
              </span>
            </div>
          ) : (
            filteredLocalModels.map((candidate, idx) => {
              const candidateId = getReferenceModelId(candidate);
              const candidateRawName = getRawModelName(candidate);
              const showBaseSubline =
                Boolean(candidate.matchedModelId) &&
                candidate.matchedModelId !== candidateRawName;
              const isCurrent = Boolean(
                targetEntry.matchedModelId &&
                targetEntry.matchedModelId === candidateId,
              );

              return (
                <Button
                  key={`${candidate.provider}::${candidateRawName}::${candidateId}::${idx}`}
                  variant="ghost"
                  disabled={saving}
                  onClick={() => void onSelect(candidateId)}
                  className={`h-auto w-full justify-between rounded-xl border px-3 py-2.5 text-left ${
                    isCurrent
                      ? "border-primary/45 bg-primary/10 text-primary"
                      : "border-theme-card-border/60 bg-theme-control/50 hover:border-primary/40 hover:bg-theme-control-hover"
                  }`}
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <Badge
                      tone="neutral"
                      className="rounded-full px-2 py-0.5 text-[11px] font-mono uppercase shrink-0"
                    >
                      {candidate.provider}
                    </Badge>
                    <div className="flex flex-col min-w-0">
                      <TruncatedText className="font-mono text-body-sm font-medium text-on-surface">
                        {candidateRawName}
                      </TruncatedText>
                      {showBaseSubline && (
                        <TruncatedText className="font-mono text-[11px] text-on-surface-variant">
                          {`底座: ${candidate.matchedModelId}`}
                        </TruncatedText>
                      )}
                    </div>
                    {isCurrent && (
                      <Badge
                        tone="primary"
                        className="rounded-full px-2 py-0.5 text-[11px] shrink-0"
                      >
                        当前
                      </Badge>
                    )}
                  </div>
                  <span className="font-mono text-caption text-on-surface-variant shrink-0 ml-2">
                    {candidate.priceLocked ? "🔒 " : ""}¥
                    {candidate.inputPerMillion.toFixed(2)} / ¥
                    {candidate.outputPerMillion.toFixed(2)}
                  </span>
                </Button>
              );
            })
          )}
        </div>

        <div className="flex flex-col gap-2 rounded-xl border border-theme-card-border/60 bg-theme-control/40 p-3">
          <div className="flex items-center gap-1.5 text-caption font-medium text-on-surface-variant">
            <PenLine className="h-3.5 w-3.5" />
            直接输入目标底座 ID 并绑定（由后端按需查价）
          </div>
          <div className="flex items-center gap-2">
            <Input
              value={manualTargetId}
              onChange={(e) => setManualTargetId(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && normalizedManualId && !saving) {
                  e.preventDefault();
                  void onSelect(normalizedManualId);
                }
              }}
              placeholder="例如 gpt-4.1"
              aria-label="手动输入目标底座 ID"
              className="h-10 flex-1 rounded-xl bg-theme-control border-theme-control-border text-body-sm font-mono"
            />
            <Button
              variant="default"
              disabled={saving || !normalizedManualId}
              className="h-10 rounded-xl px-4"
              onClick={() => void onSelect(normalizedManualId)}
            >
              <Link2 className="mr-1.5 h-4 w-4" />
              绑定
            </Button>
          </div>
        </div>
      </div>
    </DialogFrame>
  );
};
