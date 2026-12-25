import { useEffect, useState } from "react";
import { Download, Plug, Plus } from "lucide-react";

import { AddAccountDialog } from "../../components/accounts/AddAccountDialog";
import { AgentAccountsView } from "../../components/accounts/AgentAccountsView";
import { ExternalImportDialog } from "../../components/accounts/ExternalImportDialog";
import { AcpProvidersView } from "../../components/ai-providers/acp/AcpProvidersView";
import { DirectHttpApiView } from "../../components/ai-providers/api/DirectHttpApiView";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { Button } from "../../components/ui/button";
import {
  useAppUiStore,
  type AcpStatusFilter,
  type AiProvidersTabId,
} from "../../store/ui/appUiStore";

const TAB_IDS = ["acp", "api", "accounts"] as const;

function normalizeSubNavId(value: string): AiProvidersTabId {
  return (TAB_IDS as readonly string[]).includes(value)
    ? (value as AiProvidersTabId)
    : "acp";
}

/**
 * 一级「AI 接入（M）」工作区（#532）：
 * 统一收口所有外部 AI 能力提供方：ACP（市场+台账合一）、API（OpenAI Direct HTTP）、
 * 账号凭证（ACP 多账号）。网页同步账号已回归「对话记录 → 网页记录」。
 */
export function AiProvidersPage({
  activeSubNavId = "acp",
  onNavigateSubNav,
}: {
  activeSubNavId?: string;
  onNavigateSubNav?: (subNavId: AiProvidersTabId) => void;
} = {}) {
  const requestedTab = useAppUiStore((state) => state.aiProvidersRequestedTab);
  const brandFilter = useAppUiStore((state) => state.aiProvidersBrandFilter);
  const focusInstanceId = useAppUiStore(
    (state) => state.aiProvidersFocusInstanceId,
  );
  const requestedAcpFilter = useAppUiStore(
    (state) => state.aiProvidersAcpFilter,
  );
  const requestedFocusEngine = useAppUiStore(
    (state) => state.aiProvidersFocusEngine,
  );
  const clearRequestedTab = useAppUiStore(
    (state) => state.clearAiProvidersRequestedTab,
  );

  const [dialog, setDialog] = useState<
    "add-account" | "add-api" | "import" | null
  >(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [deepLink, setDeepLink] = useState<{
    brand: string | null;
    instanceId: string | null;
    acpFilter: AcpStatusFilter | null;
    focusEngine: string | null;
  }>({ brand: null, instanceId: null, acpFilter: null, focusEngine: null });

  const activeView = normalizeSubNavId(activeSubNavId);

  useEffect(() => {
    if (!requestedTab) return;
    setDeepLink({
      brand: brandFilter,
      instanceId: focusInstanceId,
      acpFilter: requestedAcpFilter,
      focusEngine: requestedFocusEngine,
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
    requestedAcpFilter,
    requestedFocusEngine,
    requestedTab,
  ]);

  const headerActions =
    activeView === "api" ? (
      <Button onClick={() => setDialog("add-api")} size="sm" variant="default">
        <Plus aria-hidden className="mr-1.5 size-4" />
        添加 API 端点
      </Button>
    ) : activeView === "accounts" ? (
      <div className="flex items-center gap-2">
        <Button
          onClick={() => setDialog("add-account")}
          size="sm"
          variant="default"
        >
          <Plus aria-hidden className="mr-1.5 size-4" />
          添加账号
        </Button>
        <Button onClick={() => setDialog("import")} size="sm" variant="outline">
          <Download aria-hidden className="mr-1.5 size-4" />
          外部导入
        </Button>
      </div>
    ) : null;

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={headerActions}
          description="统一管理外部 AI 能力提供方：ACP 引擎与市场、Direct HTTP API 端点与多账号凭证。"
          eyebrow="外部能力提供方"
          icon={<Plug size={16} />}
          title="AI 接入"
        />
      }
    >
      {activeView === "acp" ? (
        <AcpProvidersView
          focusEngine={deepLink.focusEngine}
          initialStatusFilter={deepLink.acpFilter}
          onOpenAccounts={(target) => {
            setDeepLink({
              brand: target.brand ?? null,
              instanceId: target.instanceId ?? null,
              acpFilter: null,
              focusEngine: null,
            });
            onNavigateSubNav?.("accounts");
          }}
        />
      ) : activeView === "api" ? (
        <DirectHttpApiView
          focusInstanceId={deepLink.instanceId}
          key={`api-${reloadToken}`}
          onAddEndpoint={() => setDialog("add-api")}
        />
      ) : (
        <AgentAccountsView
          brandFilter={deepLink.brand}
          focusInstanceId={deepLink.instanceId}
          key={`accounts-${reloadToken}`}
          onOpenAcpEngines={(driver) => {
            setDeepLink({
              brand: null,
              instanceId: null,
              acpFilter: "installed",
              focusEngine: driver ?? null,
            });
            onNavigateSubNav?.("acp");
          }}
        />
      )}

      {dialog === "add-api" ? (
        <AddAccountDialog
          allowedModes={["direct_http"]}
          onClose={() => setDialog(null)}
          onCreated={() => setReloadToken((token) => token + 1)}
        />
      ) : null}
      {dialog === "add-account" ? (
        <AddAccountDialog
          allowedModes={["gateway", "oauth"]}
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
