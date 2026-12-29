import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { RouterProvider } from "@tanstack/react-router";
import { useQueryClient } from "@tanstack/react-query";
import { AppUpdateDialog } from "../app/updates/AppUpdateDialog";
import { useSkillBackup } from "../app/backgroundTasks/SkillBackupProvider";
import { AppSkeleton } from "../components/foundation/skeleton";
import { useCatalogController } from "../hooks/catalog/useCatalogController";
import { useI18n } from "../i18n/I18nProvider";
import { AppLayout } from "../layouts/app/AppLayout";
import { notify } from "../store/notifications/notificationStore";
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
  fromMemoryNavigationTarget,
  useTurnJumpStore,
  type TurnJumpRequest,
} from "../app/turnJump";
import { conversationSubNavId } from "./navigationTargets";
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
  const router = useMemo(
    () =>
      createAppRouter(initialPath, {
        queryClient,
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
          notify.show({
            tone: "error",
            messageKey: "backup.notification.failed",
            messageParams: { message: errorMessage(error) },
          });
        }
      }
    })();
  }, [skillBackupTask?.id, skillBackupTask?.status]);

  const activeSubNavItem = catalog.navigationModel.subNavItems[
    catalog.navigationModel.activeHeaderTabId
  ]?.find((item) => item.id === activeSubNavId);
  const activeRouteKey =
    activeSubNavItem?.routeKey ??
    `${catalog.navigationModel.activeHeaderTabId}.${activeSubNavId}`;

  function navigateToWorkspaceRoute(
    target: {
      headerTabId: string;
      subNavId?: string;
    },
    options?: { preserveTurnJump?: boolean },
  ) {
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
    if (!options?.preserveTurnJump) {
      const pendingTx = useTurnJumpStore.getState().activeTx;
      const targetsSameConversationRoute =
        pendingTx &&
        (pendingTx.status === "pending" ||
          pendingTx.status === "loading_session") &&
        target.headerTabId === "conversations" &&
        nextSubNavId === conversationSubNavId(pendingTx.request.recordKind);
      if (!targetsSameConversationRoute) {
        useTurnJumpStore.getState().cancelJump();
      }
    }
    void router.navigate({ to: targetPath });
    setActiveSubNavId(nextSubNavId);
    manualReturnScrollYRef.current = null;
    setManualRouteKey(null);
    persistNavigationModel(nextModel);
  }

  function jumpToTurn(request: TurnJumpRequest) {
    useTurnJumpStore.getState().requestJump(request);
    navigateToWorkspaceRoute(
      {
        headerTabId: "conversations",
        subNavId: conversationSubNavId(request.recordKind),
      },
      { preserveTurnJump: true },
    );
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
    jumpToTurn(fromMemoryNavigationTarget(memoryTarget, originSubNavId));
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

  function focusSkillInCatalog(skillId: string) {
    catalog.setQuery("");
    catalog.focusAsset(skillId);
    useConversationUiStore.getState().clearCrossPageReturnOrigins();
    navigateToWorkspaceRoute({ headerTabId: "skills", subNavId: "overview" });
  }

  function openSkillInvocations(skillId: string) {
    useConversationUiStore
      .getState()
      .setSelectedSkillInvocationTarget({ skillId, rawPathKey: null });
    useConversationUiStore.getState().clearCrossPageReturnOrigins();
    navigateToWorkspaceRoute({
      headerTabId: "conversations",
      subNavId: "skill-invocations",
    });
  }

  const workspaceContextValue: WorkspaceContextValue = {
    activeSubNavId,
    catalog,
    focusSkillInCatalog,
    jumpToTurn,
    openSkillInvocations,
    handleMemoryNavigation,
    navigateToWorkspaceRoute,
    onManualOpen: openCurrentManual,
    onOpenSettings: (panel?: SettingsPanelId) =>
      openSettings(panel ?? "general.appearance"),
  };

  return (
    <>
      <AppLayout
        activeSubNavId={activeSubNavId}
        appShortcuts={catalog.appShortcuts}
        navigationModel={catalog.navigationModel}
        onAppShortcutsChange={(shortcuts) =>
          void catalog.saveAppShortcuts(shortcuts)
        }
        onHeaderTabSelect={handleHeaderTabSelect}
        onHeaderTabPrefetch={handleHeaderTabPrefetch}
        onNavigationModelChange={(navigationModel) =>
          void catalog.saveNavigationModel(navigationModel)
        }
        onSkillBackupLibraryChange={() => catalog.refreshOverview()}
        onSubNavSelect={handleSubNavSelect}
        onSubNavPrefetch={handleSubNavPrefetch}
        onTasksOpen={() => setTaskCenterOpen(true)}
      >
        <div className="contents">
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
