import React, { useMemo, useState } from "react";
import { Tags } from "lucide-react";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { PillTabs, type PillTabItem } from "@/components/common/PillTabs";
import { ToolbarSearch } from "@/components/common/DataToolbar";
import type {
  BaseModelEntry,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { matchesBaseModelQuery } from "./modelManagementAdapters";
import { BaseModelAliasesCell } from "./BaseModelAliasesCell";
import { ModelTagCell } from "./ModelTagCell";
import {
  PricingPanelNotice,
  TablePaginationFooter,
  UnmatchedBindingsBanner,
} from "./ModelManagementPrimitives";

const PAGE_SIZE = 15;

export type BaseTagsFilter = "all" | "tagged" | "untagged";

interface BaseModelTagsTableProps {
  baseModels: BaseModelEntry[];
  modelTags: ModelTagDefinition[];
  unmatchedRawCount: number;
  saving: boolean;
  notice: string | null;
  onOpenBindings?: () => void;
  onSetModelTags: (baseModelId: string, tagIds: string[]) => Promise<void>;
  onUpsertTag: (input: ModelTagUpsertInput) => Promise<void>;
}

export const BaseModelTagsTable: React.FC<BaseModelTagsTableProps> = ({
  baseModels,
  modelTags,
  unmatchedRawCount,
  saving,
  notice,
  onOpenBindings,
  onSetModelTags,
  onUpsertTag,
}) => {
  const [filter, setFilter] = useState<BaseTagsFilter>("all");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [page, setPage] = useState<number>(1);

  const counts = useMemo(() => {
    let tagged = 0;
    let untagged = 0;
    for (const base of baseModels) {
      if (base.tagIds.length > 0) tagged += 1;
      else untagged += 1;
    }
    return {
      all: baseModels.length,
      tagged,
      untagged,
    };
  }, [baseModels]);

  const tabItems = useMemo<PillTabItem<BaseTagsFilter>[]>(
    () => [
      { id: "all", label: "全部", count: counts.all },
      { id: "tagged", label: "已打标", count: counts.tagged },
      { id: "untagged", label: "未打标", count: counts.untagged },
    ],
    [counts],
  );

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return baseModels.filter((base) => {
      if (filter === "tagged" && base.tagIds.length === 0) return false;
      if (filter === "untagged" && base.tagIds.length > 0) return false;
      return matchesBaseModelQuery(base, q, modelTags);
    });
  }, [baseModels, modelTags, filter, searchQuery]);

  const totalPages = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE));
  const safePage = Math.min(page, totalPages);
  const paginated = useMemo(() => {
    const start = (safePage - 1) * PAGE_SIZE;
    return filtered.slice(start, start + PAGE_SIZE);
  }, [filtered, safePage]);

  return (
    <div className="flex flex-col gap-4">
      <UnmatchedBindingsBanner
        unmatchedCount={unmatchedRawCount}
        actionHint="请先前往「模型匹配」绑定后再为底座打标。"
        onOpenBindings={onOpenBindings}
      />

      <Panel variant="muted" padding="lg" className="flex flex-col gap-4">
        <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
          <div className="flex items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
              <Tags className="size-4" />
            </span>
            <div>
              <h3 className="text-body-md font-semibold text-on-surface">
                规范底座标签分配
              </h3>
              <p className="text-caption text-on-surface-variant">
                按唯一规范底座打标（每行最多预览 3 枚，超出折叠为 +N），点击标签区打开详情弹窗批量管理。
              </p>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <PillTabs
            size="sm"
            ariaLabel="底座标签筛选"
            items={tabItems}
            activeId={filter}
            onSelect={(next) => {
              setFilter(next);
              setPage(1);
            }}
          />
          <ToolbarSearch
            value={searchQuery}
            onChange={(value) => {
              setSearchQuery(value);
              setPage(1);
            }}
            placeholder="搜索底座模型、关联原始模型、标签或厂商..."
          />
        </div>

        {notice ? (
          <PricingPanelNotice notice={{ type: "success", text: notice }} />
        ) : null}

        <div className="overflow-x-auto rounded-2xl border border-theme-card-border/75 bg-theme-card-header/45">
          <table className="w-full border-collapse text-left text-body-sm">
            <thead>
              <tr className="border-b border-theme-card-border/75 bg-theme-control/45 text-caption font-medium text-on-surface-variant">
                <th className="px-3.5 py-2.5 whitespace-nowrap">厂商</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">底座模型</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">关联原始模型</th>
                <th className="px-3.5 py-2.5 whitespace-nowrap">模型标签</th>
              </tr>
            </thead>
            <tbody>
              {paginated.length === 0 ? (
                <tr>
                  <td
                    colSpan={4}
                    className="px-4 py-10 text-center text-caption text-on-surface-variant"
                  >
                    暂无符合条件的规范底座模型
                  </td>
                </tr>
              ) : (
                paginated.map((base) => (
                  <tr
                    key={base.baseModelId}
                    className="border-b border-theme-card-border/45 last:border-b-0 hover:bg-theme-control/35"
                  >
                    <td className="px-3.5 py-2.5 whitespace-nowrap">
                      <Badge tone="neutral" className="font-mono uppercase">
                        {base.provider || "local"}
                      </Badge>
                    </td>
                    <td className="px-3.5 py-2.5">
                      <TruncatedText className="max-w-48 font-mono text-body-sm font-medium text-on-surface">
                        {base.baseModelId}
                      </TruncatedText>
                    </td>
                    <td className="px-3.5 py-2.5">
                      <BaseModelAliasesCell rawModels={base.rawModels} />
                    </td>
                    <td className="px-3.5 py-2.5">
                      <ModelTagCell
                        baseModel={base}
                        modelTags={modelTags}
                        saving={saving}
                        onSetModelTags={onSetModelTags}
                        onUpsertTag={onUpsertTag}
                      />
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>

        <TablePaginationFooter
          totalItems={filtered.length}
          unitLabel="个规范底座"
          page={safePage}
          totalPages={totalPages}
          onPageChange={setPage}
        />
      </Panel>
    </div>
  );
};
