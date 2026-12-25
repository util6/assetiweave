import React from "react";
import { Check, Coins, Globe2, RefreshCw, RotateCcw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel } from "@/components/foundation/Panel";
import { Badge } from "@/components/foundation/Badge";
import type {
  ModelPricingSource,
  ModelPricingSourceOrigin,
  ModelPricingStatus,
} from "@/types/usage";

const SOURCE_ORIGIN_LABELS: Record<ModelPricingSourceOrigin, string> = {
  default: "默认",
  database: "自定义配置",
  env: "环境变量",
  explicit: "显式覆盖",
};

interface ModelPricingSyncCardProps {
  status: ModelPricingStatus | null;
  baseModelsCount: number;
  rateInput: string;
  savingRate: boolean;
  syncing: boolean;
  syncProgressText: string | null;
  onRateInputChange: (value: string) => void;
  onSaveRate: () => void;
  onTriggerSync: () => void;
  sourceConfig: ModelPricingSource | null;
  sourceDraft: string;
  savingSource: boolean;
  onSourceDraftChange: (value: string) => void;
  onSaveSource: () => void;
  onResetSource: () => void;
}

export const ModelPricingSyncCard: React.FC<ModelPricingSyncCardProps> = ({
  status,
  baseModelsCount,
  rateInput,
  savingRate,
  syncing,
  syncProgressText,
  onRateInputChange,
  onSaveRate,
  onTriggerSync,
  sourceConfig,
  sourceDraft,
  savingSource,
  onSourceDraftChange,
  onSaveSource,
  onResetSource,
}) => {
  const effectiveSource = sourceConfig?.source ?? "";
  const origin = sourceConfig?.origin ?? "default";
  const isEnvOverridden = origin === "env";
  const trimmedDraft = sourceDraft.trim();
  const sourceDirty =
    trimmedDraft.length > 0 && trimmedDraft !== effectiveSource;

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
              设置美元对人民币基准折算率（同时驱动 USD 的 API 参考价与 USD
              自定义价），或从云端拉取最新 API 参考价（不影响自定义价）。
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

      <div className="flex flex-col gap-2.5 border-t border-theme-card-border pt-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="text-primary-strong">
              <Globe2 className="size-4" />
            </span>
            <span className="text-body-sm font-semibold text-on-surface">
              价格目录源
            </span>
            <Badge tone={origin === "default" ? "neutral" : "primary"}>
              {SOURCE_ORIGIN_LABELS[origin]}
            </Badge>
          </div>
          <span className="text-caption text-on-surface-variant">
            支持 LiteLLM / OpenRouter JSON 的 HTTPS 地址、本地环回 HTTP 或本地
            JSON 文件路径
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <Input
            aria-label="模型价格目录源地址"
            className="min-w-64 flex-1 rounded-xl font-mono text-code-md"
            disabled={savingSource || isEnvOverridden}
            onChange={(event) => onSourceDraftChange(event.target.value)}
            placeholder={sourceConfig?.defaultSource ?? ""}
            spellCheck={false}
            value={sourceDraft}
          />
          <Button
            type="button"
            variant="default"
            disabled={
              savingSource || isEnvOverridden || !sourceDirty || !trimmedDraft
            }
            onClick={onSaveSource}
          >
            {savingSource ? (
              <RefreshCw className="size-4 animate-spin" />
            ) : (
              <Check className="size-4" />
            )}
            保存源地址
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={savingSource || isEnvOverridden || origin === "default"}
            onClick={onResetSource}
          >
            <RotateCcw aria-hidden className="size-4" />
            恢复默认
          </Button>
        </div>

        <p className="break-all font-mono text-label-caps text-on-surface-variant">
          当前生效 · {effectiveSource}
          {isEnvOverridden
            ? "（由环境变量 ASSETIWEAVE_MODEL_PRICING_SOURCE 接管）"
            : ""}
        </p>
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
    </Panel>
  );
};
