import React from "react";
import {
  AlertCircle,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Info,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export type PricingNoticeTone = "success" | "error" | "info";

export interface PricingNoticeMessage {
  type: PricingNoticeTone;
  text: string;
}

const noticeToneClass: Record<PricingNoticeTone, string> = {
  success: "border-status-create/35 bg-status-create/10 text-status-create",
  info: "border-status-update/35 bg-status-update/10 text-status-update",
  error: "border-status-remove/35 bg-status-remove/10 text-status-remove",
};

export const PricingPanelNotice: React.FC<{
  notice: PricingNoticeMessage;
}> = ({ notice }) => (
  <div
    className={`flex items-center gap-2 rounded-xl border px-3 py-2.5 text-caption ${noticeToneClass[notice.type]}`}
    role="status"
  >
    {notice.type === "success" ? (
      <CheckCircle2 className="size-4 shrink-0" />
    ) : (
      <AlertCircle className="size-4 shrink-0" />
    )}
    <span>{notice.text}</span>
  </div>
);

interface UnmatchedBindingsBannerProps {
  unmatchedCount: number;
  actionHint: string;
  onOpenBindings?: () => void;
}

export const UnmatchedBindingsBanner: React.FC<
  UnmatchedBindingsBannerProps
> = ({ unmatchedCount, actionHint, onOpenBindings }) => {
  if (unmatchedCount <= 0 || !onOpenBindings) {
    return null;
  }

  return (
    <div
      className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-status-update/35 bg-status-update/10 px-4 py-3 text-caption text-on-surface"
      role="status"
    >
      <div className="flex items-center gap-2">
        <Info className="size-4 shrink-0 text-status-update" />
        <span>
          当前有 <strong className="font-mono tabular-nums">{unmatchedCount}</strong>{" "}
          个原始模型尚未匹配到底座，{actionHint}
        </span>
      </div>
      <Button type="button" variant="outline" size="sm" onClick={onOpenBindings}>
        前往模型匹配
      </Button>
    </div>
  );
};

interface TablePaginationFooterProps {
  totalItems: number;
  unitLabel: string;
  page: number;
  totalPages: number;
  onPageChange: (nextPage: number) => void;
}

export const TablePaginationFooter: React.FC<TablePaginationFooterProps> = ({
  totalItems,
  unitLabel,
  page,
  totalPages,
  onPageChange,
}) => (
  <div className="flex items-center justify-between gap-3 text-caption text-on-surface-variant">
    <span className="font-mono tabular-nums">
      共 {totalItems} {unitLabel} · 第 {page} / {totalPages} 页
    </span>
    <div className="flex items-center gap-1.5">
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            type="button"
            variant="outline"
            size="icon-sm"
            aria-label="上一页"
            disabled={page <= 1}
            onClick={() => onPageChange(Math.max(1, page - 1))}
          >
            <ChevronLeft className="size-4" />
          </Button>
        </TooltipTrigger>
        <TooltipContent>上一页</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            type="button"
            variant="outline"
            size="icon-sm"
            aria-label="下一页"
            disabled={page >= totalPages}
            onClick={() => onPageChange(Math.min(totalPages, page + 1))}
          >
            <ChevronRight className="size-4" />
          </Button>
        </TooltipTrigger>
        <TooltipContent>下一页</TooltipContent>
      </Tooltip>
    </div>
  </div>
);
