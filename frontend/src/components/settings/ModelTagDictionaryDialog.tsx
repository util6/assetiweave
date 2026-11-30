import React, { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Edit2, Plus, Tags, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DialogFrame } from "@/components/foundation/DialogFrame";
import { ModelTagBadge } from "@/components/conversations/ModelTagBadge";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import { ConfirmDialog } from "@/components/common/ConfirmDialog";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type {
  BaseModelEntry,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { ModelTagEditorDialog } from "./ModelTagEditorDialog";
import { PricingPanelNotice } from "./ModelManagementPrimitives";

interface ModelTagDictionaryDialogProps {
  open: boolean;
  modelTags: ModelTagDefinition[];
  baseModels: BaseModelEntry[];
  saving: boolean;
  onUpsertTag: (input: ModelTagUpsertInput) => Promise<void>;
  onDeleteTag: (tagId: string) => Promise<void>;
  onReorderTags: (tagIds: string[]) => Promise<void>;
  onClose: () => void;
}

export const ModelTagDictionaryDialog: React.FC<
  ModelTagDictionaryDialogProps
> = ({
  open,
  modelTags,
  baseModels,
  saving,
  onUpsertTag,
  onDeleteTag,
  onReorderTags,
  onClose,
}) => {
  const [searchQuery, setSearchQuery] = useState("");
  const [actionError, setActionError] = useState<string | null>(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editingTag, setEditingTag] = useState<ModelTagDefinition | null>(null);
  const [editorError, setEditorError] = useState<string | null>(null);
  const [deletingTag, setDeletingTag] = useState<ModelTagDefinition | null>(
    null,
  );

  useEffect(() => {
    if (!open) return;
    setSearchQuery("");
    setActionError(null);
    setEditorOpen(false);
    setEditingTag(null);
    setEditorError(null);
    setDeletingTag(null);
  }, [open]);

  const usageCountByTagId = useMemo(() => {
    const counts = new Map<string, number>();
    for (const base of baseModels) {
      for (const tagId of base.tagIds) {
        counts.set(tagId, (counts.get(tagId) ?? 0) + 1);
      }
    }
    return counts;
  }, [baseModels]);

  const filteredItems = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return modelTags
      .map((tag, index) => ({
        tag,
        index,
        usedCount: usageCountByTagId.get(tag.id) ?? 0,
      }))
      .filter(({ tag }) => !q || tag.name.toLowerCase().includes(q));
  }, [modelTags, searchQuery, usageCountByTagId]);

  if (!open) {
    return null;
  }

  const handleMove = async (index: number, delta: -1 | 1) => {
    const targetIndex = index + delta;
    if (targetIndex < 0 || targetIndex >= modelTags.length) return;
    const nextOrder = [...modelTags];
    const [moved] = nextOrder.splice(index, 1);
    nextOrder.splice(targetIndex, 0, moved);
    setActionError(null);
    try {
      await onReorderTags(nextOrder.map((tag) => tag.id));
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleEditorSubmit = async (input: ModelTagUpsertInput) => {
    setEditorError(null);
    try {
      await onUpsertTag(input);
      setEditorOpen(false);
      setEditingTag(null);
    } catch (err) {
      setEditorError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleConfirmDelete = async () => {
    if (!deletingTag) return;
    setActionError(null);
    try {
      await onDeleteTag(deletingTag.id);
      setDeletingTag(null);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
      setDeletingTag(null);
    }
  };

  return (
    <>
      <DialogFrame
        title="全部模型标签与优先级排序"
        description="按从上到下顺序作为会话列表与详情左栏的展示优先级。"
        icon={<Tags className="size-4" />}
        layer="nested"
        size="md"
        busy={saving}
        onClose={onClose}
        headerActions={
          <Button
            type="button"
            variant="default"
            size="sm"
            disabled={saving}
            onClick={() => {
              setEditingTag(null);
              setEditorError(null);
              setEditorOpen(true);
            }}
          >
            <Plus className="size-4" />
            新建标签
          </Button>
        }
        footer={
          <div className="flex w-full items-center justify-end gap-2">
            <Button type="button" variant="default" onClick={onClose}>
              完成
            </Button>
          </div>
        }
      >
        <div className="flex flex-col gap-3">
          <ToolbarSearch
            value={searchQuery}
            onChange={setSearchQuery}
            placeholder="搜索标签名称..."
            className="w-full min-w-0"
          />

          <div className="flex items-center justify-between text-caption text-on-surface-variant">
            <span>按优先级从高到低排列（#1 优先在会话卡片展示）</span>
            <span className="font-mono tabular-nums">
              显示 {filteredItems.length} / {modelTags.length} 个
            </span>
          </div>

          {actionError ? (
            <PricingPanelNotice notice={{ type: "error", text: actionError }} />
          ) : null}

          <div className="flex max-h-72 flex-col gap-2 overflow-y-auto pr-1">
            {filteredItems.length === 0 ? (
              <div className="rounded-xl border border-dashed border-theme-card-border/70 bg-theme-control/30 px-4 py-8 text-center text-caption text-on-surface-variant">
                {modelTags.length === 0
                  ? "尚未创建任何模型标签，点击右上角「新建标签」即可添加。"
                  : "未找到匹配的模型标签"}
              </div>
            ) : (
              filteredItems.map(({ tag, index, usedCount }) => (
                <div
                  key={tag.id}
                  className="flex items-center justify-between gap-3 rounded-xl border border-theme-control-border/75 bg-theme-control/50 px-3 py-2"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span className="font-mono text-caption text-on-surface-variant tabular-nums">
                      #{index + 1}
                    </span>
                    <ModelTagBadge tag={tag} size="sm" />
                    <span className="text-caption text-on-surface-variant font-mono tabular-nums">
                      已绑定 {usedCount} 个底座
                    </span>
                  </div>

                  <div className="flex shrink-0 items-center gap-1">
                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          disabled={saving || index === 0}
                          aria-label={`上移标签 ${tag.name}`}
                          onClick={() => void handleMove(index, -1)}
                        >
                          <ArrowUp className="size-3.5" />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>上移优先级</TooltipContent>
                    </Tooltip>

                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          disabled={saving || index === modelTags.length - 1}
                          aria-label={`下移标签 ${tag.name}`}
                          onClick={() => void handleMove(index, 1)}
                        >
                          <ArrowDown className="size-3.5" />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>下移优先级</TooltipContent>
                    </Tooltip>

                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          disabled={saving}
                          aria-label={`编辑标签 ${tag.name}`}
                          onClick={() => {
                            setEditingTag(tag);
                            setEditorError(null);
                            setEditorOpen(true);
                          }}
                        >
                          <Edit2 className="size-3.5" />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>编辑标签</TooltipContent>
                    </Tooltip>

                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          disabled={saving}
                          aria-label={`删除标签 ${tag.name}`}
                          className="hover:text-status-remove"
                          onClick={() => setDeletingTag(tag)}
                        >
                          <Trash2 className="size-3.5" />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>删除标签</TooltipContent>
                    </Tooltip>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </DialogFrame>

      <ModelTagEditorDialog
        open={editorOpen}
        editingTag={editingTag}
        saving={saving}
        error={editorError}
        layer="top"
        onSubmit={handleEditorSubmit}
        onClose={() => {
          setEditorOpen(false);
          setEditingTag(null);
          setEditorError(null);
        }}
      />

      <ConfirmDialog
        open={Boolean(deletingTag)}
        busy={saving}
        tone="danger"
        layer="top"
        title="删除模型标签"
        message={
          deletingTag
            ? `确定删除标签「${deletingTag.name}」？移除后将同步从已关联底座模型中解绑。`
            : ""
        }
        confirmLabel="确认删除"
        onConfirm={() => void handleConfirmDelete()}
        onClose={() => setDeletingTag(null)}
      />
    </>
  );
};
