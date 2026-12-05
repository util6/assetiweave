import React, { useMemo, useState } from "react";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/foundation/Badge";
import { ModelTagBadge } from "@/components/conversations/ModelTagBadge";
import type {
  BaseModelEntry,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { BaseModelTagsDetailDialog } from "./BaseModelTagsDetailDialog";

const MAX_VISIBLE_CELL_TAGS = 3;

interface ModelTagCellProps {
  baseModel: BaseModelEntry;
  modelTags: ModelTagDefinition[];
  saving: boolean;
  onSetModelTags?: (baseModelId: string, tagIds: string[]) => Promise<void>;
  onUpsertTag?: (input: ModelTagUpsertInput) => Promise<void>;
}

export const ModelTagCell: React.FC<ModelTagCellProps> = ({
  baseModel,
  modelTags,
  saving,
  onSetModelTags,
  onUpsertTag,
}) => {
  const [detailOpen, setDetailOpen] = useState(false);

  const assignedTagIds = useMemo(
    () => new Set(baseModel.tagIds ?? []),
    [baseModel.tagIds],
  );
  const orderedAssignedTags = useMemo(
    () => modelTags.filter((tag) => assignedTagIds.has(tag.id)),
    [modelTags, assignedTagIds],
  );

  const visibleTags = orderedAssignedTags.slice(0, MAX_VISIBLE_CELL_TAGS);
  const hiddenCount = Math.max(0, orderedAssignedTags.length - visibleTags.length);

  return (
    <>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        disabled={saving || !onSetModelTags}
        aria-label={`设置 ${baseModel.baseModelId} 标签`}
        onClick={() => setDetailOpen(true)}
        className="h-auto min-h-8 flex-wrap justify-start gap-1.5 rounded-xl border border-transparent px-2 py-1 text-left font-normal hover:border-theme-control-border hover:bg-theme-control/60"
      >
        {orderedAssignedTags.length > 0 ? (
          <>
            {visibleTags.map((tag) => (
              <ModelTagBadge key={tag.id} tag={tag} size="sm" />
            ))}
            {hiddenCount > 0 && (
              <Badge
                tone="neutral"
                className="font-mono tabular-nums normal-case tracking-normal"
              >
                +{hiddenCount}
              </Badge>
            )}
          </>
        ) : (
          <span className="inline-flex items-center gap-1 text-caption text-on-surface-variant">
            <Plus className="size-3.5" />
            选择标签
          </span>
        )}
      </Button>

      <BaseModelTagsDetailDialog
        open={detailOpen}
        baseModel={baseModel}
        modelTags={modelTags}
        saving={saving}
        onSetModelTags={onSetModelTags}
        onUpsertTag={onUpsertTag}
        onClose={() => setDetailOpen(false)}
      />
    </>
  );
};
