import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Cpu } from "lucide-react";

import { providerInstancesQueryOptions } from "../../app/query/providerQueries";
import { SingleChatWorkspace } from "../../components/agent-workspace/single/SingleChatWorkspace";
import { TeamWorkspace } from "../../components/agent-workspace/team/TeamWorkspace";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AiBusinessBindingsView } from "../../components/runtime/bindings/AiBusinessBindingsView";
import {
  useAppUiStore,
  type AiCapabilitiesTabId,
  type AiProvidersTabId,
} from "../../store/ui/appUiStore";

const TAB_IDS = ["bindings", "chat", "team"] as const;

function normalizeSubNavId(value: string): AiCapabilitiesTabId {
  return (TAB_IDS as readonly string[]).includes(value)
    ? (value as AiCapabilitiesTabId)
    : "bindings";
}

/**
 * 一级「AI 能力（N）」工作区（#532）：
 * - `bindings`（默认首屏）：采用 `WorkspacePageShell` + 可折叠 `PageHeader`；
 * - `chat` / `team`：直接铺满 `--app-route-viewport-height` 全高视口，
 *   消除原工作台冗余 `48px` 二级 `PillTabs` 顶栏与旧本地账号弹窗；
 *   会话态托管于 `useAgentChatUiStore`，切子页绝不丢失消息与草稿。
 */
export function AiCapabilitiesPage({
  activeSubNavId = "bindings",
  onNavigateSubNav,
  onOpenAiProviders,
}: {
  activeSubNavId?: string;
  onNavigateSubNav?: (subNavId: AiCapabilitiesTabId) => void;
  onOpenAiProviders?: (target: {
    tab: AiProvidersTabId;
    instanceId?: string | null;
  }) => void;
} = {}) {
  const requestedTab = useAppUiStore(
    (state) => state.aiCapabilitiesRequestedTab,
  );
  const focusSlot = useAppUiStore(
    (state) => state.aiCapabilitiesBindingFocusSlot,
  );
  const clearRequestedTab = useAppUiStore(
    (state) => state.clearAiCapabilitiesRequestedTab,
  );
  const instancesQuery = useQuery(providerInstancesQueryOptions());

  const activeView = normalizeSubNavId(activeSubNavId);

  useEffect(() => {
    if (!requestedTab) return;
    clearRequestedTab();
    if (requestedTab !== activeView) {
      onNavigateSubNav?.(requestedTab);
    }
  }, [activeView, clearRequestedTab, onNavigateSubNav, requestedTab]);

  const handleOpenAccount = (instanceId: string | null) => {
    if (!onOpenAiProviders) return;
    if (!instanceId) {
      onOpenAiProviders({ tab: "accounts", instanceId: null });
      return;
    }
    const matched = (instancesQuery.data ?? []).find(
      (item) => item.instanceId === instanceId,
    );
    const targetTab: AiProvidersTabId =
      matched?.driver === "direct_http" ? "api" : "accounts";
    onOpenAiProviders({ tab: targetTab, instanceId });
  };

  if (activeView === "chat") {
    return (
      <div className="flex h-[var(--app-route-viewport-height)] min-h-0 w-full flex-col overflow-hidden bg-theme-background">
        <SingleChatWorkspace
          onOpenAiProviders={
            onOpenAiProviders
              ? () => onOpenAiProviders({ tab: "accounts" })
              : undefined
          }
        />
      </div>
    );
  }

  if (activeView === "team") {
    return (
      <div className="flex h-[var(--app-route-viewport-height)] min-h-0 w-full flex-col overflow-hidden bg-theme-background">
        <TeamWorkspace />
      </div>
    );
  }

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          description="M-to-N 能力总线中枢：把外部提供方按协议能力契约匹配到五个原子业务槽位，并与单聊/群聊平铺协作。"
          eyebrow="能力总线"
          icon={<Cpu size={16} />}
          title="AI 能力"
        />
      }
    >
      <AiBusinessBindingsView
        focusSlot={focusSlot}
        onOpenAccount={handleOpenAccount}
      />
    </WorkspacePageShell>
  );
}
