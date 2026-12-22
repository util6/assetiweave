import { useEffect } from "react";
import { Cpu } from "lucide-react";

import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AiBusinessBindingsView } from "../../components/runtime/bindings/AiBusinessBindingsView";
import { RuntimeEngineLedgerView } from "../../components/runtime/RuntimeEngineLedgerView";
import { RuntimeMarketView } from "../../components/runtime/market/RuntimeMarketView";
import { useAppUiStore } from "../../store/ui/appUiStore";

const RUNTIME_SUB_NAV_IDS = ["installed", "market", "bindings"] as const;

export type RuntimeSubNavId = (typeof RUNTIME_SUB_NAV_IDS)[number];

function normalizeSubNavId(value: string): RuntimeSubNavId {
  return (RUNTIME_SUB_NAV_IDS as readonly string[]).includes(value)
    ? (value as RuntimeSubNavId)
    : "installed";
}

/**
 * 一级「运行时管理」工作区（工单 430 壳层收敛）。
 *
 * 三个视图（已装运行时 / ACP 市场 / AI 业务绑定）由顶部 `SubNavigation` 平铺，
 * 页面内**不再自绘第二排视图切换栏**，整页收口为 `WorkspacePageShell`：
 * 页头 + 主内容区（不带 toolbar 的标准结构），每个视图内部自带唯一
 * `RenderSafeScrollSurface(scrollRole="primary")` 驱动页头折叠。
 */
export function RuntimeManagementPage({
  activeSubNavId = "installed",
  onNavigateSubNav,
  onOpenAccounts,
}: {
  /** 当前顶部 SubNavigation 选中的子页。 */
  activeSubNavId?: string;
  /** 深链改走标准子页路由；缺省时页面保持当前子页不动。 */
  onNavigateSubNav?: (subNavId: string) => void;
  /** 双向深链：引擎台账 / AI 业务绑定槽位 / ACP 市场核心引擎 → 一级「账号」工作区。 */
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
  const activeView = normalizeSubNavId(activeSubNavId);

  useEffect(() => {
    if (!requestedTab) return;
    clearRequestedTab();
    if (requestedTab !== activeView) {
      onNavigateSubNav?.(requestedTab);
    }
  }, [activeView, clearRequestedTab, onNavigateSubNav, requestedTab]);

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          description="引擎台账、ACP 市场与 AI 业务绑定三块能力平铺在顶部子导航，页面内不再嵌套视图切换。"
          eyebrow="运行时与引擎"
          icon={<Cpu size={16} />}
          title="运行时管理"
        />
      }
    >
      {activeView === "installed" ? (
        <RuntimeEngineLedgerView onOpenAccounts={onOpenAccounts} />
      ) : activeView === "market" ? (
        <RuntimeMarketView
          onOpenAccounts={onOpenAccounts}
          onOpenInstalledRuntimes={() => onNavigateSubNav?.("installed")}
        />
      ) : (
        <AiBusinessBindingsView
          focusSlot={focusSlot}
          onOpenAccount={(instanceId) => onOpenAccounts?.({ instanceId })}
        />
      )}
    </WorkspacePageShell>
  );
}
