/**
 * 「代理/运行时」设置面板里的 AI 业务绑定总览（Issue 407）。
 *
 * 只读：四个槽位各自的就绪/需修复状态 + 一个深链按钮。改绑定必须回到集中视图，
 * 避免同一份绑定在多个面板里各写一次而互相漂移。
 */
import { ArrowRight, Link2 } from "lucide-react";
import { Badge } from "@/components/foundation/Badge";
import { Panel } from "@/components/foundation/Panel";
import { Button } from "@/components/ui/button";
import {
  AI_BUSINESS_SLOTS,
  orderedSlotViews,
  repairReasonLabel,
  slotNeedsRepair,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";
import { useAiBusinessBindings } from "./useAiBusinessBindings";

export interface AiBindingsOverviewCardProps {
  onOpenBindings: (slotId: AiBusinessSlotId) => void;
}

export function AiBindingsOverviewCard({
  onOpenBindings,
}: AiBindingsOverviewCardProps) {
  const bindingsQuery = useAiBusinessBindings();
  const slots = orderedSlotViews(bindingsQuery.data ?? { slots: [] });
  const broken = slots.filter(slotNeedsRepair);

  return (
    <Panel className="flex flex-col gap-3" padding="md" variant="inset">
      <div className="flex flex-wrap items-center gap-2">
        <Link2 className="size-4 text-primary" />
        <span className="text-body-md font-semibold text-on-surface">
          AI 业务绑定
        </span>
        {bindingsQuery.isLoading ? (
          <Badge tone="neutral">读取中…</Badge>
        ) : broken.length > 0 ? (
          <Badge tone="conflict">绑定需修复 · {broken.length} 个槽位</Badge>
        ) : (
          <Badge tone="create">四个槽位全部就绪</Badge>
        )}
      </div>

      <div className="flex flex-col gap-1.5">
        {AI_BUSINESS_SLOTS.map((meta) => {
          const slot = slots.find((candidate) => candidate.slot === meta.id);
          const needsRepair = slot ? slotNeedsRepair(slot) : true;
          return (
            <div className="flex flex-wrap items-center gap-2" key={meta.id}>
              <span className="text-body-sm text-on-surface">{meta.label}</span>
              {needsRepair ? (
                <Badge tone="conflict">
                  {slot?.repairReason
                    ? repairReasonLabel(slot.repairReason)
                    : "尚未绑定"}
                </Badge>
              ) : (
                <Badge tone="create">就绪</Badge>
              )}
              <Button
                onClick={() => onOpenBindings(meta.id)}
                size="sm"
                variant="ghost"
              >
                定位
                <ArrowRight className="size-3.5" />
              </Button>
            </div>
          );
        })}
      </div>
    </Panel>
  );
}
