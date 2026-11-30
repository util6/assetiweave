import React, { useState } from "react";
import { Plus, Settings2, Tags } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { ModelTagBadge } from "@/components/conversations/ModelTagBadge";
import type {
  BaseModelEntry,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { ModelTagEditorDialog } from "./ModelTagEditorDialog";
import { ModelTagDictionaryDialog } from "./ModelTagDictionaryDialog";

const MAX_VISIBLE_BAR_TAGS = 5;

interface ModelTagManagerBarProps {
  modelTags: ModelTagDefinition[];
  baseModels: BaseModelEntry[];
  saving: boolean;
  onUpsertTag: (input: ModelTagUpsertInput) => Promise<void>;
  onDeleteTag: (tagId: string) => Promise<void>;
  onReorderTags: (tagIds: string[]) => Promise<void>;
}

export const ModelTagManagerBar: React.FC<ModelTagManagerBarProps> = ({
  modelTags,
  baseModels,
  saving,
  onUpsertTag,
  onDeleteTag,
  onReorderTags,
}) => {
  const [editorOpen, setEditorOpen] = useState(false);
  const [dictionaryOpen, setDictionaryOpen] = useState(false);
  const [editorError, setEditorError] = useState<string | null>(null);

  const handleOpenCreate = () => {
    setEditorError(null);
    setEditorOpen(true);
  };

  const handleEditorSubmit = async (input: ModelTagUpsertInput) => {
    setEditorError(null);
    try {
      await onUpsertTag(input);
      setEditorOpen(false);
    } catch (err) {
      setEditorError(err instanceof Error ? err.message : String(err));
    }
  };

  const visibleTags = modelTags.slice(0, MAX_VISIBLE_BAR_TAGS);
  const hiddenCount = Math.max(0, modelTags.length - visibleTags.length);

  return (
    <>
      <Panel variant="muted" padding="lg" className="flex flex-col gap-4">
        <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
              <Tags className="size-4" />
            </span>
            <div>
              <div className="flex items-center gap-2">
                <h3 className="text-body-md font-semibold text-on-surface">
                  模型标签管理
                </h3>
                <Badge
                  tone="neutral"
                  className="font-mono tabular-nums normal-case tracking-normal"
                >
                  共 {modelTags.length} 个
                </Badge>
              </div>
              <p className="text-caption text-on-surface-variant">
                自定义模型价值标签（如「规划」「主力」「执行」），左→右排列顺序即会话汇总优先级；此处仅预览前{" "}
                {MAX_VISIBLE_BAR_TAGS} 个。
              </p>
            </div>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={saving}
              onClick={() => setDictionaryOpen(true)}
            >
              <Settings2 className="size-4" />
              管理全部 ({modelTags.length})…
            </Button>
            <Button
              type="button"
              variant="default"
              size="sm"
              disabled={saving}
              onClick={handleOpenCreate}
            >
              <Plus className="size-4" />
              新建标签
            </Button>
          </div>
        </div>

        {modelTags.length === 0 ? (
          <div className="rounded-xl border border-dashed border-theme-card-border/70 bg-theme-control/30 px-4 py-3 text-caption text-on-surface-variant">
            尚未创建任何模型标签。点击右上角「新建标签」即可为高价值规划或执行模型打标分类。
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-2">
            {visibleTags.map((tag, index) => (
              <Button
                key={tag.id}
                type="button"
                variant="outline"
                size="sm"
                disabled={saving}
                aria-label={`查看标签 ${tag.name} 词典详情`}
                onClick={() => setDictionaryOpen(true)}
                className="h-auto gap-1.5 rounded-full py-1 pl-2.5 pr-1.5 font-normal"
              >
                <span className="font-mono text-caption text-on-surface-variant tabular-nums">
                  #{index + 1}
                </span>
                <ModelTagBadge tag={tag} size="sm" />
              </Button>
            ))}

            {hiddenCount > 0 && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={saving}
                onClick={() => setDictionaryOpen(true)}
                className="rounded-full border-dashed"
              >
                +{hiddenCount} 更多，查看全部
              </Button>
            )}
          </div>
        )}
      </Panel>

      <ModelTagDictionaryDialog
        open={dictionaryOpen}
        modelTags={modelTags}
        baseModels={baseModels}
        saving={saving}
        onUpsertTag={onUpsertTag}
        onDeleteTag={onDeleteTag}
        onReorderTags={onReorderTags}
        onClose={() => setDictionaryOpen(false)}
      />

      <ModelTagEditorDialog
        open={editorOpen}
        editingTag={null}
        saving={saving}
        error={editorError}
        onSubmit={handleEditorSubmit}
        onClose={() => {
          setEditorOpen(false);
          setEditorError(null);
        }}
      />
    </>
  );
};
