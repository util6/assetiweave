import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  lazyRouteComponent,
  Navigate,
  Outlet,
} from "@tanstack/react-router";
import { webAccountsQueryOptions } from "../app/query/accountQueries";
import type { QueryScope } from "../app/query/catalogQueries";
import {
  conversationAdaptersQueryOptions,
  conversationSessionsQueryOptions,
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

/** 路由上下文：注入 QueryClient 与当前租户作用域，供 hover 预加载预热目标页数据。 */
export interface AppRouterContext {
  queryClient?: QueryClient;
  getQueryScope?: () => QueryScope | null;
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
const AgentWorkspacePage = lazyRouteComponent(
  () => import("../pages/agent-workspace/AgentWorkspacePage"),
  "AgentWorkspacePage",
);
const RuntimeManagementPage = lazyRouteComponent(
  () => import("../pages/runtime/RuntimeManagementPage"),
  "RuntimeManagementPage",
);
const AccountsPage = lazyRouteComponent(
  () => import("../pages/accounts/AccountsPage"),
  "AccountsPage",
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
      onReturnToMemory={(subNavId) =>
        navigateToWorkspaceRoute({ headerTabId: "memory", subNavId })
      }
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
      onOpenAccountsWebTab={() => {
        useAppUiStore.getState().requestAccountsTab("web");
        navigateToWorkspaceRoute({
          headerTabId: "accounts",
          subNavId: "web",
        });
      }}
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

function AgentWorkspaceView() {
  return <AgentWorkspacePage />;
}

function RuntimeManagementView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute } = useWorkspaceContext();
  return (
    <RuntimeManagementPage
      activeSubNavId={subNavId}
      onNavigateSubNav={(nextSubNavId) =>
        navigateToWorkspaceRoute({
          headerTabId: "runtime",
          subNavId: nextSubNavId,
        })
      }
      onOpenAccounts={(target) => {
        useAppUiStore.getState().requestAccountsTab("agent", target);
        navigateToWorkspaceRoute({
          headerTabId: "accounts",
          subNavId: "agent",
        });
      }}
    />
  );
}

function AccountsView({ subNavId }: { subNavId: string }) {
  const { navigateToWorkspaceRoute } = useWorkspaceContext();
  return (
    <AccountsPage
      activeSubNavId={subNavId}
      onNavigateSubNav={(nextSubNavId) =>
        navigateToWorkspaceRoute({
          headerTabId: "accounts",
          subNavId: nextSubNavId,
        })
      }
      onOpenEngineLedger={() => {
        useAppUiStore.getState().requestRuntimeTab("installed");
        navigateToWorkspaceRoute({
          headerTabId: "runtime",
          subNavId: "installed",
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
  const { queryClient, getQueryScope } = context;
  if (!queryClient) return;
  const scope = getQueryScope?.();
  if (!scope) return;
  const { selectedWebSourceId, query } =
    useConversationUiStore.getState().slices[recordKind];
  const sourceId = recordKind === "web" ? selectedWebSourceId : null;
  void queryClient.prefetchQuery(
    conversationAdaptersQueryOptions(scope, recordKind),
  );
  void queryClient.prefetchQuery(
    conversationSessionsQueryOptions(scope, recordKind, query, sourceId),
  );
  if (recordKind === "web") {
    void queryClient.prefetchQuery(webAccountsQueryOptions(scope));
  }
}

function prefetchUsageDashboard(context: AppRouterContext): void {
  const { queryClient, getQueryScope } = context;
  if (!queryClient) return;
  const scope = getQueryScope?.();
  if (!scope) return;
  const { endDate, selectedInstance, selectedProject, startDate, timeRange } =
    useUsageUiStore.getState();
  void queryClient.prefetchQuery(
    usageDashboardQueryOptions(scope, {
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
  const { queryClient, getQueryScope } = context;
  if (!queryClient) return;
  const scope = getQueryScope?.();
  if (!scope) return;
  const params = buildRecentQueryParams(useMemoryUiStore.getState().timeRange);
  void queryClient.prefetchQuery(
    memoryRecentSnapshotQueryOptions(scope, params),
  );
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

export const agentWorkspaceRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/agent/workspace",
  component: AgentWorkspaceView,
  pendingComponent: ColumnsPending,
});

export const runtimeInstalledRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/installed",
  component: () => <RuntimeManagementView subNavId="installed" />,
  pendingComponent: ColumnsPending,
});

export const runtimeMarketRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/market",
  component: () => <RuntimeManagementView subNavId="market" />,
  pendingComponent: ColumnsPending,
});

export const runtimeBindingsRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/runtime/bindings",
  component: () => <RuntimeManagementView subNavId="bindings" />,
  pendingComponent: ColumnsPending,
});

export const accountsAgentRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/accounts/agent",
  component: () => <AccountsView subNavId="agent" />,
  pendingComponent: ColumnsPending,
});

export const accountsWebRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/accounts/web",
  component: () => <AccountsView subNavId="web" />,
  pendingComponent: ColumnsPending,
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
  conversationsWebRecordsRoute,
  conversationsUsageRoute,
  promptsOverviewRoute,
  memoryRecentRoute,
  memoryRecallRoute,
  agentWorkspaceRoute,
  runtimeInstalledRoute,
  runtimeMarketRoute,
  runtimeBindingsRoute,
  accountsAgentRoute,
  accountsWebRoute,
  underConstructionRoute,
  wildcardRoute,
]);
