import React from "react";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

interface BaseModelAliasesCellProps {
  rawModels: string[];
}

export const BaseModelAliasesCell: React.FC<BaseModelAliasesCellProps> = ({
  rawModels,
}) => {
  if (rawModels.length === 0) {
    return (
      <Badge tone="neutral" className="normal-case tracking-normal">
        独立底座
      </Badge>
    );
  }

  if (rawModels.length === 1) {
    return (
      <TruncatedText className="max-w-44 font-mono text-caption text-on-surface-variant">
        {rawModels[0]}
      </TruncatedText>
    );
  }

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Badge
          tone="neutral"
          className="cursor-default normal-case tracking-normal font-mono tabular-nums"
        >
          {rawModels.length} 个原始模型
        </Badge>
      </TooltipTrigger>
      <TooltipContent className="max-w-xs">
        <div className="flex flex-col gap-1 font-mono text-caption">
          {rawModels.map((raw) => (
            <span key={raw}>{raw}</span>
          ))}
        </div>
      </TooltipContent>
    </Tooltip>
  );
};
