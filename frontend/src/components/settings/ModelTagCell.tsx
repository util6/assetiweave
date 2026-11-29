import React, { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, Plus, Tag } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/foundation/Badge";
import type { ModelPriceEntry, ModelTagDefinition } from "@/types/usage";
import { getRawModelName } from "./ModelRebindPickerDialog";

interface ModelTagCellProps {
  entry: ModelPriceEntry;
  modelTags: ModelTagDefinition[];
  saving: boolean;
  onSetModelTags?: (modelId: string, tagIds: string[]) => Promise<void>;
  onOpenCreateTag?: () => void;
}

export const ModelTagCell: React.FC<ModelTagCellProps> = ({
  entry,
  modelTags,
  saving,
  onSetModelTags,
  onOpenCreateTag,
}) => {
  const [open, setOpen] = useState(false);
  const [cellError, setCellError] = useState<string | null>(null);
  const [position, setPosition] = useState<{ top: number; left: number }>({
    top: 0,
    left: 0,
  });
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  const rawName = getRawModelName(entry);
  const isDisabled =
    entry.isIgnored ||
    entry.matchSource === "ignored" ||
    !entry.matchedModelId ||
    entry.matchSource === "unmatched";

  const assignedTagIds = useMemo(() => new Set(entry.tagIds ?? []), [entry.tagIds]);
  const orderedAssignedTags = useMemo(
    () => modelTags.filter((tag) => assignedTagIds.has(tag.id)),
    [modelTags, assignedTagIds],
  );

  useEffect(() => {
    if (!open) return;

    const updatePosition = () => {
      const rect = triggerRef.current?.getBoundingClientRect();
      if (!rect) return;
      const maxLeft = Math.max(12, window.innerWidth - 300);
      const maxTop = Math.max(12, window.innerHeight - 280);
      setPosition({
        top: Math.min(rect.bottom + 6, maxTop),
        left: Math.min(rect.left, maxLeft),
      });
    };

    updatePosition();

    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (
        triggerRef.current?.contains(target) ||
        popoverRef.current?.contains(target)
      ) {
        return;
      }
      setOpen(false);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setOpen(false);
      }
    };

    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open]);

  if (isDisabled) {
    return (
      <span className="text-caption text-on-surface-variant/70">
        {entry.isIgnored || entry.matchSource === "ignored"
          ? "已忽略"
          : "需先改绑底座"}
      </span>
    );
  }

  const baseModelId = entry.matchedModelId ?? "";

  const handleToggleTag = async (tagId: string) => {
    if (!onSetModelTags || !baseModelId) return;
    setCellError(null);
    const nextSet = new Set(assignedTagIds);
    if (nextSet.has(tagId)) {
      nextSet.delete(tagId);
    } else {
      nextSet.add(tagId);
    }
    const nextOrderedIds = modelTags
      .filter((t) => nextSet.has(t.id))
      .map((t) => t.id);
    try {
      await onSetModelTags(baseModelId, nextOrderedIds);
    } catch (err) {
      setCellError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <>
      <Button
        ref={triggerRef}
        type="button"
        variant="ghost"
        size="sm"
        disabled={saving || !onSetModelTags}
        aria-label={`设置 ${rawName} 标签`}
        aria-expanded={open}
        onClick={() => {
          setCellError(null);
          setOpen((prev) => !prev);
        }}
        className="h-auto min-h-8 flex-wrap justify-start gap-1 rounded-xl border border-transparent px-1.5 py-1 text-left font-normal hover:border-theme-control-border hover:bg-theme-control/60"
      >
        {orderedAssignedTags.length > 0 ? (
          orderedAssignedTags.map((tag) => (
            <Badge
              key={tag.id}
              tone={tag.colorTone}
              className="rounded-full px-2 py-0.5 text-[11px] font-medium normal-case tracking-normal"
            >
              {tag.name}
            </Badge>
          ))
        ) : (
          <span className="inline-flex items-center gap-1 text-caption text-on-surface-variant">
            <Plus className="h-3 w-3" />
            添加标签
          </span>
        )}
      </Button>

      {open &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            ref={popoverRef}
            role="dialog"
            aria-label={`${rawName} 标签选择器`}
            style={{ top: position.top, left: position.left }}
            className="fixed z-[80] w-72 rounded-2xl border border-theme-card-border/85 bg-theme-card-header/95 p-3 shadow-[var(--theme-shadow-modal),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
          >
            <div className="mb-2 flex items-start gap-1.5 text-[11px] leading-4 text-on-surface-variant">
              <Tag className="mt-0.5 h-3.5 w-3.5 shrink-0 text-primary" />
              <span>
                标签按底座模型保存（{baseModelId}），同底座原始写法同步生效
              </span>
            </div>

            {cellError && (
              <div className="mb-2 rounded-xl border border-destructive/30 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
                {cellError}
              </div>
            )}

            {modelTags.length === 0 ? (
              <div className="flex flex-col gap-2 py-2 text-caption text-on-surface-variant">
                <span>暂无可用标签，请先在上方「模型标签管理」新建标签。</span>
                {onOpenCreateTag && (
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      setOpen(false);
                      onOpenCreateTag();
                    }}
                    className="h-10 rounded-xl self-start"
                  >
                    <Plus className="mr-1 h-3.5 w-3.5" />
                    管理标签…
                  </Button>
                )}
              </div>
            ) : (
              <div className="flex max-h-56 flex-col gap-1 overflow-y-auto pr-0.5">
                {modelTags.map((tag) => {
                  const selected = assignedTagIds.has(tag.id);
                  return (
                    <Button
                      key={tag.id}
                      type="button"
                      variant="ghost"
                      role="checkbox"
                      aria-checked={selected}
                      aria-label={tag.name}
                      disabled={saving}
                      onClick={() => void handleToggleTag(tag.id)}
                      className={`h-9 w-full justify-between rounded-xl px-2.5 py-1.5 text-left font-normal ${
                        selected
                          ? "bg-primary/10 text-on-surface"
                          : "hover:bg-theme-control-hover text-on-surface-variant"
                      }`}
                    >
                      <Badge
                        tone={tag.colorTone}
                        className="rounded-full px-2 py-0.5 text-[11px] font-medium normal-case tracking-normal"
                      >
                        {tag.name}
                      </Badge>
                      <span
                        className={`grid size-4 place-items-center rounded-full border ${
                          selected
                            ? "border-primary bg-primary text-theme-button-primary-fg"
                            : "border-theme-control-border bg-theme-control"
                        }`}
                      >
                        {selected && <Check className="h-3 w-3" />}
                      </span>
                    </Button>
                  );
                })}
              </div>
            )}
          </div>,
          document.body,
        )}
    </>
  );
};
