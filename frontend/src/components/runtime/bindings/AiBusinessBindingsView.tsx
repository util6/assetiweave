/**
 * 「运行时管理 → AI 业务绑定」集中视图（Issue 407）。
 *
 * 只做三件事：读后端四槽位读模型、按工作负载分类分组渲染、把用户的实例/模型选择写回
 * 应用设置。写绑定走既有 `save_app_settings`，因此与 `settings` 状态域修订同事务。
 *
 * 绑定失效时**绝不**自动改绑：这里只在用户显式选择时写设置。
 */
import { useContext, useEffect, useMemo, useState } from "react";
import { QueryClientContext } from "@tanstack/react-query";
import { Link2 } from "lucide-react";
import { Panel } from "@/components/foundation/Panel";
import { EmptyState } from "@/components/foundation/EmptyState";
import { RenderSafeScrollSurface } from "@/components/common/rendering/RenderSafeScrollSurface";
import { notify } from "../../../store/notifications/notificationStore";
import { useAppSettings } from "../../../store/settings/useAppSettings";
import { checkProviderRuntime } from "../../../services/agentProviders";
import {
  AI_BUSINESS_GROUP_LABELS,
  AI_BUSINESS_SLOTS,
  orderedSlotViews,
  withSlotBinding,
  type AiBindingSlotView,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";
import { AiBindingSlotCard } from "./AiBindingSlotCard";
import {
  aiBusinessBindingsKey,
  useAiBusinessBindings,
} from "./useAiBusinessBindings";

export interface AiBusinessBindingsViewProps {
  /** 深链跳转时需要高亮的槽位。 */
  focusSlot?: AiBusinessSlotId | null;
}

const GROUPS = ["stateless", "stateful"] as const;

export function AiBusinessBindingsView({
  focusSlot = null,
}: AiBusinessBindingsViewProps) {
  const queryClient = useContext(QueryClientContext);
  const { settings, updateSetting } = useAppSettings();
  const bindingsQuery = useAiBusinessBindings();
  const [busySlot, setBusySlot] = useState<string | null>(null);

  const slotViews = useMemo(
    () => orderedSlotViews(bindingsQuery.data ?? { slots: [] }),
    [bindingsQuery.data],
  );

  useEffect(() => {
    if (!focusSlot) return;
    const target = document.querySelector(`[data-slot-id="${focusSlot}"]`);
    target?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [focusSlot, slotViews.length]);

  function refresh() {
    void queryClient?.invalidateQueries({ queryKey: aiBusinessBindingsKey });
  }

  function commit(
    slotId: AiBusinessSlotId,
    patch: { providerInstanceId?: string; modelId?: string | null },
  ) {
    setBusySlot(slotId);
    try {
      updateSetting(
        "aiBusinessBindings",
        withSlotBinding(settings.aiBusinessBindings, slotId, patch),
      );
    } finally {
      setBusySlot(null);
    }
    // 写设置后能力门控结论可能变化（实例停用/卸载），必须重读而不是沿用旧快照。
    // 立即重读可能抢在 `save_app_settings` 落盘之前，因此再补一次延迟重读。
    refresh();
    window.setTimeout(refresh, 600);
  }

  async function reprobe(instanceId: string) {
    try {
      await checkProviderRuntime(instanceId);
      notify.success("已发起主动探活，完成后绑定状态会自动刷新", {
        dedupeKey: "ai-bindings-reprobe",
      });
    } catch (error) {
      notify.error(error instanceof Error ? error.message : String(error), {
        dedupeKey: "ai-bindings-reprobe-error",
      });
    }
  }

  if (bindingsQuery.isError) {
    return (
      <EmptyState
        description={String(bindingsQuery.error)}
        icon={<Link2 className="size-5" />}
        title="读取 AI 业务绑定失败"
      />
    );
  }

  if (slotViews.length === 0) {
    return (
      <EmptyState
        description={
          bindingsQuery.isLoading
            ? "正在读取四个业务槽位的绑定与能力门控…"
            : "当前没有可展示的业务槽位。"
        }
        icon={<Link2 className="size-5" />}
        title="AI 业务绑定"
      />
    );
  }

  return (
    <RenderSafeScrollSurface className="h-full overflow-y-auto pr-1">
      <div className="flex flex-col gap-5 pb-6">
        <Panel padding="md" variant="muted">
          <p className="text-body-sm text-on-surface-variant">
            全系统调用 AI
            能力的业务收敛为四个槽位，每个槽位绑定到具体运行时实例。
            不满足必需能力或尚未探活确认能力的实例会保持可见但置灰，并注明具体原因；
            绑定失效时系统绝不会在后台偷换到其他实例。
          </p>
        </Panel>

        {GROUPS.map((group) => {
          const slots: AiBindingSlotView[] = slotViews.filter((slot) => {
            const meta = AI_BUSINESS_SLOTS.find(
              (item) => item.id === slot.slot,
            );
            return (meta?.group ?? "stateless") === group;
          });
          if (slots.length === 0) return null;
          const label = AI_BUSINESS_GROUP_LABELS[group];
          return (
            <section className="flex flex-col gap-3" key={group}>
              <header className="flex flex-col gap-1">
                <h2 className="text-title-sm font-semibold text-on-surface">
                  {label.title}
                </h2>
                <p className="text-body-sm text-on-surface-variant">
                  {label.hint}
                </p>
              </header>
              {slots.map((slot) => (
                <AiBindingSlotCard
                  busy={busySlot === slot.slot}
                  highlighted={focusSlot === slot.slot}
                  key={slot.slot}
                  onReprobe={(instanceId) => void reprobe(instanceId)}
                  onSelectInstance={(slotId, instanceId) =>
                    commit(slotId, {
                      providerInstanceId: instanceId,
                      // 换实例时旧的模型覆盖不再成立，回到「跟随实例默认模型」。
                      modelId: null,
                    })
                  }
                  onSelectModel={(slotId, modelId) =>
                    commit(slotId, { modelId })
                  }
                  slot={slot}
                />
              ))}
            </section>
          );
        })}
      </div>
    </RenderSafeScrollSurface>
  );
}
