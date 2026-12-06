import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { RouterProvider } from "@tanstack/react-router";
import { useQueryClient } from "@tanstack/react-query";
import { AppUpdateDialog } from "../app/updates/AppUpdateDialog";
import { useSkillBackup } from "../app/backgroundTasks/SkillBackupProvider";
import { useQueryScope } from "../app/query/QueryScopeProvider";
import { AppSkeleton } from "../components/foundation/skeleton";
import { useCatalogController } from "../hooks/catalog/useCatalogController";
import { useI18n } from "../i18n/I18nProvider";
import { AppLayout } from "../layouts/app/AppLayout";
import { createAppRouter } from "./createAppRouter";
import { navigationPath } from "./navigationPath";
import {
  WorkspaceContext,
  type WorkspaceContextValue,
} from "./WorkspaceContext";
import type { HeaderTabItem, NavigationModel } from "./types";
import type { SettingsPanelId } from "../store/settings/settingsSchema";
import type { MemoryNavigationTarget } from "../types/memory";
import {
  conversationSubNavId,
  createConversationNavigationTarget,
  type ConversationNavigationTarget,
} from "./navigationTargets";
import { useAppUiStore } from "../store/ui/appUiStore";
import {
  useConversationUiStore,
  type MemoryOriginSubNavId,
} from "../store/ui/conversationUiStore";

const LogViewerModal = lazy(() =>
  import("../components/logs/LogViewerModal").then((module) => ({
    default: module.LogViewerModal,
  })),
);

const ManualPage = lazy(() =>
  import("../manuals/ManualPage").then((module) => ({
    default: module.ManualPage,
  })),
);

export function AppRouter() {
  const { t } = useI18n();
  const { task: skillBackupTask } = useSkillBackup();
  const catalog = useCatalogController();
  const handledSkillBackupTaskId = useRef<string | null>(null);
  const runningSkillBackupTaskIds = useRef(new Set<string>());
  const [activeSubNavId, setActiveSubNavId] = useState(
    catalog.navigationModel.activeSubNavId,
  );
  const [manualRouteKey, setManualRouteKey] = useState<string | null>(null);
  const manualReturnScrollYRef = useRef<number | null>(null);
  const [conversationNavigationTarget, setConversationNavigationTarget] =
    useState<ConversationNavigationTarget | null>(null);
  const logViewerOpen = useAppUiStore((state) => state.logViewerOpen);
  const setLogViewerOpen = useAppUiStore((state) => state.setLogViewerOpen);
  const setTaskCenterOpen = useAppUiStore((state) => state.setTaskCenterOpen);
  const openSettings = useAppUiStore((state) => state.openSettings);

  const initialPath = useMemo(
    () =>
      navigationPath(
        catalog.navigationModel,
        catalog.navigationModel.activeSubNavId,
      ),
    [],
  );
  const queryClient = useQueryClient();
  const queryScope = useQueryScope();
  // 用 ref 保持最新作用域：router 只创建一次，但 loader 预热必须拿到当前租户。
  const queryScopeRef = useRef(queryScope);
  queryScopeRef.current = queryScope;
  const router = useMemo(
    () =>
      createAppRouter(initialPath, {
        queryClient,
        getQueryScope: () => queryScopeRef.current,
      }),
    [initialPath, queryClient],
  );

  useEffect(() => {
    setActiveSubNavId(catalog.navigationModel.activeSubNavId);
    manualReturnScrollYRef.current = null;
    setManualRouteKey(null);
    const targetPath = navigationPath(
      catalog.navigationModel,
      catalog.navigationModel.activeSubNavId,
    );
    if (router.state.location.pathname !== targetPath) {
      void router.navigate({ to: targetPath });
    }
  }, [
    catalog.navigationModel.activeHeaderTabId,
    catalog.navigationModel.activeSubNavId,
    router,
  ]);

  useEffect(() => {
    if (!skillBackupTask) {
      return;
    }
    if (skillBackupTask.status === "running") {
      runningSkillBackupTaskIds.current.add(skillBackupTask.id);
      return;
    }
    if (
      !runningSkillBackupTaskIds.current.has(skillBackupTask.id) ||
      handledSkillBackupTaskId.current === skillBackupTask.id
    ) {
      return;
    }

    handledSkillBackupTaskId.current = skillBackupTask.id;
    runningSkillBackupTaskIds.current.delete(skillBackupTask.id);
    void (async () => {
      try {
        await catalog.refreshOverview();
      } catch (error) {
        if (skillBackupTask.status === "completed") {
          catalog.showNotification({
            tone: "error",
            messageKey: "backup.notification.failed",
            messageParams: { message: errorMessage(error) },
          });
          return;
        }
      }

      if (skillBackupTask.status === "failed") {
        catalog.showNotification({
          tone: "error",
          messageKey: "backup.notification.failed",
          messageParams: {
            message:
              skillBackupTask.error?.message ??
              skillBackupTask.errors[0]?.error.message ??
              "Unknown error",
          },
        });
        return;
      }

      catalog.showNotification({
        tone: "success",
        messageKey: "backup.notification.batchCompleted",
        messageParams: { count: skillBackupTask.completed_count },
      });
    })();
  }, [skillBackupTask?.id, skillBackupTask?.status]);

  const activeSubNavItem = catalog.navigationModel.subNavItems[
    catalog.navigationModel.activeHeaderTabId
  ]?.find((item) => item.id === activeSubNavId);
  const activeRouteKey =
    activeSubNavItem?.routeKey ??
    `${catalog.navigationModel.activeHeaderTabId}.${activeSubNavId}`;
  const tenantRouteKey = catalog.activeTenant?.id ?? "tenant-loading";

  function navigateToWorkspaceRoute(target: {
    headerTabId: string;
    subNavId?: string;
  }) {
    const nextSubNavId =
      target.subNavId ??
      catalog.navigationModel.subNavItems[target.headerTabId]?.find(
        (item) => item.enabled,
      )?.id ??
      "overview";
    const nextModel: NavigationModel = {
      ...catalog.navigationModel,
      activeHeaderTabId: target.headerTabId,
      activeSubNavId: nextSubNavId,
    };
    const targetPath = navigationPath(nextModel, nextSubNavId);
    void router.navigate({ to: targetPath });
    setActiveSubNavId(nextSubNavId);
    manualReturnScrollYRef.current = null;
    setManualRouteKey(null);
    setConversationNavigationTarget(null);
    persistNavigationModel(nextModel);
  }

  function handleHeaderTabSelect(tab: HeaderTabItem) {
    const nextSubNavId =
      catalog.navigationModel.subNavItems[tab.id]?.find((item) => item.enabled)
        ?.id ?? "overview";
    if (
      tab.id === catalog.navigationModel.activeHeaderTabId &&
      nextSubNavId === activeSubNavId
    ) {
      return;
    }
    useConversationUiStore.getState().clearCrossPageReturnOrigins();
    navigateToWorkspaceRoute({ headerTabId: tab.id, subNavId: nextSubNavId });
  }

  function handleSubNavSelect(id: string) {
    if (id === activeSubNavId) {
      return;
    }
    useConversationUiStore.getState().clearCrossPageReturnOrigins();
    navigateToWorkspaceRoute({
      headerTabId: catalog.navigationModel.activeHeaderTabId,
      subNavId: id,
    });
  }

  function handleMemoryNavigation(memoryTarget: MemoryNavigationTarget) {
    const originSubNavId: MemoryOriginSubNavId =
      activeSubNavId === "recall" ? "recall" : "recent";
    const target = createConversationNavigationTarget({
      blockId:
        memoryTarget.block_id ??
        memoryTarget.turn_id ??
        memoryTarget.session_id,
      turnId: memoryTarget.turn_id ?? undefined,
      recordKind: memoryTarget.record_kind,
      sessionId: memoryTarget.session_id,
      returnOrigin: { kind: "memory", subNavId: originSubNavId },
    });
    const nextSubNavId = conversationSubNavId(target.recordKind);
    const targetPath =
      target.recordKind === "web"
        ? "/conversations/web-records"
        : "/conversations/sessions";
    void router.navigate({ to: targetPath });
    setConversationNavigationTarget(target);
    manualReturnScrollYRef.current = null;
    setManualRouteKey(null);
    setActiveSubNavId(nextSubNavId);
    persistNavigationModel({
      ...catalog.navigationModel,
      activeHeaderTabId: "conversations",
      activeSubNavId: nextSubNavId,
    });
  }

  function openCurrentManual() {
    if (typeof window !== "undefined") {
      manualReturnScrollYRef.current = window.scrollY;
      window.scrollTo?.({ top: 0 });
    }
    setManualRouteKey(activeRouteKey);
  }

  function closeCurrentManual() {
    setManualRouteKey(null);
  }

  useEffect(() => {
    if (manualRouteKey !== null || manualReturnScrollYRef.current === null) {
      return;
    }
    const targetY = manualReturnScrollYRef.current;
    manualReturnScrollYRef.current = null;
    if (typeof window !== "undefined") {
      window.scrollTo?.({ top: targetY });
    }
  }, [manualRouteKey]);

  function handleHeaderTabPrefetch(tab: HeaderTabItem) {
    const nextSubNavId =
      catalog.navigationModel.subNavItems[tab.id]?.find((item) => item.enabled)
        ?.id ?? "overview";
    const path = navigationPath(
      { ...catalog.navigationModel, activeHeaderTabId: tab.id },
      nextSubNavId,
    );
    void router.preloadRoute({ to: path });
  }

  function handleSubNavPrefetch(id: string) {
    const path = navigationPath(catalog.navigationModel, id);
    void router.preloadRoute({ to: path });
  }

  function persistNavigationModel(nextNavigationModel: NavigationModel) {
    if (typeof catalog.deferNavigationModelSave === "function") {
      catalog.deferNavigationModelSave(nextNavigationModel);
      return;
    }
    void catalog.saveNavigationModel(nextNavigationModel);
  }

  const workspaceContextValue: WorkspaceContextValue = {
    activeSubNavId,
    catalog,
    conversationNavigationTarget,
    handleMemoryNavigation,
    navigateToWorkspaceRoute,
    onManualOpen: openCurrentManual,
    onOpenSettings: (panel?: SettingsPanelId) =>
      openSettings(panel ?? "general.appearance"),
    setConversationNavigationTarget,
  };

  return (
    <>
      <AppLayout
        activeSubNavId={activeSubNavId}
        appShortcuts={catalog.appShortcuts}
        navigationModel={catalog.navigationModel}
        notification={catalog.notification}
        onAppShortcutsChange={(shortcuts) =>
          void catalog.saveAppShortcuts(shortcuts)
        }
        onDismissNotification={catalog.dismissNotification}
        onHeaderTabSelect={handleHeaderTabSelect}
        onHeaderTabPrefetch={handleHeaderTabPrefetch}
        onNavigationModelChange={(navigationModel) =>
          void catalog.saveNavigationModel(navigationModel)
        }
        onSkillBackupLibraryChange={() => catalog.refreshOverview()}
        onSubNavSelect={handleSubNavSelect}
        onSubNavPrefetch={handleSubNavPrefetch}
        onTasksOpen={() => setTaskCenterOpen(true)}
        tenantControls={{
          activeTenant: catalog.activeTenant,
          busy: catalog.tenantBusy,
          error: catalog.error,
          loading: catalog.loading,
          onCreateTenant: catalog.createLocalTenant,
          onSwitchTenant: catalog.switchActiveTenant,
          tenants: catalog.tenants,
        }}
      >
        <div className="contents" key={tenantRouteKey}>
          <div className="relative flex min-h-0 flex-1 flex-col">
            <div
              aria-hidden={Boolean(manualRouteKey)}
              className={
                manualRouteKey
                  ? "hidden"
                  : "relative flex min-h-0 flex-1 flex-col"
              }
            >
              <WorkspaceContext.Provider value={workspaceContextValue}>
                <RouterProvider router={router} />
              </WorkspaceContext.Provider>
            </div>
            {manualRouteKey ? (
              <Suspense
                fallback={
                  <AppSkeleton label={t("common.loading")} layout="list" />
                }
              >
                <ManualPage
                  routeKey={manualRouteKey}
                  onBack={closeCurrentManual}
                />
              </Suspense>
            ) : null}
          </div>
        </div>
      </AppLayout>
      {logViewerOpen ? (
        <Suspense fallback={null}>
          <LogViewerModal
            open={logViewerOpen}
            onClose={() => setLogViewerOpen(false)}
          />
        </Suspense>
      ) : null}
      <AppUpdateDialog />
    </>
  );
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
