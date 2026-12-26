import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Cpu } from "lucide-react";

import { providerKeys } from "../../app/query/providerQueries";
import { SingleChatWorkspace } from "../../components/agent-workspace/single/SingleChatWorkspace";
import { TeamWorkspace } from "../../components/agent-workspace/team/TeamWorkspace";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AiBusinessBindingsView } from "../../components/runtime/bindings/AiBusinessBindingsView";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import {
  useAppUiStore,
  type AiCapabilitiesTabId,
  type AiProvidersTabId,
} from "../../store/ui/appUiStore";
import type { ProviderInstanceView } from "../../types/agentProviders";

const TAB_IDS = ["bindings", "chat", "team"] as const;

function normalizeSubNavId(value: string): AiCapabilitiesTabId {
  return (TAB_IDS as readonly string[]).includes(value)
    ? (value as AiCapabilitiesTabId)
    : "bindings";
}

/**
 * 一级「AI 能力（N）」工作区（工单 532）：
 * - `bindings`（默认首屏）：采用 `WorkspacePageShell` + 可折叠 `PageHeader`；
 * - `chat` / `team`：直接铺满 `--app-route-viewport-height` 全高视口，
 *   会话态托管于 `useAgentChatUiStore`，切子页绝不丢失消息与草稿。
 */
export function AiCapabilitiesPage({
  activeSubNavId = "bindings",
  onManualOpen,
  onNavigateSubNav,
  onOpenAiProviders,
}: {
  activeSubNavId?: string;
  onManualOpen?: () => void;
  onNavigateSubNav?: (subNavId: AiCapabilitiesTabId) => void;
  onOpenAiProviders?: (target: {
    tab: AiProvidersTabId;
    instanceId?: string | null;
  }) => void;
} = {}) {
  const queryClient = useQueryClient();
  const requestedTab = useAppUiStore(
    (state) => state.aiCapabilitiesRequestedTab,
  );
  const focusSlot = useAppUiStore(
    (state) => state.aiCapabilitiesBindingFocusSlot,
  );
  const clearRequestedTab = useAppUiStore(
    (state) => state.clearAiCapabilitiesRequestedTab,
  );
  const clearBindingFocusSlot = useAppUiStore(
    (state) => state.clearAiCapabilitiesBindingFocusSlot,
  );

  const activeView = normalizeSubNavId(activeSubNavId);

  useEffect(() => {
    if (!requestedTab) return;
    clearRequestedTab();
    if (requestedTab !== activeView) {
      onNavigateSubNav?.(requestedTab);
    }
  }, [activeView, clearRequestedTab, onNavigateSubNav, requestedTab]);

  const handleOpenAccount = (
    instanceId: string | null,
    driver?: string | null,
  ) => {
    if (!onOpenAiProviders) return;
    if (!instanceId) {
      onOpenAiProviders({ tab: "accounts", instanceId: null });
      return;
    }
    const cachedInstances = queryClient.getQueryData<ProviderInstanceView[]>(
      providerKeys.instances(),
    );
    const resolvedDriver =
      driver ??
      cachedInstances?.find((item) => item.instanceId === instanceId)?.driver;
    const targetTab: AiProvidersTabId =
      resolvedDriver === "direct_http" ? "api" : "accounts";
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
          titleAction={
            onManualOpen ? <ManualHelpButton onOpen={onManualOpen} /> : undefined
          }
        />
      }
    >
      <AiBusinessBindingsView
        focusSlot={focusSlot}
        onFocusSlotConsumed={clearBindingFocusSlot}
        onOpenAccount={handleOpenAccount}
      />
    </WorkspacePageShell>
  );
}
