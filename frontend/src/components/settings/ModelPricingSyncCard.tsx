import React from "react";
import { Check, Coins, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import type { ModelPricingStatus } from "@/types/usage";
import {
  PricingPanelNotice,
  type PricingNoticeMessage,
  type PricingNoticeTone,
} from "./ModelManagementPrimitives";

export { PricingPanelNotice, type PricingNoticeMessage, type PricingNoticeTone };

interface ModelPricingSyncCardProps {
  status: ModelPricingStatus | null;
  baseModelsCount: number;
  rateInput: string;
  savingRate: boolean;
  syncing: boolean;
  syncProgressText: string | null;
  rateNotice: PricingNoticeMessage | null;
  syncNotice: PricingNoticeMessage | null;
  onRateInputChange: (value: string) => void;
  onSaveRate: () => void;
  onTriggerSync: () => void;
}

export const ModelPricingSyncCard: React.FC<ModelPricingSyncCardProps> = ({
  status,
  baseModelsCount,
  rateInput,
  savingRate,
  syncing,
  syncProgressText,
  rateNotice,
  syncNotice,
  onRateInputChange,
  onSaveRate,
  onTriggerSync,
}) => {
  return (
    <Panel variant="muted" padding="lg" className="flex flex-col gap-4">
      <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
        <div className="flex items-center gap-2.5">
          <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
            <Coins className="size-4" />
          </span>
          <div>
            <h3 className="text-body-md font-semibold text-on-surface">
              参考汇率与在线同步
            </h3>
            <p className="text-caption text-on-surface-variant">
              设置美元对人民币基准折算率，或从云端拉取最新参考价目，为未锁定底座模型补齐单价。
            </p>
          </div>
        </div>

        {status && (
          <div className="flex flex-wrap items-center gap-2">
            <Badge
              tone="primary"
              className="font-mono tabular-nums normal-case tracking-normal"
            >
              规范底座: {baseModelsCount} 款
            </Badge>
            <Badge
              tone="neutral"
              className="font-mono normal-case tracking-normal"
            >
              渠道: {status.activeChannel}
            </Badge>
          </div>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-3 pt-1">
        <div className="flex h-10 items-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-3">
          <span className="text-caption font-medium text-on-surface-variant">
            1 USD =
          </span>
          <Input
            type="number"
            step="0.01"
            aria-label="美元对人民币参考汇率"
            value={rateInput}
            onChange={(e) => onRateInputChange(e.target.value)}
            className="h-7 w-20 border-none bg-transparent px-1 py-0 text-body-sm font-semibold font-mono tabular-nums text-on-surface focus-visible:ring-0"
          />
          <span className="text-caption font-medium text-on-surface-variant">
            CNY
          </span>
        </div>

        <Button
          type="button"
          variant="default"
          onClick={onSaveRate}
          disabled={savingRate}
        >
          {savingRate ? (
            <RefreshCw className="size-4 animate-spin" />
          ) : (
            <Check className="size-4" />
          )}
          保存汇率
        </Button>

        <Button
          type="button"
          variant="outline"
          onClick={onTriggerSync}
          disabled={syncing}
          className="ml-auto"
        >
          <RefreshCw
            className={`size-4 ${syncing ? "animate-spin text-primary" : ""}`}
          />
          {syncing ? "正在拉取最新单价..." : "在线同步最新价格"}
        </Button>
      </div>

      {syncing && syncProgressText ? (
        <div
          className="flex items-center gap-2 rounded-xl border border-primary/25 bg-primary/5 px-3 py-2 text-caption text-on-surface-variant"
          role="status"
        >
          <RefreshCw className="size-3.5 animate-spin text-primary" />
          <span>{syncProgressText}</span>
        </div>
      ) : null}

      {rateNotice ? <PricingPanelNotice notice={rateNotice} /> : null}
      {syncNotice ? <PricingPanelNotice notice={syncNotice} /> : null}
    </Panel>
  );
};
