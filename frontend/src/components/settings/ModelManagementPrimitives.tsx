import React from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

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
