import React, { useState, useEffect } from "react";
import { AlertCircle, Check, Tag } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/foundation/Badge";
import { DialogFrame, type DialogLayer } from "@/components/foundation/DialogFrame";
import type {
  ModelTagDefinition,
  ModelTagTone,
  ModelTagUpsertInput,
} from "@/types/usage";

const MAX_TAG_NAME_CHARS = 32;

const TONE_OPTIONS: ReadonlyArray<{
  tone: ModelTagTone;
  label: string;
}> = [
  { tone: "primary", label: "主色" },
  { tone: "update", label: "提示" },
  { tone: "create", label: "新增" },
  { tone: "remove", label: "警示" },
  { tone: "conflict", label: "冲突" },
  { tone: "neutral", label: "中性" },
];

interface ModelTagEditorDialogProps {
  open: boolean;
  editingTag: ModelTagDefinition | null;
  saving: boolean;
  error?: string | null;
  layer?: DialogLayer;
  onSubmit: (input: ModelTagUpsertInput) => Promise<void>;
  onClose: () => void;
}

export const ModelTagEditorDialog: React.FC<ModelTagEditorDialogProps> = ({
  open,
  editingTag,
  saving,
  error,
  layer = "nested",
  onSubmit,
  onClose,
}) => {
  const [name, setName] = useState<string>("");
  const [colorTone, setColorTone] = useState<ModelTagTone>("primary");
  const [localError, setLocalError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setName(editingTag?.name ?? "");
    setColorTone(editingTag?.colorTone ?? "primary");
    setLocalError(null);
  }, [open, editingTag]);

  if (!open) {
    return null;
  }

  const trimmedName = name.trim();
  const charCount = Array.from(trimmedName).length;
  const isOverLimit = charCount > MAX_TAG_NAME_CHARS;
  const activeError = localError || error;

  const handleSave = async () => {
    if (!trimmedName) {
      setLocalError("标签名称不能为空");
      return;
    }
    if (isOverLimit) {
      setLocalError(`标签名称不能超过 ${MAX_TAG_NAME_CHARS} 个字符`);
      return;
    }
    setLocalError(null);
    await onSubmit({
      id: editingTag?.id ?? null,
      name: trimmedName,
      colorTone,
    });
  };

  return (
    <DialogFrame
      title={editingTag ? "编辑模型标签" : "新建模型标签"}
      description="标签按规范底座模型保存，词典排列顺序即会话中的优先级顺序。"
      icon={<Tag className="h-4 w-4" />}
      layer={layer}
      size="sm"
      busy={saving}
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-end gap-2">
          <Button
            type="button"
            variant="outline"
            disabled={saving}
            onClick={onClose}
            className="h-10 rounded-xl"
          >
            取消
          </Button>
          <Button
            type="button"
            variant="default"
            disabled={saving || !trimmedName || isOverLimit}
            onClick={() => void handleSave()}
            className="h-10 rounded-xl"
          >
            <Check className="mr-1.5 h-4 w-4" />
            保存标签
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between text-caption">
            <label
              htmlFor="model-tag-name-input"
              className="font-medium text-on-surface"
            >
              标签名称
            </label>
            <span
              className={`font-mono ${
                isOverLimit ? "text-destructive" : "text-on-surface-variant"
              }`}
            >
              {charCount} / {MAX_TAG_NAME_CHARS}
            </span>
          </div>
          <Input
            id="model-tag-name-input"
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              if (localError) setLocalError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !saving) {
                e.preventDefault();
                void handleSave();
              }
            }}
            placeholder="例如：规划、主力、执行"
            className="h-10 rounded-xl bg-theme-control border-theme-control-border text-body-sm"
            autoFocus
          />
        </div>

        <div className="flex flex-col gap-2">
          <span className="text-caption font-medium text-on-surface">
            语义色调
          </span>
          <div className="grid grid-cols-3 gap-2">
            {TONE_OPTIONS.map((option) => {
              const selected = colorTone === option.tone;
              return (
                <Button
                  key={option.tone}
                  type="button"
                  variant="ghost"
                  disabled={saving}
                  aria-pressed={selected}
                  onClick={() => setColorTone(option.tone)}
                  className={`h-auto rounded-xl border px-2.5 py-2 ${
                    selected
                      ? "border-primary/60 bg-primary/10 ring-1 ring-primary/40"
                      : "border-theme-control-border/70 bg-theme-control/50 hover:bg-theme-control-hover"
                  }`}
                >
                  <Badge
                    tone={option.tone}
                    className="rounded-full px-2.5 py-0.5 text-caption font-medium normal-case tracking-normal"
                  >
                    {option.label}
                  </Badge>
                </Button>
              );
            })}
          </div>
        </div>

        <div className="flex items-center justify-between rounded-xl border border-theme-card-border/60 bg-theme-control/40 px-3 py-2.5">
          <span className="text-caption text-on-surface-variant">预览效果</span>
          <Badge
            tone={colorTone}
            className="rounded-full px-2.5 py-0.5 text-caption font-medium normal-case tracking-normal"
          >
            {trimmedName || "标签预览"}
          </Badge>
        </div>

        {activeError && (
          <div
            className="flex items-center gap-2 rounded-xl border border-destructive/30 bg-destructive/10 p-3 text-caption text-destructive"
            role="alert"
          >
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span>{activeError}</span>
          </div>
        )}
      </div>
    </DialogFrame>
  );
};
