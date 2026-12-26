import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  lazyRouteComponent,
  Navigate,
  Outlet,
} from "@tanstack/react-router";
import { webAccountsQueryOptions } from "../app/query/accountQueries";
import {
  groupsQueryOptions,
  skillAssetsQueryOptions,
  skillInvocationStatsQueryOptions,
  skillLocalPathRemappingsQueryOptions,
  skillSourcesQueryOptions,
} from "../app/query/catalogQueries";
import {
  conversationAdaptersQueryOptions,
  conversationSessionsInfiniteQueryOptions,
  conversationSkillInvocationOverviewQueryOptions,
} from "../app/query/conversationQueries";
import {
  memoryRecallSessionQueryOptions,
  memoryRecentSnapshotQueryOptions,
} from "../app/query/memoryQueries";
import {
  accountUsageSourcesQueryOptions,
  acpMarketCatalogQueryOptions,
  providerInstancesQueryOptions,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../app/query/providerQueries";
import { usageDashboardQueryOptions } from "../app/query/usageQueries";
import { aiBusinessBindingsQueryOptions } from "../components/runtime/bindings/useAiBusinessBindings";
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
  const { handleMemoryNavigation, onManualOpen } = useWorkspaceContext();
  return (
    <MemoryPage
      activeSubNavId="recent"
      onManualOpen={onManualOpen}
      onNavigate={handleMemoryNavigation}
    />
  );
}

function MemoryRecallView() {
  const { handleMemoryNavigation, onManualOpen } = useWorkspaceContext();
  return (
    <MemoryPage
      activeSubNavId="recall"
      onManualOpen={onManualOpen}
      onNavigate={handleMemoryNavigation}
    />
  );
}

function AiProvidersView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute, onManualOpen } = useWorkspaceContext();
  return (
    <AiProvidersPage
      activeSubNavId={subNavId}
      onManualOpen={onManualOpen}
      onNavigateSubNav={(nextSubNavId) =>
        navigateToWorkspaceRoute({
          headerTabId: "ai-providers",
          subNavId: nextSubNavId,
        })
      }
    />
  );
}

function AiProvidersAcpView() {
  return <AiProvidersView subNavId="acp" />;
}

function AiProvidersApiView() {
  return <AiProvidersView subNavId="api" />;
}

function AiProvidersAccountsView() {
  return <AiProvidersView subNavId="accounts" />;
}

function AiCapabilitiesView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute, onManualOpen } = useWorkspaceContext();
  return (
    <AiCapabilitiesPage
      activeSubNavId={subNavId}
      onManualOpen={onManualOpen}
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

function AiCapabilitiesBindingsView() {
  return <AiCapabilitiesView subNavId="bindings" />;
}

function AiCapabilitiesChatView() {
  return <AiCapabilitiesView subNavId="chat" />;
}

function AiCapabilitiesTeamView() {
  return <AiCapabilitiesView subNavId="team" />;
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
  const { selectedModelTagIds, selectedSkillIds, selectedWebSourceId, query } =
    useConversationUiStore.getState().slices[recordKind];
  const sourceId = recordKind === "web" ? selectedWebSourceId : null;
  void queryClient.prefetchQuery(conversationAdaptersQueryOptions(recordKind));
  void queryClient.prefetchInfiniteQuery(
    conversationSessionsInfiniteQueryOptions(
      recordKind,
      query,
      sourceId,
      selectedModelTagIds,
      undefined,
      selectedSkillIds,
    ),
  );
  if (recordKind === "web") {
    void queryClient.prefetchQuery(webAccountsQueryOptions());
  }
}

function prefetchSkillInvocations(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  const { skillInvocationsFilter, skillInvocationsQuery } =
    useConversationUiStore.getState();
  void queryClient.prefetchQuery(
    conversationSkillInvocationOverviewQueryOptions(
      skillInvocationsQuery,
      skillInvocationsFilter,
    ),
  );
  void queryClient.prefetchQuery(skillLocalPathRemappingsQueryOptions());
}

function prefetchSkillsOverview(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(skillInvocationStatsQueryOptions());
}

function prefetchSkillsSources(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(skillSourcesQueryOptions());
  void queryClient.prefetchQuery(skillAssetsQueryOptions());
}

function prefetchSkillGroups(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(groupsQueryOptions());
}

function prefetchAiProvidersAcp(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(acpMarketCatalogQueryOptions());
  void queryClient.prefetchQuery(providerStatusesQueryOptions());
  void queryClient.prefetchQuery(providerInstancesQueryOptions());
  void queryClient.prefetchQuery(providerRuntimesQueryOptions());
}

function prefetchAiProvidersAccountsOrApi(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(providerStatusesQueryOptions());
  void queryClient.prefetchQuery(providerInstancesQueryOptions());
  void queryClient.prefetchQuery(providerRuntimesQueryOptions());
  void queryClient.prefetchQuery(accountUsageSourcesQueryOptions());
}

function prefetchAiCapabilitiesBindings(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  void queryClient.prefetchQuery(aiBusinessBindingsQueryOptions());
  void queryClient.prefetchQuery(providerInstancesQueryOptions());
}

function prefetchMemoryRecall(context: AppRouterContext): void {
  const { queryClient } = context;
  if (!queryClient) return;
  const sessionId = useMemoryUiStore.getState().recallSessionId;
  if (sessionId) {
    void queryClient.prefetchQuery(memoryRecallSessionQueryOptions(sessionId));
  }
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
  loader: ({ context }) => prefetchSkillsOverview(context),
  pendingComponent: ListPending,
});

export const skillsSourcesRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/sources",
  component: SourcesView,
  loader: ({ context }) => prefetchSkillsSources(context),
  pendingComponent: ListPending,
});

export const skillsGroupsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/groups",
  component: SkillGroupsView,
  loader: ({ context }) => prefetchSkillGroups(context),
  pendingComponent: ColumnsPending,
});

export const skillsMountsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/skills/mounts",
  component: SkillMountsView,
  loader: ({ context }) => prefetchSkillGroups(context),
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
  loader: ({ context }) => prefetchMemoryRecall(context),
  pendingComponent: ColumnsPending,
});

export const aiProvidersAcpRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/acp",
  component: AiProvidersAcpView,
  loader: ({ context }) => prefetchAiProvidersAcp(context),
  pendingComponent: ColumnsPending,
});

export const aiProvidersApiRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/api",
  component: AiProvidersApiView,
  loader: ({ context }) => prefetchAiProvidersAccountsOrApi(context),
  pendingComponent: CardsPending,
});

export const aiProvidersAccountsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-providers/accounts",
  component: AiProvidersAccountsView,
  loader: ({ context }) => prefetchAiProvidersAccountsOrApi(context),
  pendingComponent: CardsPending,
});

export const aiCapabilitiesBindingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/bindings",
  component: AiCapabilitiesBindingsView,
  loader: ({ context }) => prefetchAiCapabilitiesBindings(context),
  pendingComponent: CardsPending,
});

export const aiCapabilitiesChatRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/chat",
  component: AiCapabilitiesChatView,
  pendingComponent: ColumnsPending,
});

export const aiCapabilitiesTeamRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/ai-capabilities/team",
  component: AiCapabilitiesTeamView,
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
