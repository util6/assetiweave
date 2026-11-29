import React, { useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Edit2,
  Plus,
  Tags,
  Trash2,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { ConfirmDialog } from "@/components/common/ConfirmDialog";
import type { ModelTagDefinition, ModelTagUpsertInput } from "@/types/usage";
import { ModelTagEditorDialog } from "./ModelTagEditorDialog";

interface ModelTagManagerBarProps {
  modelTags: ModelTagDefinition[];
  saving: boolean;
  editorOpen?: boolean;
  onEditorOpenChange?: (open: boolean) => void;
  onUpsertTag: (input: ModelTagUpsertInput) => Promise<void>;
  onDeleteTag: (tagId: string) => Promise<void>;
  onReorderTags: (tagIds: string[]) => Promise<void>;
}

export const ModelTagManagerBar: React.FC<ModelTagManagerBarProps> = ({
  modelTags,
  saving,
  editorOpen: controlledEditorOpen,
  onEditorOpenChange,
  onUpsertTag,
  onDeleteTag,
  onReorderTags,
}) => {
  const [internalEditorOpen, setInternalEditorOpen] = useState(false);
  const [editingTag, setEditingTag] = useState<ModelTagDefinition | null>(null);
  const [editorError, setEditorError] = useState<string | null>(null);
  const [deletingTag, setDeletingTag] = useState<ModelTagDefinition | null>(
    null,
  );
  const [barError, setBarError] = useState<string | null>(null);

  const isEditorOpen = controlledEditorOpen ?? internalEditorOpen;
  const setEditorOpen = (next: boolean) => {
    if (onEditorOpenChange) {
      onEditorOpenChange(next);
    } else {
      setInternalEditorOpen(next);
    }
  };

  const handleOpenCreate = () => {
    setEditingTag(null);
    setEditorError(null);
    setEditorOpen(true);
  };

  const handleOpenEdit = (tag: ModelTagDefinition) => {
    setEditingTag(tag);
    setEditorError(null);
    setEditorOpen(true);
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

  const handleMove = async (index: number, delta: -1 | 1) => {
    const targetIndex = index + delta;
    if (targetIndex < 0 || targetIndex >= modelTags.length) return;
    const nextOrder = [...modelTags];
    const [moved] = nextOrder.splice(index, 1);
    nextOrder.splice(targetIndex, 0, moved);
    setBarError(null);
    try {
      await onReorderTags(nextOrder.map((t) => t.id));
    } catch (err) {
      setBarError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleConfirmDelete = async () => {
    if (!deletingTag) return;
    setBarError(null);
    try {
      await onDeleteTag(deletingTag.id);
      setDeletingTag(null);
    } catch (err) {
      setBarError(err instanceof Error ? err.message : String(err));
      setDeletingTag(null);
    }
  };

  return (
    <>
      <Panel variant="default" className="p-5 rounded-2xl flex flex-col gap-4">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
              <Tags className="h-4 w-4" />
            </span>
            <div>
              <h3 className="text-body-md font-semibold text-on-surface">
                模型标签管理
              </h3>
              <p className="text-caption text-on-surface-variant">
                自定义模型价值标签（如「规划」「主力」「执行」），左→右排列顺序即会话汇总优先级。
              </p>
            </div>
          </div>

          <Button
            type="button"
            variant="default"
            size="sm"
            disabled={saving}
            onClick={handleOpenCreate}
            className="h-9 rounded-xl px-3.5 shrink-0"
          >
            <Plus className="mr-1.5 h-4 w-4" />
            新建标签
          </Button>
        </div>

        {barError && (
          <div
            className="rounded-xl border border-destructive/30 bg-destructive/10 px-3 py-2 text-caption text-destructive"
            role="alert"
          >
            {barError}
          </div>
        )}

        {modelTags.length === 0 ? (
          <div className="rounded-xl border border-dashed border-theme-card-border/70 bg-theme-control/30 px-4 py-3 text-caption text-on-surface-variant">
            尚未创建任何模型标签。点击右上角「新建标签」即可为高价值规划或执行模型打标分类。
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-2.5">
            {modelTags.map((tag, index) => (
              <div
                key={tag.id}
                className="inline-flex items-center gap-1.5 rounded-2xl border border-theme-control-border/75 bg-theme-control/60 px-2.5 py-1.5"
              >
                <span className="text-[11px] font-mono text-on-surface-variant">
                  #{index + 1}
                </span>
                <Badge
                  tone={tag.colorTone}
                  className="rounded-full px-2.5 py-0.5 text-caption font-medium normal-case tracking-normal"
                >
                  {tag.name}
                </Badge>
                <div className="flex items-center gap-0.5 pl-1 border-l border-theme-control-border/60">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving || index === 0}
                    onClick={() => void handleMove(index, -1)}
                    aria-label={`前移标签 ${tag.name}`}
                    className="h-7 w-7 rounded-xl text-on-surface-variant hover:text-on-surface"
                  >
                    <ArrowLeft className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving || index === modelTags.length - 1}
                    onClick={() => void handleMove(index, 1)}
                    aria-label={`后移标签 ${tag.name}`}
                    className="h-7 w-7 rounded-xl text-on-surface-variant hover:text-on-surface"
                  >
                    <ArrowRight className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving}
                    onClick={() => handleOpenEdit(tag)}
                    aria-label={`编辑标签 ${tag.name}`}
                    className="h-7 w-7 rounded-xl text-on-surface-variant hover:text-primary"
                  >
                    <Edit2 className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    disabled={saving}
                    onClick={() => setDeletingTag(tag)}
                    aria-label={`删除标签 ${tag.name}`}
                    className="h-7 w-7 rounded-xl text-on-surface-variant hover:text-destructive"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>

      <ModelTagEditorDialog
        open={isEditorOpen}
        editingTag={editingTag}
        saving={saving}
        error={editorError}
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
        layer="nested"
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
