import { useEffect, useState } from "react";
import { Download, KeyRound, Plus } from "lucide-react";

import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { AddAccountDialog } from "../../components/accounts/AddAccountDialog";
import { AgentAccountsView } from "../../components/accounts/AgentAccountsView";
import { ExternalImportDialog } from "../../components/accounts/ExternalImportDialog";
import { WebAccountsPanel } from "../../components/accounts/WebAccountsPanel";
import { PageHeader } from "../../components/foundation/PageHeader";
import { Button } from "../../components/ui/button";
import { useAppUiStore } from "../../store/ui/appUiStore";

/**
 * 一级「账号」工作区（工单 417 / 工单 430 壳层收敛）。
 *
 * 两个视图（Agent 账号与凭证 / 网页同步账号）由顶部 `SubNavigation` 平铺，
 * 页面内**不再保留重复的视图切换 `PillTabs`**，壳层为不带 toolbar 的
 * `WorkspacePageShell` + 子视图自带 `RenderSafeScrollSurface`。
 *
 * 顶栏的「+ 添加账号」与「外部导入」由工单 418 落地为真实向导。
 */
export function AccountsPage({
  activeSubNavId = "agent",
  onNavigateSubNav,
  onOpenEngineLedger,
}: {
  /** 当前顶部 SubNavigation 选中的子页。 */
  activeSubNavId?: string;
  /** 深链改走标准子页路由。 */
  onNavigateSubNav?: (subNavId: string) => void;
  /** 双向深链：一级「账号」→ 一级「运行时管理 → 已装运行时」引擎台账。 */
  onOpenEngineLedger?: () => void;
}) {
  const requestedTab = useAppUiStore((state) => state.accountsRequestedTab);
  const brandFilter = useAppUiStore((state) => state.accountsBrandFilter);
  const focusInstanceId = useAppUiStore(
    (state) => state.accountsFocusInstanceId,
  );
  const clearRequestedTab = useAppUiStore(
    (state) => state.clearAccountsRequestedTab,
  );
  const [dialog, setDialog] = useState<"add" | "import" | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [deepLink, setDeepLink] = useState<{
    brand: string | null;
    instanceId: string | null;
  }>({ brand: null, instanceId: null });

  const activeView = activeSubNavId === "web" ? "web" : "agent";

  useEffect(() => {
    if (!requestedTab) return;
    setDeepLink({
      brand: brandFilter,
      instanceId: focusInstanceId,
    });
    if (requestedTab !== activeView) {
      onNavigateSubNav?.(requestedTab);
      return;
    }
    clearRequestedTab();
  }, [
    activeView,
    brandFilter,
    clearRequestedTab,
    focusInstanceId,
    onNavigateSubNav,
    requestedTab,
  ]);

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={
            <div className="flex items-center gap-2">
              <Button
                onClick={() => setDialog("add")}
                size="sm"
                variant="default"
              >
                <Plus aria-hidden className="mr-1.5 size-4" />
                添加账号
              </Button>
              <Button
                onClick={() => setDialog("import")}
                size="sm"
                variant="outline"
              >
                <Download aria-hidden className="mr-1.5 size-4" />
                外部导入
              </Button>
            </div>
          }
          description="账号与认证凭证是一级 AI 资产：这里管钥匙与职责，运行时管发动机与业务槽位。"
          eyebrow="账号与凭证"
          icon={<KeyRound size={16} />}
          title="账号"
        />
      }
    >
      {activeView === "agent" ? (
        <AgentAccountsView
          brandFilter={deepLink.brand}
          focusInstanceId={deepLink.instanceId}
          key={`agent-${reloadToken}`}
          onOpenEngineLedger={onOpenEngineLedger}
        />
      ) : (
        <WebAccountsPanel />
      )}
      {dialog === "add" ? (
        <AddAccountDialog
          onClose={() => setDialog(null)}
          onCreated={() => setReloadToken((token) => token + 1)}
        />
      ) : null}
      {dialog === "import" ? (
        <ExternalImportDialog
          onClose={() => setDialog(null)}
          onImported={() => setReloadToken((token) => token + 1)}
        />
      ) : null}
    </WorkspacePageShell>
  );
}
