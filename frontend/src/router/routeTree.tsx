import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  lazyRouteComponent,
  Navigate,
  Outlet,
} from "@tanstack/react-router";
import { webAccountsQueryOptions } from "../app/query/accountQueries";
import { skillLocalPathRemappingsQueryOptions } from "../app/query/catalogQueries";
import {
  conversationAdaptersQueryOptions,
  conversationSessionsInfiniteQueryOptions,
  conversationSkillInvocationOverviewQueryOptions,
} from "../app/query/conversationQueries";
import { memoryRecentSnapshotQueryOptions } from "../app/query/memoryQueries";
import { usageDashboardQueryOptions } from "../app/query/usageQueries";
import { AppSkeleton } from "../components/foundation/skeleton";
import { buildRecentQueryParams } from "../components/memory/recent/recentModel";
import { TaskNotificationBubble } from "../components/tasks/TaskNotificationBubble";
import { useConversationUiStore } from "../store/ui/conversationUiStore";
import { useAppUiStore } from "../store/ui/appUiStore";
import { useMemoryUiStore } from "../store/ui/memoryUiStore";
import { useUsageUiStore } from "../store/ui/usageUiStore";
import { useWorkspaceContext } from "./WorkspaceContext";
import { createConversationNavigationTarget } from "./navigationTargets";

/** 路由上下文：注入 QueryClient，供 hover 预加载预热目标页数据。 */
export interface AppRouterContext {
  queryClient?: QueryClient;
}

const CatalogPage = lazyRouteComponent(
  () => import("../pages/catalog/CatalogPage"),
  "CatalogPage",
);
const ConversationsPage = lazyRouteComponent(
  () => import("../pages/conversations/ConversationsPage"),
  "ConversationsPage",
);
const UsageDashboardPage = lazyRouteComponent(
  () => import("../pages/conversations/UsageDashboardPage"),
  "UsageDashboardPage",
);
const SkillInvocationsPage = lazyRouteComponent(
  () => import("../pages/conversations/SkillInvocationsPage"),
  "SkillInvocationsPage",
);
const SkillGroupsPage = lazyRouteComponent(
  () => import("../pages/groups/SkillGroupsPage"),
  "SkillGroupsPage",
);
const SkillMountsPage = lazyRouteComponent(
  () => import("../pages/mounts/SkillMountsPage"),
  "SkillMountsPage",
);
const PromptOverviewPage = lazyRouteComponent(
  () => import("../pages/prompts/PromptOverviewPage"),
  "PromptOverviewPage",
);
const SourcesPage = lazyRouteComponent(
  () => import("../pages/sources/SourcesPage"),
  "SourcesPage",
);
const MemoryPage = lazyRouteComponent(
  () => import("../pages/memory/MemoryPage"),
  "MemoryPage",
);
const UnderConstructionPage = lazyRouteComponent(
  () => import("../pages/under-construction/UnderConstructionPage"),
  "UnderConstructionPage",
);
const AiProvidersPage = lazyRouteComponent(
  () => import("../pages/ai-providers/AiProvidersPage"),
  "AiProvidersPage",
);
const AiCapabilitiesPage = lazyRouteComponent(
  () => import("../pages/ai-capabilities/AiCapabilitiesPage"),
  "AiCapabilitiesPage",
);

function ListPending() {
  return <AppSkeleton label="Loading" layout="list" />;
}

function ColumnsPending() {
  return <AppSkeleton label="Loading" layout="columns" />;
}

function CardsPending() {
  return <AppSkeleton label="Loading" layout="cards" />;
}

function CatalogView() {
  const { catalog, onManualOpen, onOpenSettings } = useWorkspaceContext();
  return (
    <CatalogPage
      catalog={catalog}
      onManualOpen={onManualOpen}
      onOpenSettings={() => onOpenSettings("general.appearance")}
    />
  );
}

function SourcesView() {
  const { catalog, onManualOpen, onOpenSettings } = useWorkspaceContext();
  return (
    <SourcesPage
      appShortcuts={catalog.appShortcuts}
      assetMountStatuses={catalog.assetMountStatuses}
      assets={catalog.assets}
      expandedAssetIds={catalog.expandedIds}
      onAssetReveal={(path) => void catalog.revealPath(path)}
      onApplyAssetUpdate={catalog.applyAssetUpdate}
      onCatalogRefresh={catalog.refreshOverview}
      onManualOpen={onManualOpen}
      onOpenSettings={() => onOpenSettings("workspace.menu")}
      onRefreshMountStatus={catalog.refreshMountStatus}
      onRemoveAsset={catalog.removeAsset}
      onSetSourceMountProfile={catalog.setMountProfiles}
      onToggleAsset={catalog.toggleAsset}
      onToggleMount={catalog.toggleMountProfile}
      profiles={catalog.profiles}
      refreshingMountStatus={catalog.refreshingMountStatus}
    />
  );
}

function SkillGroupsView() {
  const { catalog, onManualOpen, onOpenSettings } = useWorkspaceContext();
  return (
    <SkillGroupsPage
      appShortcuts={catalog.appShortcuts}
      assetMountStatuses={catalog.assetMountStatuses}
      assets={catalog.assets}
      expandedAssetIds={catalog.expandedIds}
      onManualOpen={onManualOpen}
      onOpenSettings={() => onOpenSettings("general.storage")}
      onApplyGroupExclusiveMount={catalog.applyGroupExclusiveMount}
      onPreviewGroupExclusiveMount={catalog.previewGroupExclusiveMount}
      onRefreshMountStatus={catalog.refreshMountStatus}
      onRevealPath={(path) => void catalog.revealPath(path)}
      onSetGroupMountProfile={catalog.setGroupMountProfile}
      onSetSkillMountProfiles={catalog.setMountProfiles}
      onToggleAsset={catalog.toggleAsset}
      onToggleMount={catalog.toggleMountProfile}
      profiles={catalog.profiles}
      refreshingMountStatus={catalog.refreshingMountStatus}
      sources={catalog.sources}
    />
  );
}

function SkillMountsView() {
  const { catalog, onManualOpen, onOpenSettings } = useWorkspaceContext();
  return (
    <SkillMountsPage
      appShortcuts={catalog.appShortcuts}
      assetMountStatuses={catalog.assetMountStatuses}
      assets={catalog.assets}
      onCatalogRefresh={catalog.refreshOverview}
      onManualOpen={onManualOpen}
      onOpenSettings={() => onOpenSettings("general.storage")}
      onRefreshMountStatus={catalog.refreshMountStatus}
      onRefreshProfiles={catalog.refreshProfiles}
      onRevealPath={(path) => void catalog.revealPath(path)}
      onSaveAppShortcuts={catalog.saveAppShortcuts}
      onSetSkillMountProfiles={catalog.setMountProfiles}
      onToggleMount={catalog.toggleMountProfile}
      profiles={catalog.profiles}
      refreshingMountStatus={catalog.refreshingMountStatus}
      sources={catalog.sources}
    />
  );
}

function ConversationsSessionsView() {
  const {
    activeSubNavId,
    catalog,
    conversationNavigationTarget,
    navigateToWorkspaceRoute,
    onManualOpen,
    onOpenSettings,
    setConversationNavigationTarget,
  } = useWorkspaceContext();
  return (
    <ConversationsPage
      activeSubNavId={activeSubNavId}
      appShortcuts={catalog.appShortcuts}
      onManualOpen={onManualOpen}
      navigationTarget={
        conversationNavigationTarget?.recordKind === "session"
          ? conversationNavigationTarget
          : null
      }
      onNavigationTargetConsumed={(nonce) =>
        setConversationNavigationTarget((current) =>
          current?.nonce === nonce ? null : current,
        )
      }
      onOpenSettings={onOpenSettings}
      onOpenSkillInvocations={() =>
        navigateToWorkspaceRoute({
          headerTabId: "conversations",
          subNavId: "skill-invocations",
        })
      }
      onReturnToMemory={(subNavId) =>
        navigateToWorkspaceRoute({ headerTabId: "memory", subNavId })
      }
      onReturnToSkillInvocations={(target) => {
        useConversationUiStore
          .getState()
          .setSelectedSkillInvocationTarget(target);
        navigateToWorkspaceRoute({
          headerTabId: "conversations",
          subNavId: "skill-invocations",
        });
      }}
      recordKind="session"
    />
  );
}

function ConversationsWebRecordsView() {
  const {
    activeSubNavId,
    catalog,
    conversationNavigationTarget,
    navigateToWorkspaceRoute,
    onManualOpen,
    onOpenSettings,
    setConversationNavigationTarget,
  } = useWorkspaceContext();
  return (
    <ConversationsPage
      activeSubNavId={activeSubNavId}
      appShortcuts={catalog.appShortcuts}
      onManualOpen={onManualOpen}
      navigationTarget={
        conversationNavigationTarget?.recordKind === "web"
          ? conversationNavigationTarget
          : null
      }
      onNavigationTargetConsumed={(nonce) =>
        setConversationNavigationTarget((current) =>
          current?.nonce === nonce ? null : current,
        )
      }
      onOpenSettings={onOpenSettings}
      onReturnToMemory={(subNavId) =>
        navigateToWorkspaceRoute({ headerTabId: "memory", subNavId })
      }
      recordKind="web"
    />
  );
}

function ConversationsUsageView() {
  const { catalog, navigateToWorkspaceRoute } = useWorkspaceContext();
  return (
    <UsageDashboardPage
      appShortcuts={catalog.appShortcuts}
      onBack={() =>
        navigateToWorkspaceRoute({
          headerTabId: "conversations",
          subNavId: "sessions",
        })
      }
    />
  );
}

function ConversationsSkillInvocationsView() {
  const {
    catalog,
    navigateToWorkspaceRoute,
    onManualOpen,
    setConversationNavigationTarget,
  } = useWorkspaceContext();
  return (
    <SkillInvocationsPage
      appShortcuts={catalog.appShortcuts}
      onJumpToTurn={({ origin, sessionId, turnId }) => {
        setConversationNavigationTarget(() =>
          createConversationNavigationTarget({
            recordKind: "session",
            returnOrigin: {
              kind: "skill-invocations",
              skillId: origin.skillId ?? null,
              rawPathKey: origin.rawPathKey ?? null,
            },
            sessionId,
            turnId,
          }),
        );
        navigateToWorkspaceRoute({
          headerTabId: "conversations",
          subNavId: "sessions",
        });
      }}
      onManualOpen={onManualOpen}
    />
  );
}

function PromptsOverviewView() {
  const { onManualOpen } = useWorkspaceContext();
  return <PromptOverviewPage onManualOpen={onManualOpen} />;
}

function MemoryRecentView() {
  const { handleMemoryNavigation } = useWorkspaceContext();
  return (
    <MemoryPage activeSubNavId="recent" onNavigate={handleMemoryNavigation} />
  );
}

function MemoryRecallView() {
  const { handleMemoryNavigation } = useWorkspaceContext();
  return (
    <MemoryPage activeSubNavId="recall" onNavigate={handleMemoryNavigation} />
  );
}

function AiProvidersView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute } = useWorkspaceContext();
  return (
    <AiProvidersPage
      activeSubNavId={subNavId}
      onNavigateSubNav={(nextSubNavId) =>
        navigateToWorkspaceRoute({
          headerTabId: "ai-providers",
          subNavId: nextSubNavId,
        })
      }
    />
  );
}

function AiCapabilitiesView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute } = useWorkspaceContext();
  return (
    <AiCapabilitiesPage
      activeSubNavId={subNavId}
      onNavigateSubNav={(nextSubNavId) =>
        navigateToWorkspaceRoute({
          headerTabId: "ai-capabilities",
          subNavId: nextSubNavId,
        })
      }
      onOpenAiProviders={({ tab, instanceId }) => {
        useAppUiStore.getState().requestAiProvidersTab(tab, {
          instanceId: instanceId ?? null,
        });
        navigateToWorkspaceRoute({
          headerTabId: "ai-providers",
          subNavId: tab,
        });
      }}
    />
  );
}

function UnderConstructionView() {
  const { onManualOpen } = useWorkspaceContext();
  return <UnderConstructionPage onManualOpen={onManualOpen} />;
}

/**
 * Hover 预加载的数据预热：直接 `void prefetchQuery(...)`，绝不 `await` 阻塞路由切换。
 * 只预热首屏可见的首批查询，缓存新鲜时 prefetch 自身即零请求。
 */
function prefetchConversationBrowser(
  context: AppRouterContext,
  recordKind: "session" | "web",
): void {
  const { queryClient } = context;
  if (!queryClient) return;
  const { selectedWebSourceId, query } =
    useConversationUiStore.getState().slices[recordKind];
  const sourceId = recordKind === "web" ? selectedWebSourceId : null;
  void queryClient.prefetchQuery(conversationAdaptersQueryOptions(recordKind));
  void queryClient.prefetchInfiniteQuery(
    conversationSessionsInfiniteQueryOptions(recordKind, query, sourceId),
  );
  if (recordKind === "web") {
    void queryClient.prefetchQuery(webAccountsQueryOptions());
  }
}

function prefetchSkillInvocations(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(
    conversationSkillInvocationOverviewQueryOptions("", "all"),
  );
  void queryClient.prefetchQuery(skillLocalPathRemappingsQueryOptions());
}

function prefetchUsageDashboard(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  const { endDate, selectedInstance, selectedProject, startDate, timeRange } =
    useUsageUiStore.getState();
  void queryClient.prefetchQuery(
    usageDashboardQueryOptions({
      timeRange,
      startDate,
      endDate,
      sourceId: selectedInstance === "all" ? undefined : selectedInstance,
      projectPath: selectedProject === "all" ? undefined : selectedProject,
      timezoneOffsetMinutes: -new Date().getTimezoneOffset(),
    }),
  );
}

function prefetchMemoryRecent(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  const params = buildRecentQueryParams(useMemoryUiStore.getState().timeRange);
  void queryClient.prefetchQuery(memoryRecentSnapshotQueryOptions(params));
}

export const rootRoute = createRootRouteWithContext<AppRouterContext>()({
  component: () => (
    <>
      <Outlet />
      <TaskNotificationBubble />
    </>
  ),
});

export const indexRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  component: () => <Navigate to="/skills/overview" />,
});

export const skillsOverviewRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/overview",
  component: CatalogView,
  pendingComponent: ListPending,
});

export const skillsSourcesRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/sources",
  component: SourcesView,
  pendingComponent: ListPending,
});

export const skillsGroupsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/groups",
  component: SkillGroupsView,
  pendingComponent: ColumnsPending,
});

export const skillsMountsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/mounts",
  component: SkillMountsView,
  pendingComponent: ColumnsPending,
});

export const conversationsSessionsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/conversations/sessions",
  component: ConversationsSessionsView,
  loader: ({ context }) => prefetchConversationBrowser(context, "session"),
  pendingComponent: ColumnsPending,
});

export const conversationsWebRecordsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/conversations/web-records",
  component: ConversationsWebRecordsView,
  loader: ({ context }) => prefetchConversationBrowser(context, "web"),
  pendingComponent: ColumnsPending,
});

export const conversationsUsageRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/conversations/usage",
  component: ConversationsUsageView,
  loader: ({ context }) => prefetchUsageDashboard(context),
  pendingComponent: CardsPending,
});

export const conversationsSkillInvocationsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/conversations/skill-invocations",
  component: ConversationsSkillInvocationsView,
  loader: ({ context }) => prefetchSkillInvocations(context),
  pendingComponent: ColumnsPending,
});

export const promptsOverviewRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/prompts/overview",
  component: PromptsOverviewView,
  pendingComponent: CardsPending,
});

export const memoryRecentRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/memory/recent",
  component: MemoryRecentView,
  loader: ({ context }) => prefetchMemoryRecent(context),
  pendingComponent: ColumnsPending,
});

export const memoryRecallRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/memory/recall",
  component: MemoryRecallView,
  pendingComponent: ColumnsPending,
});

export const aiProvidersAcpRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/acp",
  component: () => <AiProvidersView subNavId="acp" />,
  pendingComponent: ColumnsPending,
});

export const aiProvidersApiRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/api",
  component: () => <AiProvidersView subNavId="api" />,
  pendingComponent: CardsPending,
});

export const aiProvidersAccountsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/accounts",
  component: () => <AiProvidersView subNavId="accounts" />,
  pendingComponent: CardsPending,
});

export const aiCapabilitiesBindingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/bindings",
  component: () => <AiCapabilitiesView subNavId="bindings" />,
  pendingComponent: CardsPending,
});

export const aiCapabilitiesChatRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/chat",
  component: () => <AiCapabilitiesView subNavId="chat" />,
  pendingComponent: ColumnsPending,
});

export const aiCapabilitiesTeamRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/team",
  component: () => <AiCapabilitiesView subNavId="team" />,
  pendingComponent: ColumnsPending,
});

// 历史 URL 重定向兜底（兼容旧书签与深链）
export const legacyAgentWorkspaceRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/agent/workspace",
  component: () => <Navigate to="/ai-capabilities/chat" />,
});

export const legacyRuntimeInstalledRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/installed",
  component: () => <Navigate to="/ai-providers/acp" />,
});

export const legacyRuntimeMarketRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/market",
  component: () => <Navigate to="/ai-providers/acp" />,
});

export const legacyRuntimeBindingsRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/bindings",
  component: () => <Navigate to="/ai-capabilities/bindings" />,
});

export const legacyAccountsAgentRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/accounts/agent",
  component: () => <Navigate to="/ai-providers/accounts" />,
});

export const legacyAccountsWebRedirect = createRoute({
  getParentRoute: () => rootRoute,
  path: "/accounts/web",
  component: () => <Navigate to="/conversations/web-records" />,
});

export const underConstructionRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/under-construction",
  component: UnderConstructionView,
  pendingComponent: ListPending,
});

export const wildcardRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "*",
  component: () => <Navigate to="/under-construction" />,
});

export const routeTree = rootRoute.addChildren([
  indexRoute,
  skillsOverviewRoute,
  skillsSourcesRoute,
  skillsGroupsRoute,
  skillsMountsRoute,
  conversationsSessionsRoute,
  conversationsSkillInvocationsRoute,
  conversationsWebRecordsRoute,
  conversationsUsageRoute,
  promptsOverviewRoute,
  memoryRecentRoute,
  memoryRecallRoute,
  aiProvidersAcpRoute,
  aiProvidersApiRoute,
  aiProvidersAccountsRoute,
  aiCapabilitiesBindingsRoute,
  aiCapabilitiesChatRoute,
  aiCapabilitiesTeamRoute,
  legacyAgentWorkspaceRedirect,
  legacyRuntimeInstalledRedirect,
  legacyRuntimeMarketRedirect,
  legacyRuntimeBindingsRedirect,
  legacyAccountsAgentRedirect,
  legacyAccountsWebRedirect,
  underConstructionRoute,
  wildcardRoute,
]);
