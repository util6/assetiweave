import { useEffect, useState } from "react";
import { Cpu, Link2, Store } from "lucide-react";
import { PillTabs, type PillTabItem } from "../../components/common/PillTabs";
import { RuntimeEngineLedgerView } from "../../components/runtime/RuntimeEngineLedgerView";
import { RuntimeMarketView } from "../../components/runtime/market/RuntimeMarketView";
import { AiBusinessBindingsView } from "../../components/runtime/bindings/AiBusinessBindingsView";
import { useAppUiStore } from "../../store/ui/appUiStore";
import type { RuntimeTabId } from "../../store/ui/appUiStore";

/**
 * 一级「运行时管理」工作区（Issue 379 / 工单 417 瘦身）。
 *
 * 只服务 ACP Provider 运行时与独立的 ACP 市场；对话 Adapter 市场与网页同步
 * 市场继续留在各自业务域，这里不设跨业务的中央插件列表。
 *
 * Issue 407 在顶栏 `PillTabs` 上新增第三个视图「AI 业务绑定」——刻意不做成新的 subNav 条目，
 * 因为 `router/menu.ts` 的 `runtime` subNav 只有 `installed`，加进去会破坏结构。
 *
 * 工单 417 起「已装运行时」收敛为纯粹的引擎台账：账号级凭据、模型偏好、敏感环境变量与
 * 实例级启动参数全部迁到一级「账号」工作区。
 */
export function RuntimeManagementPage({
  onOpenAccounts,
}: {
  /** 双向深链：引擎台账 / AI 业务绑定槽位 → 一级「账号」工作区。 */
  onOpenAccounts?: (target: {
    brand?: string | null;
    instanceId?: string | null;
  }) => void;
} = {}) {
  const requestedTab = useAppUiStore((state) => state.runtimeRequestedTab);
  const focusSlot = useAppUiStore((state) => state.runtimeBindingFocusSlot);
  const clearRequestedTab = useAppUiStore(
    (state) => state.clearRuntimeRequestedTab,
  );
  const [activeTab, setActiveTab] = useState<RuntimeTabId>(
    () => requestedTab ?? "installed",
  );

  useEffect(() => {
    if (requestedTab) {
      setActiveTab(requestedTab);
      clearRequestedTab();
    }
  }, [clearRequestedTab, requestedTab]);

  const tabs: PillTabItem<RuntimeTabId>[] = [
    {
      id: "installed",
      label: "已装运行时",
      icon: <Cpu className="h-3.5 w-3.5" />,
    },
    {
      id: "market",
      label: "ACP 市场",
      icon: <Store className="h-3.5 w-3.5" />,
    },
    {
      id: "bindings",
      label: "AI 业务绑定",
      icon: <Link2 className="h-3.5 w-3.5" />,
    },
  ];

  return (
    <div className="flex h-full w-full flex-col bg-background">
      <div className="flex h-12 shrink-0 items-center gap-3 border-b border-theme-card-border/60 bg-theme-toolbar/70 px-4 backdrop-blur-md">
        <div className="flex items-center gap-2 text-primary-strong">
          <Cpu className="h-4 w-4" />
          <span className="text-label-caps font-semibold uppercase tracking-wider text-on-surface">
            运行时管理
          </span>
        </div>

        <div className="h-4 w-[1px] bg-theme-card-border/60" />

        <PillTabs<RuntimeTabId>
          activeId={activeTab}
          ariaLabel="运行时视图切换"
          items={tabs}
          onSelect={(id) => setActiveTab(id)}
          size="sm"
        />
      </div>

      <div className="min-h-0 flex-1 overflow-hidden p-4">
        {activeTab === "installed" ? (
          <RuntimeEngineLedgerView onOpenAccounts={onOpenAccounts} />
        ) : activeTab === "market" ? (
          <RuntimeMarketView />
        ) : (
          <AiBusinessBindingsView
            focusSlot={focusSlot}
            onOpenAccount={(instanceId) => onOpenAccounts?.({ instanceId })}
          />
        )}
      </div>
    </div>
  );
}
