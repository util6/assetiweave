import React, { useEffect, useMemo, useState } from "react";
import { Check, Plus, Tag, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/foundation/Badge";
import { DialogFrame } from "@/components/foundation/DialogFrame";
import { ModelTagBadge } from "@/components/conversations/ModelTagBadge";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import type {
  BaseModelEntry,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { ModelTagEditorDialog } from "./ModelTagEditorDialog";
import { PricingPanelNotice } from "./ModelManagementPrimitives";

interface BaseModelTagsDetailDialogProps {
  open: boolean;
  baseModel: BaseModelEntry;
  modelTags: ModelTagDefinition[];
  saving: boolean;
  onSetModelTags?: (baseModelId: string, tagIds: string[]) => Promise<void>;
  onUpsertTag?: (input: ModelTagUpsertInput) => Promise<void>;
  onClose: () => void;
}

export const BaseModelTagsDetailDialog: React.FC<
  BaseModelTagsDetailDialogProps
> = ({
  open,
  baseModel,
  modelTags,
  saving,
  onSetModelTags,
  onUpsertTag,
  onClose,
}) => {
  const [searchQuery, setSearchQuery] = useState("");
  const [actionError, setActionError] = useState<string | null>(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editorError, setEditorError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setSearchQuery("");
    setActionError(null);
    setEditorOpen(false);
    setEditorError(null);
  }, [open, baseModel.baseModelId]);

  const assignedSet = useMemo(
    () => new Set(baseModel.tagIds),
    [baseModel.tagIds],
  );

  const orderedAssignedTags = useMemo(
    () => modelTags.filter((tag) => assignedSet.has(tag.id)),
    [modelTags, assignedSet],
  );

  const filteredTags = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return modelTags
      .map((tag, index) => ({ tag, index }))
      .filter(({ tag }) => !q || tag.name.toLowerCase().includes(q));
  }, [modelTags, searchQuery]);

  if (!open) {
    return null;
  }

  const handleToggleTag = async (tagId: string) => {
    if (!onSetModelTags) return;
    setActionError(null);
    const nextSet = new Set(assignedSet);
    if (nextSet.has(tagId)) {
      nextSet.delete(tagId);
    } else {
      nextSet.add(tagId);
    }
    const nextOrdered = modelTags
      .filter((tag) => nextSet.has(tag.id))
      .map((tag) => tag.id);
    try {
      await onSetModelTags(baseModel.baseModelId, nextOrdered);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleClearAll = async () => {
    if (!onSetModelTags || orderedAssignedTags.length === 0) return;
    setActionError(null);
    try {
      await onSetModelTags(baseModel.baseModelId, []);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCreateTag = async (input: ModelTagUpsertInput) => {
    if (!onUpsertTag) return;
    setEditorError(null);
    try {
      await onUpsertTag(input);
      setEditorOpen(false);
    } catch (err) {
      setEditorError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <>
      <DialogFrame
        title={baseModel.baseModelId}
        description="按规范底座直接管理多标签，按词典顺序在会话列表与详情展示。"
        icon={<Tag className="size-4" />}
        layer="nested"
        size="md"
        busy={saving}
        onClose={onClose}
        footer={
          <div className="flex w-full items-center justify-between gap-2">
            <Button
              type="button"
              variant="outline"
              disabled={
                saving || !onSetModelTags || orderedAssignedTags.length === 0
              }
              onClick={() => void handleClearAll()}
            >
              清空标签
            </Button>
            <Button type="button" variant="default" onClick={onClose}>
              完成
            </Button>
          </div>
        }
      >
        <div className="flex flex-col gap-3.5">
          <div className="flex flex-wrap items-center gap-2 text-caption text-on-surface-variant">
            <Badge tone="neutral" className="font-mono uppercase">
              {baseModel.provider || "local"}
            </Badge>
            <span>
              {baseModel.rawModels.length > 0
                ? `已覆盖 ${baseModel.rawModels.length} 个原始模型（${baseModel.rawModels.join("、")}）`
                : "独立规范底座"}
            </span>
          </div>

          <div className="flex flex-col gap-2 rounded-xl border border-theme-card-border/70 bg-theme-control/35 p-3">
            <div className="flex items-center justify-between text-caption text-on-surface-variant">
              <span>已绑定标签（按词典优先级排序）</span>
              <span className="font-mono tabular-nums">
                {orderedAssignedTags.length} 枚
              </span>
            </div>
            {orderedAssignedTags.length === 0 ? (
              <span className="text-caption text-outline">
                暂未绑定标签，请在下方列表中勾选。
              </span>
            ) : (
              <div className="flex flex-wrap items-center gap-1.5">
                {orderedAssignedTags.map((tag) => (
                  <Button
                    key={tag.id}
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={saving || !onSetModelTags}
                    aria-label={`移除标签 ${tag.name}`}
                    onClick={() => void handleToggleTag(tag.id)}
                    className="h-auto gap-1 rounded-full border border-theme-control-border/60 bg-theme-control/60 py-0.5 pl-0.5 pr-2 font-normal hover:-translate-y-px hover:border-primary/45 hover:bg-theme-control-hover active:translate-y-0"
                  >
                    <ModelTagBadge tag={tag} size="sm" />
                    <X className="size-3 text-on-surface-variant opacity-75" />
                  </Button>
                ))}
              </div>
            )}
          </div>

          {actionError ? (
            <PricingPanelNotice notice={{ type: "error", text: actionError }} />
          ) : null}

          <div className="flex flex-wrap items-center gap-2">
            <ToolbarSearch
              value={searchQuery}
              onChange={setSearchQuery}
              placeholder="在全部标签中筛选..."
              className="min-w-0 flex-1"
            />
            {onUpsertTag ? (
              <Button
                type="button"
                variant="outline"
                disabled={saving}
                onClick={() => {
                  setEditorError(null);
                  setEditorOpen(true);
                }}
              >
                <Plus className="size-4" />
                新建标签
              </Button>
            ) : null}
          </div>

          <div className="flex max-h-56 flex-col gap-1.5 overflow-y-auto pr-1">
            {filteredTags.length === 0 ? (
              <div className="rounded-xl border border-dashed border-theme-card-border/70 bg-theme-control/25 px-4 py-6 text-center text-caption text-on-surface-variant">
                {modelTags.length === 0
                  ? "暂无可用模型标签，请点击右侧「新建标签」创建。"
                  : "未找到匹配的标签"}
              </div>
            ) : (
              filteredTags.map(({ tag, index }) => {
                const checked = assignedSet.has(tag.id);
                return (
                  <Button
                    key={tag.id}
                    type="button"
                    variant="ghost"
                    disabled={saving || !onSetModelTags}
                    onClick={() => void handleToggleTag(tag.id)}
                    className={`h-auto w-full justify-between rounded-xl border px-3 py-2 text-left font-normal ${
                      checked
                        ? "border-primary/45 bg-primary/10 text-on-surface"
                        : "border-theme-card-border/60 bg-theme-control/45 text-on-surface-variant hover:border-primary/35 hover:bg-theme-control-hover"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="font-mono text-caption text-on-surface-variant tabular-nums">
                        #{index + 1}
                      </span>
                      <ModelTagBadge tag={tag} size="sm" />
                    </div>
                    <span className="inline-flex shrink-0 items-center gap-1 text-caption">
                      {checked ? (
                        <span className="inline-flex items-center gap-1 font-medium text-primary">
                          <Check className="size-3.5" />
                          已选
                        </span>
                      ) : (
                        <span className="text-on-surface-variant">选择</span>
                      )}
                    </span>
                  </Button>
                );
              })
            )}
          </div>
        </div>
      </DialogFrame>

      {onUpsertTag ? (
        <ModelTagEditorDialog
          open={editorOpen}
          editingTag={null}
          saving={saving}
          error={editorError}
          layer="top"
          onSubmit={handleCreateTag}
          onClose={() => {
            setEditorOpen(false);
            setEditorError(null);
          }}
        />
      ) : null}
    </>
  );
};
