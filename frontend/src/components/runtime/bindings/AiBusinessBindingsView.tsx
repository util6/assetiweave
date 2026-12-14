/**
 * 「运行时管理 → AI 业务绑定」集中视图（Issue 407）。
 *
 * 只做三件事：读后端四槽位读模型、按工作负载分类分组渲染、把用户的实例/模型选择写回
 * 应用设置。写绑定走既有 `save_app_settings`，因此与 `settings` 状态域修订同事务。
 *
 * 绑定失效时**绝不**自动改绑：这里只在用户显式选择时写设置。
 */
import { useEffect, useMemo } from "react";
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
import { useAiBusinessBindings } from "./useAiBusinessBindings";

export interface AiBusinessBindingsViewProps {
  /** 深链跳转时需要高亮的槽位。 */
  focusSlot?: AiBusinessSlotId | null;
  /** 双向深链：槽位 → 一级「账号」工作区并定位到目标账号实例。 */
  onOpenAccount?: (instanceId: string) => void;
}

const GROUPS = ["stateless", "stateful"] as const;

function externalNoticeForSlot(
  slotId: AiBusinessSlotId,
  settings: ReturnType<typeof useAppSettings>["settings"],
): string | null {
  if (
    slotId === "translation.card" &&
    settings.conversationTranslation.provider !== "cli"
  ) {
    return "卡片翻译当前切在非 AI 预留渠道：AI 绑定在切回「宿主机 CLI」前不会生效。";
  }
  if (slotId === "memory.cognition" && !settings.memory.generationEnabled) {
    return "记忆生成当前已关闭：即使绑定就绪也不会发起提炼。";
  }
  return null;
}

export function AiBusinessBindingsView({
  focusSlot = null,
  onOpenAccount,
}: AiBusinessBindingsViewProps) {
  const { settings, updateSetting } = useAppSettings();
  const bindingsQuery = useAiBusinessBindings();

  const slotViews = useMemo(
    () => orderedSlotViews(bindingsQuery.data ?? { slots: [] }),
    [bindingsQuery.data],
  );

  useEffect(() => {
    if (!focusSlot) return;
    const target = document.querySelector(`[data-slot-id="${focusSlot}"]`);
    target?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [focusSlot, slotViews.length]);

  function commit(
    slotId: AiBusinessSlotId,
    patch: { providerInstanceId?: string; modelId?: string | null },
  ) {
    updateSetting(
      "aiBusinessBindings",
      withSlotBinding(settings.aiBusinessBindings, slotId, patch),
    );
    // 写设置后能力门控结论可能变化（实例停用/卸载），必须重读而不是沿用旧快照。
    // 这里刻意**不**自己抢着重读：`save_app_settings` 与 `settings` 状态域修订同事务，
    // `state-invalidated { domains: ["settings"] }` 到达后由 `StateInvalidationBridge`
    // 精准失效本查询（ADR-0025）。任何定时器都只是在和落盘时刻赌一把。
  }

  async function reprobe(instanceId: string) {
    try {
      // 后台长任务静默提交：进行中状态由按钮忙碌态与任务中心承担，终态由左下角任务气泡
      // 汇报，这里绝不弹「已发起/已开始」横幅。
      await checkProviderRuntime(instanceId);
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
    <RenderSafeScrollSurface
      className="h-full overflow-y-auto pr-1"
      scrollRole="primary"
    >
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
                  externalNotice={externalNoticeForSlot(slot.slot, settings)}
                  highlighted={focusSlot === slot.slot}
                  key={slot.slot}
                  onOpenAccount={onOpenAccount}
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
