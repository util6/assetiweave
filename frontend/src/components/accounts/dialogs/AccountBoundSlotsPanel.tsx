import { ArrowUpRight } from "lucide-react";
import { useContext, useMemo } from "react";

import { WorkspaceContext } from "../../../router/WorkspaceContext";
import { useAppUiStore } from "../../../store/ui/appUiStore";
import {
  AI_BUSINESS_SLOTS,
  orderedSlotViews,
  slotNeedsRepair,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { useAiBusinessBindings } from "../../runtime/bindings/useAiBusinessBindings";

/**
 * 当前账号所承载的 AI 业务槽位列表（工单 431）。
 *
 * 只读：这里不写绑定，只负责「这把钥匙现在替哪些业务干活」以及一键跳到
 * 「AI 能力 → 能力路由」的对应槽位。跳转同时写 `aiCapabilitiesRequestedTab` 深链，
 * 落地后由 `AiCapabilitiesPage` 高亮该槽位。
 */
export function AccountBoundSlotsPanel({ instanceId }: { instanceId: string }) {
  const workspace = useContext(WorkspaceContext);
  const bindings = useAiBusinessBindings();

  const boundSlots = useMemo(() => {
    const view = bindings.data;
    if (!view) return [];
    return orderedSlotViews(view).filter(
      (slot) => slot.providerInstanceId === instanceId,
    );
  }, [bindings.data, instanceId]);

  const openBindings = (slotId: AiBusinessSlotId) => {
    useAppUiStore.getState().requestAiCapabilitiesTab("bindings", slotId);
    workspace?.navigateToWorkspaceRoute({
      headerTabId: "ai-capabilities",
      subNavId: "bindings",
    });
  };

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          承载的 AI 业务槽位
        </h3>
        <span className="text-label-caps text-on-surface-variant">
          {boundSlots.length} 个槽位绑定到该账号
        </span>
      </div>

      {boundSlots.length === 0 ? (
        <p className="mt-3 text-body-sm text-on-surface-variant">
          该账号尚未承载任何 AI 业务槽位。到「AI 能力 →
          能力路由」可以把它绑定到具体业务。
        </p>
      ) : (
        <ul className="mt-3 flex flex-col gap-2">
          {boundSlots.map((slot) => {
            const meta = AI_BUSINESS_SLOTS.find(
              (entry) => entry.id === slot.slot,
            );
            return (
              <li
                className="flex min-w-0 flex-wrap items-center gap-2 rounded-xl border border-theme-card-border/60 bg-theme-control/35 px-3 py-2"
                key={slot.slot}
              >
                <div className="min-w-0 flex-1">
                  <TruncatedText className="text-body-sm font-semibold text-on-surface">
                    {meta?.label ?? slot.slot}
                  </TruncatedText>
                  <div className="mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
                    <span>{slot.modelId ?? "跟随实例默认模型"}</span>
                    {slotNeedsRepair(slot) ? (
                      <Badge tone="update">绑定需修复</Badge>
                    ) : (
                      <Badge tone="create">绑定就绪</Badge>
                    )}
                  </div>
                </div>
                <Button
                  aria-label={`前往能力路由 ${meta?.label ?? slot.slot}`}
                  onClick={() => openBindings(slot.slot)}
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <ArrowUpRight aria-hidden className="mr-1.5 size-3.5" />
                  前往槽位
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}
