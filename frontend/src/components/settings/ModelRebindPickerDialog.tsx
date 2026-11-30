import React, { useMemo, useState } from "react";
import {
  AlertCircle,
  Link2,
  Lock,
  PenLine,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/foundation/Badge";
import { DialogFrame } from "@/components/foundation/DialogFrame";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import type { BaseModelEntry, RawModelBindingEntry } from "@/types/usage";
import { matchesBaseModelQuery } from "./modelManagementAdapters";

interface ModelRebindPickerDialogProps {
  targetEntry: RawModelBindingEntry;
  baseModels: BaseModelEntry[];
  saving: boolean;
  error?: string | null;
  onSelect: (targetModelId: string | null) => Promise<void>;
  onClose: () => void;
}

export const ModelRebindPickerDialog: React.FC<
  ModelRebindPickerDialogProps
> = ({ targetEntry, baseModels, saving, error, onSelect, onClose }) => {
  const [pickerSearch, setPickerSearch] = useState<string>("");
  const [manualTargetId, setManualTargetId] = useState<string>("");

  const normalizedQuery = pickerSearch.trim().toLowerCase();
  const normalizedManualId = manualTargetId.trim();

  const filteredBaseModels = useMemo(() => {
    if (!normalizedQuery) return baseModels;
    return baseModels.filter((base) =>
      matchesBaseModelQuery(base, normalizedQuery),
    );
  }, [baseModels, normalizedQuery]);

  return (
    <DialogFrame
      title="选择匹配底座模型"
      description={`原始模型名：${targetEntry.rawModel}`}
      icon={<Link2 className="size-4" />}
      layer="nested"
      size="md"
      busy={saving}
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <div>
            {targetEntry.isManualRebind && (
              <Button
                type="button"
                variant="outline"
                disabled={saving}
                onClick={() => void onSelect(null)}
              >
                <RotateCcw className="size-4" />
                恢复自动匹配
              </Button>
            )}
          </div>
          <Button
            type="button"
            variant="outline"
            disabled={saving}
            onClick={onClose}
          >
            取消
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-3">
        <ToolbarSearch
          value={pickerSearch}
          onChange={setPickerSearch}
          placeholder="搜索规范底座模型、关联原始模型或厂商..."
          className="w-full min-w-0"
        />

        {error && (
          <div
            className="flex items-center gap-2 rounded-xl border border-status-remove/35 bg-status-remove/10 p-3 text-caption text-status-remove"
            role="alert"
          >
            <AlertCircle className="size-4 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <div className="flex max-h-64 flex-col gap-1.5 overflow-y-auto pr-1">
          {filteredBaseModels.length === 0 ? (
            <div className="flex flex-col items-center justify-center gap-2 py-6 text-center text-caption text-on-surface-variant">
              <Sparkles className="size-5 text-primary/40" />
              <span>
                {baseModels.length === 0
                  ? "暂无可用于改绑的规范底座，可在下方直接输入底座 ID"
                  : "未找到匹配的规范底座，可在下方直接输入底座 ID"}
              </span>
            </div>
          ) : (
            filteredBaseModels.map((base) => {
              const isCurrent = Boolean(
                targetEntry.matchedModelId &&
                  targetEntry.matchedModelId === base.baseModelId,
              );

              return (
                <Button
                  key={base.baseModelId}
                  type="button"
                  variant="ghost"
                  disabled={saving}
                  onClick={() => void onSelect(base.baseModelId)}
                  className={`h-auto w-full justify-between rounded-xl border px-3 py-2.5 text-left ${
                    isCurrent
                      ? "border-primary/45 bg-primary/10 text-primary"
                      : "border-theme-card-border/60 bg-theme-control/50 hover:border-primary/40 hover:bg-theme-control-hover"
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <Badge
                      tone="neutral"
                      className="shrink-0 font-mono uppercase"
                    >
                      {base.provider || "local"}
                    </Badge>
                    <div className="flex min-w-0 flex-col">
                      <TruncatedText className="font-mono text-body-sm font-medium text-on-surface">
                        {base.baseModelId}
                      </TruncatedText>
                      {base.rawModels.length > 0 && (
                        <TruncatedText className="font-mono text-caption text-on-surface-variant">
                          {`已关联 ${base.rawModels.length} 个原始模型`}
                        </TruncatedText>
                      )}
                    </div>
                    {isCurrent && (
                      <Badge
                        tone="primary"
                        className="shrink-0 normal-case tracking-normal"
                      >
                        当前
                      </Badge>
                    )}
                  </div>
                  <span className="ml-2 inline-flex shrink-0 items-center gap-1.5 font-mono tabular-nums text-caption text-on-surface-variant">
                    {base.priceLocked ? (
                      <Lock className="size-3.5 text-primary" />
                    ) : null}
                    <span>
                      ¥{base.inputPerMillion.toFixed(2)} / ¥
                      {base.outputPerMillion.toFixed(2)}
                    </span>
                  </span>
                </Button>
              );
            })
          )}
        </div>

        <div className="flex flex-col gap-2 rounded-xl border border-theme-card-border/60 bg-theme-control/40 p-3">
          <div className="flex items-center gap-1.5 text-caption font-medium text-on-surface-variant">
            <PenLine className="size-3.5" />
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
              className="h-10 flex-1 rounded-xl border-theme-control-border bg-theme-control font-mono text-body-sm"
            />
            <Button
              type="button"
              variant="default"
              disabled={saving || !normalizedManualId}
              onClick={() => void onSelect(normalizedManualId)}
            >
              <Link2 className="size-4" />
              绑定
            </Button>
          </div>
        </div>
      </div>
    </DialogFrame>
  );
};
