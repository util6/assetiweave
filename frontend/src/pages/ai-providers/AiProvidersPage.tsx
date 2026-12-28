import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Plug } from "lucide-react";

import { AddAccountDialog } from "../../components/accounts/AddAccountDialog";
import { AgentAccountsView } from "../../components/accounts/AgentAccountsView";
import { ExternalImportDialog } from "../../components/accounts/ExternalImportDialog";
import { AcpProvidersView } from "../../components/ai-providers/acp/AcpProvidersView";
import { DirectHttpApiView } from "../../components/ai-providers/api/DirectHttpApiView";
import {
  PageMetrics,
  type PageMetric,
} from "../../components/common/PageMetrics";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { useAiProvidersUiStore } from "../../store/ui/aiProvidersUiStore";
import {
  useAppUiStore,
  type AiProvidersTabId,
} from "../../store/ui/appUiStore";

const TAB_IDS = ["acp", "api", "accounts"] as const;

function normalizeSubNavId(value: string): AiProvidersTabId {
  return (TAB_IDS as readonly string[]).includes(value)
    ? (value as AiProvidersTabId)
    : "acp";
}

/**
 * 一级「AI 接入（M）」工作区（工单 532）：
 * 统一收口所有外部 AI 能力提供方：ACP（市场+台账合一）、API（OpenAI Direct HTTP）、
 * 账号凭证（ACP 多账号）。Header 仅承载指标胶囊与手册按钮，操作按钮统一归入唯一 DataToolbar。
 */
export function AiProvidersPage({
  activeSubNavId = "acp",
  onManualOpen,
  onNavigateSubNav,
}: {
  activeSubNavId?: string;
  onManualOpen?: () => void;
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
  const [headerMetrics, setHeaderMetrics] = useState<PageMetric[]>([]);
  const [headerExtras, setHeaderExtras] = useState<ReactNode>(null);

  const activeView = normalizeSubNavId(activeSubNavId);

  const handleMetricsChange = useCallback((metrics: PageMetric[]) => {
    setHeaderMetrics(metrics);
  }, []);

  const handleHeaderExtrasChange = useCallback((extras: ReactNode) => {
    setHeaderExtras(extras);
  }, []);

  useEffect(() => {
    setHeaderMetrics([]);
    setHeaderExtras(null);
  }, [activeView]);

  useEffect(() => {
    if (!requestedTab) return;
    const providersUi = useAiProvidersUiStore.getState();
    if (requestedTab === "acp") {
      providersUi.applyAcpDeepLink({
        statusFilter: requestedAcpFilter,
        focusEngine: requestedFocusEngine ?? undefined,
      });
    } else if (requestedTab === "api") {
      if (focusInstanceId) {
        providersUi.setApiFocusInstanceId(focusInstanceId);
      }
    } else {
      providersUi.applyAccountsDeepLink({
        brand: brandFilter,
        instanceId: focusInstanceId ?? undefined,
      });
    }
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

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={
            headerExtras || headerMetrics.length > 0 ? (
              <div className="flex flex-wrap items-center justify-end gap-2">
                {headerExtras}
                {headerMetrics.length > 0 ? (
                  <PageMetrics metrics={headerMetrics} />
                ) : null}
              </div>
            ) : undefined
          }
          description="统一管理外部 AI 能力提供方：ACP 引擎与市场、Direct HTTP API 端点与多账号凭证。"
          eyebrow="外部能力提供方"
          icon={<Plug size={16} />}
          title="AI 接入"
          titleAction={
            onManualOpen ? (
              <ManualHelpButton onOpen={onManualOpen} />
            ) : undefined
          }
        />
      }
    >
      {activeView === "acp" ? (
        <AcpProvidersView
          onHeaderExtrasChange={handleHeaderExtrasChange}
          onMetricsChange={handleMetricsChange}
          onOpenAccounts={(target) => {
            useAiProvidersUiStore.getState().applyAccountsDeepLink({
              brand: target.brand ?? null,
              instanceId: target.instanceId ?? undefined,
            });
            onNavigateSubNav?.("accounts");
          }}
        />
      ) : activeView === "api" ? (
        <DirectHttpApiView
          key={`api-${reloadToken}`}
          onAddEndpoint={() => setDialog("add-api")}
          onMetricsChange={handleMetricsChange}
        />
      ) : (
        <AgentAccountsView
          key={`accounts-${reloadToken}`}
          onAddAccount={() => setDialog("add-account")}
          onImport={() => setDialog("import")}
          onMetricsChange={handleMetricsChange}
          onOpenAcpEngines={(driver) => {
            useAiProvidersUiStore.getState().applyAcpDeepLink({
              statusFilter: "installed",
              focusEngine: driver ?? undefined,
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
