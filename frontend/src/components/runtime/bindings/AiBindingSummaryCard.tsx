/**
 * 全局设置里的「当前 AI 绑定」只读摘要卡片（Issue 407）。
 *
 * 各业务面板继续只管业务自身参数；原来选代理的位置统一换成这张卡片 +
 * 「前往 AI 业务绑定 →」深链按钮。卡片**只读**：改绑定必须回到集中视图，
 * 避免同一份绑定在多个面板里各写一次而互相漂移。
 */
import { ArrowRight } from "lucide-react";
import { Badge } from "@/components/foundation/Badge";
import { Panel } from "@/components/foundation/Panel";
import { Button } from "@/components/ui/button";
import {
  AI_BUSINESS_SLOTS,
  capabilityLabel,
  orderedSlotViews,
  repairReasonLabel,
  slotNeedsRepair,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";
import { useAiBusinessBindings } from "./useAiBusinessBindings";

export interface AiBindingSummaryCardProps {
  /** 这个面板关心的槽位。 */
  slotId: AiBusinessSlotId;
  /** 外部业务开关/渠道状态的温和提示（如「记忆生成当前已关闭」）。 */
  externalNotice?: string | null;
  onOpenBindings: (slotId: AiBusinessSlotId) => void;
}

export function AiBindingSummaryCard({
  slotId,
  externalNotice = null,
  onOpenBindings,
}: AiBindingSummaryCardProps) {
  const bindingsQuery = useAiBusinessBindings();
  const meta = AI_BUSINESS_SLOTS.find((slot) => slot.id === slotId);
  const slot = orderedSlotViews(bindingsQuery.data ?? { slots: [] }).find(
    (candidate) => candidate.slot === slotId,
  );

  const boundCandidate = slot?.candidates.find(
    (candidate) => candidate.instanceId === slot.providerInstanceId,
  );
  const needsRepair = slot ? slotNeedsRepair(slot) : true;

  return (
    <Panel className="flex flex-col gap-2" padding="sm" variant="inset">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-body-sm font-semibold text-on-surface">
          {meta?.label ?? slotId}
        </span>
        {bindingsQuery.isLoading ? (
          <Badge tone="neutral">读取中…</Badge>
        ) : needsRepair ? (
          <Badge tone="conflict">
            绑定需修复
            {slot?.repairReason
              ? ` · ${repairReasonLabel(slot.repairReason)}`
              : ""}
          </Badge>
        ) : (
          <Badge tone="create">绑定就绪</Badge>
        )}
      </div>

      <p className="text-body-sm text-on-surface-variant">
        {boundCandidate
          ? `当前实例：${boundCandidate.displayName}`
          : "尚未绑定任何运行时实例。"}
        {slot?.modelId ? ` · 模型：${slot.modelId}` : " · 跟随实例默认模型"}
      </p>

      {slot?.requiredCapabilities.length ? (
        <p className="text-body-sm text-on-surface-variant">
          必需能力：
          {slot.requiredCapabilities.map(capabilityLabel).join("、")}
        </p>
      ) : null}

      {needsRepair && slot?.message ? (
        <p className="text-body-sm text-status-conflict">{slot.message}</p>
      ) : null}

      {externalNotice ? (
        <p className="text-body-sm text-on-surface-variant">{externalNotice}</p>
      ) : null}

      <div>
        <Button
          onClick={() => onOpenBindings(slotId)}
          size="sm"
          variant="outline"
        >
          前往 AI 业务绑定
          <ArrowRight className="size-3.5" />
        </Button>
      </div>
    </Panel>
  );
}
