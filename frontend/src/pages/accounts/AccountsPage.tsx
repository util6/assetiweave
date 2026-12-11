import { useEffect, useState } from "react";
import { Download, KeyRound, Plus } from "lucide-react";

import { PillTabs, type PillTabItem } from "../../components/common/PillTabs";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { AddAccountDialog } from "../../components/accounts/AddAccountDialog";
import { AgentAccountsView } from "../../components/accounts/AgentAccountsView";
import { ExternalImportDialog } from "../../components/accounts/ExternalImportDialog";
import { WebAccountsPanel } from "../../components/accounts/WebAccountsPanel";
import { PageHeader } from "../../components/foundation/PageHeader";
import { Button } from "../../components/ui/button";
import {
  useAppUiStore,
  type AccountsTabId,
} from "../../store/ui/appUiStore";

const TABS: PillTabItem<AccountsTabId>[] = [
  { id: "agent", label: "Agent 账号与凭证" },
  { id: "web", label: "网页同步账号" },
];

/**
 * 一级「账号」工作区（工单 417）：与 Skill / MCP / 对话记录 / 记忆 / 运行时管理完全平级。
 *
 * 壳层严格走 `WorkspacePageShell` + `RenderSafeScrollSurface`：
 * 「Agent 账号与凭证」的左栏是 local 滚动面、右栏详情是唯一的 primary 滚动面；
 * 「网页同步账号」是单一 primary 滚动面。页头折叠只由 primary 驱动。
 *
 * 顶栏的「+ 添加账号」与「外部导入」由工单 418 落地为真实向导。
 */
export function AccountsPage({
  onOpenEngineLedger,
}: {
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
  const [activeTab, setActiveTab] = useState<AccountsTabId>("agent");
  const [dialog, setDialog] = useState<"add" | "import" | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [deepLink, setDeepLink] = useState<{
    brand: string | null;
    instanceId: string | null;
  }>({ brand: null, instanceId: null });

  useEffect(() => {
    if (!requestedTab) return;
    setActiveTab(requestedTab);
    setDeepLink({
      brand: brandFilter,
      instanceId: focusInstanceId,
    });
    clearRequestedTab();
  }, [
    brandFilter,
    clearRequestedTab,
    focusInstanceId,
    requestedTab,
  ]);

  return (
    <WorkspacePageShell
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
      toolbar={
        <PillTabs<AccountsTabId>
          activeId={activeTab}
          ariaLabel="账号工作区视图切换"
          items={TABS}
          onSelect={(id) => setActiveTab(id)}
          size="sm"
        />
      }
    >
      {activeTab === "agent" ? (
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
