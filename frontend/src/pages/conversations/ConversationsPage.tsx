import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import {
  AppWindow,
  ArrowLeft,
  ChevronRight,
  Layers3,
  PanelLeftClose,
  PanelLeftOpen,
} from "lucide-react";
import { PageMetrics } from "../../components/common/PageMetrics";
import { PillTabs } from "../../components/common/PillTabs";
import {
  RenderActivityProvider,
  RenderSafeScrollSurface,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
  type VirtualizedCollectionHandle,
} from "../../components/common/rendering";
import {
  parseTurnLocatorFromLegacy,
  resolveTurnJumpTarget,
  useTurnJumpExecutor,
  useTurnJumpStore,
  useTurnPreviewScrollConvergence,
  type ActiveJumpHighlight,
  type TurnJumpTransaction,
} from "../../app/turnJump";
import { notify } from "../../store/notifications/notificationStore";
import {
  conversationCardDomId,
  conversationContentVisibilityKey,
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import { conversationContentTypeCountsForTurns } from "../../components/conversations/conversationContentCardHelpers";
import { useConversationContentVisibility } from "./useConversationContentVisibility";
import {
  buildConversationTurnPresentation,
  collectConversationTurnBlocks,
  ConversationTurn,
} from "../../components/conversations/ConversationTurn";
import { SubagentChipList } from "../../components/conversations/ConversationTurnRail";
import {
  collectSubagentPortals,
  mainConversationTurns,
  parentBreadcrumbFor,
  parentSessionBreadcrumb,
  SUBAGENT_EXECUTION_ORIGIN,
  type ParentSessionBreadcrumb,
  type SubagentDispatchPortal,
  type SubagentDispatchPortalViewModel,
  type SubagentSessionTarget,
} from "../../components/conversations/conversationSubagents";
import {
  DEFAULT_TRANSLATION_SETTINGS,
  useConversationContentController,
} from "../../components/conversations/useConversationContentController";
import { MarkdownContent } from "../../components/conversations/ConversationMarkdown";
import {
  ConversationCardKindIcon,
  useConversationCardKindRegistry,
} from "../../components/conversations/ConversationCardKindRegistry";
import { ConversationDetailToolbar } from "./ConversationDetailToolbar";
import { normalizeAppKind, resolveAppIdentity } from "../../config/appIdentity";
import { useConversationReturnNavigation } from "./useConversationReturnNavigation";
import type {
  ConversationReturnOrigin,
  MemoryOriginSubNavId,
  SelectedSkillInvocationTarget,
} from "../../store/ui/conversationUiStore";
import { SessionShortIdChip } from "../../components/conversations/SessionShortIdChip";
import { ModelTagBadgeGroup } from "../../components/conversations/ModelTagBadge";
import { ConversationsBrowserToolbar } from "../../components/conversations/ConversationsBrowserToolbar";
import { SessionTurnSidebarTagFilter } from "../../components/conversations/SessionTurnSidebarTagFilter";
import { ConversationImportDialog } from "../../components/conversations/ConversationImportDialog";
import { ConversationExportDialog } from "../../components/conversations/ConversationExportDialog";
import { WebAccountWorkspace } from "../../components/conversations/webAccounts/WebAccountWorkspace";
import {
  ConversationLoadingState,
  ConversationPreviewLoadingState,
} from "../../components/conversations/ConversationSkeleton";
import { Badge } from "../../components/foundation/Badge";
import { TruncatedText } from "../../components/foundation/TruncatedText";
import { Button } from "../../components/ui/button";
import { ResizableColumns } from "../../components/layout/ResizableColumns";
import {
  ColumnPanel,
  EmptyPanel,
} from "../../components/conversations/ConversationColumns";
import {
  AppSessionBrowser,
  findConversationAppShortcut,
  type ConversationAppSessionGroup,
  type ConversationAppSummary,
  type ConversationProjectSessionGroup,
} from "../../components/conversations/AppSessionBrowser";
import { PageHeader } from "../../components/foundation/PageHeader";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import {
  useInfiniteQuery,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import {
  conversationAdaptersQueryOptions,
  conversationKeys,
  conversationSessionDetailQueryOptions,
  conversationSessionsInfiniteQueryOptions,
  flattenConversationSessionPages,
  isWebRecordAdapter,
} from "../../app/query/conversationQueries";
import { accountKeys } from "../../app/query/accountQueries";
import { useWebAccountWorkspace } from "../../hooks/conversations/useWebAccountWorkspace";
import { useI18n, type Translator } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { formatErrorMessage } from "../../utils/error";
import { DEFAULT_COLUMN_MIN_WIDTH } from "../../store/settings/settingsSchema";
import {
  DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  resolveFontFamilyCss,
  type ConversationContentCardColorSettings,
  type ResolvedConversationTranslationSettings,
  type SettingsPanelId,
} from "../../store/settings/settingsSchema";

import {
  exportConversationSession,
  exportWebRecordSession,
  searchConversationRecords,
} from "../../services/conversations";
import { selectTargetDirectory } from "../../services/catalog";
import {
  projectConversationCommandParts,
  type ConversationCommandProjection,
} from "../../services/conversationCommandProjection";
import {
  useConversationsController,
  type ConversationExportDialogState,
  type ConversationExportMode,
  type ConversationTurnSortBy,
  type ConversationSearchResultState,
  type ConversationSearchTarget,
  type ConversationSessionSortBy,
} from "../../hooks/conversations/useConversationsController";
import { iconButtonRecipe } from "../../theme/recipes";
import type {
  AppShortcut,
  ConversationAdapter,
  ConversationSearchCardType,
  ConversationSearchHit,
  ConversationSearchResult,
  ConversationRecordKind,
  ConversationSession,
  ConversationSessionDetail,
  ConversationSessionListItem,
  ConversationTurn as ConversationTurnRecord,
  ConversationTurnDetail,
  ModelTagDefinition,
} from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import {
  canonicalConversationAppId,
  conversationIdFragment,
  isConversationShortIdQuery,
} from "../../utils/conversationIds";
import {
  conversationTurnPreview,
  conversationTurnTitle,
} from "../../utils/conversationProjection";
import type { ConversationNavigationTarget } from "../../router/navigationTargets";

export { ConversationExportDialog } from "../../components/conversations/ConversationExportDialog";
export { MarkdownContent } from "../../components/conversations/ConversationMarkdown";
export { AppSessionBrowser } from "../../components/conversations/AppSessionBrowser";
export type {
  ConversationAppSessionGroup,
  ConversationProjectSessionGroup,
} from "../../components/conversations/AppSessionBrowser";

const SESSION_SEARCH_COMMIT_DELAY_MS = 700;
const CONTENT_SEARCH_COMMIT_DELAY_MS = 700;

export { isConversationShortIdQuery };

import {
  ConversationSearchDialog,
  ConversationContentSearchResults,
  getHitKey,
} from "../../components/conversations/ConversationSearchDialog";
import { useOptionalConversationSearch } from "../../app/backgroundTasks/ConversationSearchProvider";
import { buildSearchIndexHeaderMetrics } from "../../app/backgroundTasks/searchIndexStorage";

export { ConversationContentSearchResults };

export function ConversationsPage({
  appShortcuts,
  navigationTarget,
  onManualOpen,
  onNavigationTargetConsumed,
  onOpenSettings,
  onOpenSkillInvocations,
  onReady,
  onReturnToMemory,
  onReturnToSkillInvocations,
  recordKind = "session",
}: {
  activeSubNavId?: string;
  appShortcuts: AppShortcut[];
  navigationTarget?: ConversationNavigationTarget | null;
  onManualOpen: () => void;
  onNavigationTargetConsumed?: (nonce: string) => void;
  onOpenSettings: (panel?: SettingsPanelId) => void;
  onOpenSkillInvocations?: () => void;
  onReady?: () => void;
  onReturnToMemory?: (subNavId: MemoryOriginSubNavId) => void;
  onReturnToSkillInvocations?: (target: SelectedSkillInvocationTarget) => void;
  recordKind?: "session" | "web";
}) {
  const { t } = useI18n();
  const { definitions: cardDefinitions, groups: cardGroups } =
    useConversationCardKindRegistry();
  const currentRecordKind: ConversationRecordKind = recordKind;
  const {
    appSettings,
    clearModelTagFilters,
    clearSkillFilters,
    clearSessionDetail: clearConversationSelection,
    closeSession,
    contentQuery,
    contentSearchCardKinds,
    contentSearchIncludesPrompts,
    contentSearchLoading,
    contentSearchResult,
    contentSearchSemanticRoles,
    contentVisibilityOverrides,
    conversationSync,
    detachedSessionId,
    exportDialog,
    getBrowserScrollTop,
    exportVisibility,
    exporting,
    importDialogOpen,
    openDetachedSession,
    openJumpSession,
    openSession,
    outputRoot,
    popReturnOrigin,
    pruneModelTagFilters,
    pruneSkillFilters,
    query,
    reconcileAppSelection,
    reconcileProjectSelection,
    reconcileTurnSelection,
    reconcileSessionSelection,
    resetContentVisibility,
    returnStack,
    searchIndex,
    selectApp,
    selectProject,
    selectTurn,
    selectedAppId,
    selectedModelTagIds,
    selectedSkillIds,
    selectedProjectKey,
    selectedTurnId,
    selectedTurnIds,
    selectedSessionId,
    sessionSortBy,
    sessionSortDirection,
    sessionView,
    setBrowserScrollTop,
    setContentQuery,
    contentSearchAdapterId,
    setContentSearchAdapterId,
    setContentSearchCardKinds,
    setContentSearchIncludesPrompts,
    setContentSearchLoading,
    contentSearchLoadingMore,
    setContentSearchLoadingMore,
    setContentSearchResult,
    setContentSearchSemanticRoles,
    setExportDialog,
    setExportVisibility,
    setExporting,
    setImportDialogOpen,
    setOutputRoot,
    setQuery,
    setReturnStack,
    setSessionSortBy,
    setSessionSortDirection,
    showAllContentSearchCardTypes,
    showSessionBrowser,
    syncResolvedSessionId,
    toggleContentSearchCardKind,
    toggleContentSearchSemanticRole,
    toggleModelTagFilter,
    toggleSkillFilter,
    toggleTurnSelection,
    updateContentVisibility,
  } = useConversationsController({ recordKind: currentRecordKind });
  const { startSync, taskFor } = conversationSync;
  const {
    rebuild: rebuildSearchIndex,
    status: searchIndexStatus,
    task: searchIndexTask,
  } = searchIndex;
  const syncTask = taskFor(currentRecordKind);
  const webRecordMode = currentRecordKind === "web";
  const queryClient = useQueryClient();
  const conversationSyncRunning =
    syncTask?.status === "running" || syncTask?.status === "cancelling";
  const webAccountWorkspace = useWebAccountWorkspace({
    conversationSyncRunning,
    enabled: webRecordMode,
    onSelectApp: selectApp,
  });
  const selectedWebSourceId = webAccountWorkspace.selectedSourceId;

  const adaptersQuery = useQuery(
    conversationAdaptersQueryOptions(currentRecordKind),
  );
  const sessionsQuery = useInfiniteQuery(
    conversationSessionsInfiniteQueryOptions(
      currentRecordKind,
      query,
      webRecordMode ? selectedWebSourceId : null,
      selectedModelTagIds,
      undefined,
      webRecordMode ? [] : selectedSkillIds,
    ),
  );
  const sessionDetailQuery = useQuery({
    ...conversationSessionDetailQueryOptions(
      currentRecordKind,
      selectedSessionId ?? "",
    ),
    enabled: Boolean(selectedSessionId),
  });
  const adapters = useMemo(
    () => adaptersQuery.data ?? [],
    [adaptersQuery.data],
  );
  const sessions = useMemo(
    () => flattenConversationSessionPages(sessionsQuery.data?.pages),
    [sessionsQuery.data],
  );
  const { fetchNextPage, hasNextPage, isFetchingNextPage } = sessionsQuery;
  const handleLoadMoreSessions = useCallback(() => {
    if (hasNextPage && !isFetchingNextPage) void fetchNextPage();
  }, [fetchNextPage, hasNextPage, isFetchingNextPage]);
  const sessionDetail: ConversationSessionDetail | null =
    sessionDetailQuery.data ?? null;
  /** 从父轮次锚点下钻时保留的溯源上下文；搜索命中打开子会话时依赖会话元数据兜底。 */
  const [subagentNavigation, setSubagentNavigation] =
    useState<SubagentSessionTarget | null>(null);
  const [contentSearchDialogOpen, setContentSearchDialogOpen] = useState(false);
  /** 从搜索结果返回时，重新打开弹窗要恢复高亮的命中（一次性）。 */
  const [reopenSearchHitKey, setReopenSearchHitKey] = useState<string | null>(
    null,
  );
  const globalSearch = useOptionalConversationSearch();
  const effectiveContentSearchDialogOpen = globalSearch
    ? globalSearch.dialogOpen
    : contentSearchDialogOpen;
  const setEffectiveContentSearchDialogOpen = useCallback(
    (next: boolean | ((current: boolean) => boolean)) => {
      if (globalSearch) {
        const resolved =
          typeof next === "function" ? next(globalSearch.dialogOpen) : next;
        globalSearch.setDialogOpen(resolved);
      } else {
        setContentSearchDialogOpen(next);
      }
    },
    [globalSearch],
  );
  const effectiveContentQuery = globalSearch
    ? globalSearch.committedQuery
    : contentQuery;
  const effectiveContentSearchResult = globalSearch
    ? globalSearch.result
    : contentSearchResult;
  const effectiveContentSearchLoading = globalSearch
    ? globalSearch.loading
    : contentSearchLoading;
  const effectiveContentSearchLoadingMore = globalSearch
    ? globalSearch.loadingMore
    : contentSearchLoadingMore;
  const effectiveContentSearchAdapterId = globalSearch
    ? globalSearch.committedAdapterId
    : contentSearchAdapterId;
  const effectiveContentSearchCardKinds = globalSearch
    ? globalSearch.committedCardKinds
    : contentSearchCardKinds;
  const effectiveContentSearchSemanticRoles = globalSearch
    ? globalSearch.committedSemanticRoles
    : contentSearchSemanticRoles;
  const effectiveContentSearchIncludesPrompts = globalSearch
    ? globalSearch.committedIncludesPrompts
    : contentSearchIncludesPrompts;
  /**
   * 已终结的同步任务在重新挂载时仍然是 completed/partial_success，
   * 初始化必须直接认领它，否则会被误判成“刚完成”而清空全部会话缓存。
   */
  const handledSyncTaskIdRef = useRef<string | null>(
    syncTask && isTerminalConversationSyncStatus(syncTask.status)
      ? syncTask.id
      : null,
  );
  const syncedAdapterIdsRef = useRef<Set<string>>(new Set());
  const incrementalRefreshingRef = useRef(false);
  /** 账号流水线（同步/登录/验证）运行时只禁用与其冲突的同步入口，不牵连脚本市场等无关操作。 */
  const syncRunning = conversationSyncRunning;
  const searchIndexRunning = searchIndexTask?.status === "running";
  const notifiedDetailErrorRef = useRef<unknown>(null);
  const sessionSearchLoading =
    sessionsQuery.isFetching && !sessionsQuery.isFetchingNextPage;

  const sessionCatalogReady = sessionsQuery.data !== undefined;

  useEffect(() => {
    if (sessionsQuery.data !== undefined) {
      reconcileSessionSelection(sessions.map((session) => session.id));
    }
  }, [reconcileSessionSelection, sessions, sessionsQuery.data]);
  const importedSourceNamesRef = useRef<Map<string, string>>(new Map());
  const clearSidebarFiltersForTurnRef = useRef<
    ((turnDetail: ConversationTurnDetail) => void) | null
  >(null);
  const expandRailTurnRef = useRef<((turnId: string) => void) | null>(null);
  const handleClearSidebarFiltersForTurn = useCallback(
    (turnDetail: ConversationTurnDetail) => {
      clearSidebarFiltersForTurnRef.current?.(turnDetail);
    },
    [],
  );
  const handleExpandRailTurn = useCallback((turnId: string) => {
    expandRailTurnRef.current?.(turnId);
  }, []);
  const notifyJumpError = useCallback((message: string) => {
    notify.error(message);
  }, []);
  const resolveJumpVisibilityKey = useCallback(
    (cardType: string, semanticRole?: string | null) =>
      conversationContentVisibilityKey(
        cardType,
        semanticRole ?? cardDefinitions.get(cardType)?.semantic_role ?? null,
      ),
    [cardDefinitions],
  );
  const { activeHighlight, hasInFlightTurnJump, settledTx } =
    useTurnJumpExecutor({
      currentRecordKind,
      legacyNavigationTarget: navigationTarget,
      notifyError: notifyJumpError,
      onClearSidebarFiltersForTurn: handleClearSidebarFiltersForTurn,
      onExpandRailTurn: handleExpandRailTurn,
      onLegacyNavigationTargetConsumed: onNavigationTargetConsumed,
      openJumpSession,
      queryClient,
      resolveVisibilityKey: resolveJumpVisibilityKey,
      selectTurn,
      selectedSessionId,
      sessionDetail,
      sessionDetailError: sessionDetailQuery.error,
      syncResolvedSessionId,
      t,
      updateContentVisibility,
    });

  useEffect(() => {
    const error = sessionDetailQuery.error;
    if (!error) {
      notifiedDetailErrorRef.current = null;
      return;
    }
    if (hasInFlightTurnJump) {
      notifiedDetailErrorRef.current = error;
      return;
    }
    // 同一次失败只上报一次；重试或换会话后产生新的错误对象才会再次上报。
    if (notifiedDetailErrorRef.current === error) return;
    notifiedDetailErrorRef.current = error;
    notify.error(errorMessage(error));
  }, [hasInFlightTurnJump, sessionDetailQuery.error]);

  const clearSessionDetail = useCallback(() => {
    clearConversationSelection();
  }, [clearConversationSelection]);

  const sessionTurnCount = useMemo(
    () => sessions.reduce((total, session) => total + session.turn_count, 0),
    [sessions],
  );
  const sortedSessions = useMemo(
    () =>
      sortConversationSessions(sessions, sessionSortBy, sessionSortDirection),
    [sessionSortBy, sessionSortDirection, sessions],
  );
  const appGroups = useMemo(
    () =>
      groupConversationSessionsByApp(
        adapters,
        sortedSessions,
        currentRecordKind,
      ),
    [adapters, currentRecordKind, sortedSessions],
  );
  const appMetaById = useMemo(
    () =>
      new Map(
        appGroups.map((group) => {
          const shortcut = findConversationAppShortcut(appShortcuts, group.app);
          return [
            group.app.id,
            {
              accentColor: shortcut?.accentColor ?? null,
              name: group.app.name,
            },
          ] as const;
        }),
      ),
    [appGroups, appShortcuts],
  );
  const selectedAppGroup = useMemo(
    () => appGroups.find((group) => group.app.id === selectedAppId) ?? null,
    [appGroups, selectedAppId],
  );
  const selectedTurnDetail = useMemo(
    () =>
      sessionDetail?.turns.find(
        (turnDetail) => turnDetail.turn.id === selectedTurnId,
      ) ?? null,
    [selectedTurnId, sessionDetail],
  );
  const { contentVisibility, contentTypeCounts } =
    useConversationContentVisibility({
      defaultVisibility: appSettings.conversations.contentCardDefaultVisibility,
      groups: cardGroups,
      overrides: contentVisibilityOverrides,
      selectedTurnDetail,
      sessionDetail,
    });
  const visibleSessionTurns = useMemo(
    () => sortConversationTurns(sessionDetail?.turns ?? [], "index", "asc"),
    [sessionDetail],
  );
  const selectedTurnCount = selectedTurnIds.size;
  const exportContentTypeCounts = useMemo(() => {
    if (!exportDialog || !sessionDetail) return {};
    const selectedIds = new Set(exportDialog.turnIds);
    const turnDetails =
      exportDialog.mode === "turns"
        ? sessionDetail.turns.filter((turnDetail) =>
            selectedIds.has(turnDetail.turn.id),
          )
        : sessionDetail.turns;
    return conversationContentTypeCountsForTurns(turnDetails);
  }, [exportDialog, sessionDetail]);
  const conversationStyle = useMemo(
    () =>
      ({
        "--conversation-session-browser-font-family": resolveFontFamilyCss(
          appSettings.conversations.sessionBrowserFontFamily,
          "sans",
        ),
        "--conversation-session-browser-font-size": `${appSettings.conversations.sessionBrowserFontSize}px`,
        "--conversation-content-font-family": resolveFontFamilyCss(
          appSettings.conversations.contentFontFamily,
          "sans",
        ),
        "--conversation-content-font-size": `${appSettings.conversations.contentFontSize}px`,
        "--conversation-code-font-size": `${appSettings.conversations.codeFontSize}px`,
      }) as CSSProperties,
    [appSettings.conversations],
  );

  // 仅在同一个组件实例内 recordKind 真实切换时重置非持久化临时状态；
  // 持久选择由 UI Store 按 recordKind 分槽各自持有，挂载/切换时不再清空。
  const recordKindRef = useRef(currentRecordKind);
  useEffect(() => {
    if (recordKindRef.current === currentRecordKind) return;
    recordKindRef.current = currentRecordKind;
    syncedAdapterIdsRef.current.clear();
    const nextTask = taskFor(currentRecordKind);
    handledSyncTaskIdRef.current =
      nextTask && isTerminalConversationSyncStatus(nextTask.status)
        ? nextTask.id
        : null;
  }, [currentRecordKind, taskFor]);

  useEffect(() => {
    if (sessionCatalogReady) {
      onReady?.();
    }
  }, [onReady, sessionCatalogReady]);

  useEffect(() => {
    if (globalSearch?.lastError && globalSearch.dialogOpen) {
      notify.error(globalSearch.lastError);
      globalSearch.clearLastError();
    }
  }, [globalSearch]);

  useEffect(() => {
    if (globalSearch) {
      return;
    }
    const trimmedQuery = contentQuery.trim();
    if (!trimmedQuery) {
      setContentSearchResult(null);
      setContentSearchLoading(false);
      return;
    }

    let cancelled = false;
    setContentSearchLoading(true);
    void searchConversationRecords({
      ...(contentSearchAdapterId ? { adapter_id: contentSearchAdapterId } : {}),
      content_types: [],
      card_kinds: contentSearchCardKinds,
      semantic_roles: contentSearchSemanticRoles,
      include_prompts: contentSearchIncludesPrompts,
      include_cards: true,
      limit: 50,
      query: trimmedQuery,
      record_kind: currentRecordKind,
    })
      .then((result) => {
        if (cancelled) return;
        setContentSearchResult({
          cardKinds: conversationSearchCardKinds(result),
          semanticRoles: Object.keys(result.semantic_role_counts ?? {}),
          includePrompts:
            result.scope?.include_prompts ?? contentSearchIncludesPrompts,
          hits: result.hits,
          recordKind: result.record_kind,
          query: result.query,
          totalCount: result.total_count,
        });
      })
      .catch((error) => {
        if (!cancelled) {
          setContentSearchResult(null);
          notify.error(errorMessage(error));
        }
      })
      .finally(() => {
        if (!cancelled) {
          setContentSearchLoading(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [
    contentQuery,
    contentSearchAdapterId,
    contentSearchCardKinds,
    contentSearchSemanticRoles,
    contentSearchIncludesPrompts,
    currentRecordKind,
    globalSearch,
    setContentSearchLoading,
    setContentSearchResult,
  ]);

  const handleLoadMoreSearchResults = useCallback(async () => {
    if (
      !contentSearchResult ||
      contentSearchLoading ||
      contentSearchLoadingMore ||
      contentSearchResult.hits.length >= contentSearchResult.totalCount
    ) {
      return;
    }

    const trimmedQuery = contentQuery.trim();
    if (!trimmedQuery) return;

    setContentSearchLoadingMore(true);
    try {
      const nextResult = await searchConversationRecords({
        ...(contentSearchAdapterId
          ? { adapter_id: contentSearchAdapterId }
          : {}),
        content_types: [],
        card_kinds: contentSearchCardKinds,
        semantic_roles: contentSearchSemanticRoles,
        include_prompts: contentSearchIncludesPrompts,
        include_cards: true,
        limit: 50,
        offset: contentSearchResult.hits.length,
        query: trimmedQuery,
        record_kind: currentRecordKind,
      });

      setContentSearchResult((current) => {
        if (!current) return null;
        const seen = new Set(current.hits.map(getHitKey));
        const newHits = nextResult.hits.filter(
          (hit) => !seen.has(getHitKey(hit)),
        );
        return {
          ...current,
          hits: [...current.hits, ...newHits],
          totalCount: nextResult.total_count,
        };
      });
    } catch (error) {
      notify.error(errorMessage(error));
    } finally {
      setContentSearchLoadingMore(false);
    }
  }, [
    contentSearchResult,
    contentSearchLoading,
    contentSearchLoadingMore,
    contentQuery,
    contentSearchAdapterId,
    contentSearchCardKinds,
    contentSearchSemanticRoles,
    contentSearchIncludesPrompts,
    currentRecordKind,
    setContentSearchLoadingMore,
    setContentSearchResult,
  ]);

  const handleApplyContentSearchFilters = useCallback(
    (filters: {
      adapterId: string | null;
      cardKinds: string[];
      includePrompts: boolean;
      semanticRoles: string[];
    }) => {
      setReopenSearchHitKey(null);
      setContentSearchAdapterId(filters.adapterId);
      setContentSearchCardKinds(filters.cardKinds);
      setContentSearchSemanticRoles(filters.semanticRoles);
      setContentSearchIncludesPrompts(filters.includePrompts);
    },
    [
      setContentSearchAdapterId,
      setContentSearchCardKinds,
      setContentSearchSemanticRoles,
      setContentSearchIncludesPrompts,
    ],
  );

  useEffect(() => {
    reconcileAppSelection(
      appGroups.map((group) => group.app.id),
      appGroups.find((group) => group.sessions.length > 0)?.app.id ??
        appGroups[0]?.app.id ??
        null,
    );
  }, [appGroups, reconcileAppSelection]);

  useEffect(() => {
    if (!selectedAppGroup || !selectedSessionId) return;
    // 按需打开的子代理会话不在会话目录里，不能被「不在当前分组」误判关闭。
    if (selectedSessionId === detachedSessionId) return;
    if (
      !selectedAppGroup.sessions.some(
        (session) => session.id === selectedSessionId,
      )
    ) {
      closeSession();
    }
  }, [closeSession, detachedSessionId, selectedAppGroup, selectedSessionId]);

  useEffect(() => {
    if (!selectedAppGroup) {
      selectProject(null);
      return;
    }
    if (webRecordMode) {
      selectProject(null);
      return;
    }
    reconcileProjectSelection(
      selectedAppGroup.projectGroups.map((group) => group.key),
      selectedAppGroup.projectGroups[0]?.key ?? null,
    );
  }, [
    reconcileProjectSelection,
    selectProject,
    selectedAppGroup,
    webRecordMode,
  ]);

  useEffect(() => {
    if (selectedSessionId) return;
    clearSessionDetail();
  }, [clearSessionDetail, selectedSessionId]);

  useEffect(() => {
    if (!selectedSessionId && sessionView === "detail") {
      showSessionBrowser();
    }
  }, [selectedSessionId, sessionView, showSessionBrowser]);

  useEffect(() => {
    if (!sessionDetail) {
      clearConversationSelection();
      return;
    }
    if (hasInFlightTurnJump) return;
    const hasValidSelection =
      selectedTurnId != null &&
      sessionDetail.turns.some(
        (turnDetail) => turnDetail.turn.id === selectedTurnId,
      );
    if (hasValidSelection) return;
    reconcileTurnSelection(
      sessionDetail.turns.map((turnDetail) => turnDetail.turn.id),
      preferredConversationTurnId(sessionDetail.turns, null),
    );
  }, [
    clearConversationSelection,
    hasInFlightTurnJump,
    reconcileTurnSelection,
    selectedTurnId,
    sessionDetail,
  ]);

  const refreshCatalog = useCallback(
    async (options: { rethrow?: boolean } = {}) => {
      try {
        // 只失效当前 recordKind 的适配器/目录/详情，刷新 session 时不误杀 web 缓存。
        await queryClient.invalidateQueries({
          predicate: (query) => {
            const key = query.queryKey;
            if (!Array.isArray(key) || key[0] !== "conversations") return false;
            if (
              key[1] !== "adapters" &&
              key[1] !== "sessions" &&
              key[1] !== "detail"
            ) {
              return false;
            }
            return key[2] === currentRecordKind;
          },
        });
        if (webRecordMode) {
          await queryClient.invalidateQueries({
            queryKey: accountKeys.root(),
          });
        } else {
          await queryClient.invalidateQueries({
            queryKey: conversationKeys.skillInvocationsPrefix(),
          });
        }
        // 目录陈旧后的会话对账由 sessionsQuery.data 的既有 effect 统一处理，
        // 这里不再额外 fetchQuery，避免一次刷新发出双份重复 IPC。
      } catch (error) {
        if (options.rethrow) throw error;
        notify.error(errorMessage(error));
      }
    },
    [currentRecordKind, queryClient, webRecordMode],
  );

  const handleCloseImportDialog = useCallback(() => {
    setImportDialogOpen(false);
  }, [setImportDialogOpen]);

  const handleScriptInstalled = useCallback(() => {
    void refreshCatalog();
  }, [refreshCatalog]);

  /**
   * 用户再次选中当前已在详情视图中展示的会话（或详情处于失败态）时显式重取，
   * 而不是静默无响应。
   */
  const refetchOpenSessionDetail = useCallback(
    (sessionId: string) => {
      if (sessionId !== selectedSessionId) return;
      if (sessionView !== "detail" && !sessionDetailQuery.isError) return;
      void queryClient.invalidateQueries({
        queryKey: conversationKeys.detail(currentRecordKind, sessionId),
        exact: true,
      });
    },
    [
      currentRecordKind,
      queryClient,
      selectedSessionId,
      sessionDetailQuery.isError,
      sessionView,
    ],
  );

  useEffect(() => {
    if (!syncTask) {
      syncedAdapterIdsRef.current.clear();
      return;
    }
    if (syncTask.record_kind && syncTask.record_kind !== currentRecordKind) {
      return;
    }

    if (
      handledSyncTaskIdRef.current &&
      handledSyncTaskIdRef.current !== syncTask.id
    ) {
      syncedAdapterIdsRef.current.clear();
      handledSyncTaskIdRef.current = null;
    }

    // 增量刷新：如果某个应用已经同步完成，即使整体任务还在运行，也立即刷新以在前端可见
    const completedAdapterIds = syncTask.progress?.completed_adapter_ids ?? [];
    const newlyCompletedAdapters = completedAdapterIds.filter(
      (id) => !syncedAdapterIdsRef.current.has(id),
    );

    if (
      newlyCompletedAdapters.length > 0 &&
      (syncTask.status === "running" || syncTask.status === "cancelling")
    ) {
      for (const id of newlyCompletedAdapters) {
        syncedAdapterIdsRef.current.add(id);
      }
      if (!incrementalRefreshingRef.current) {
        incrementalRefreshingRef.current = true;
        void refreshCatalog()
          .catch((error) => {
            console.error("Incremental catalog refresh failed:", error);
          })
          .finally(() => {
            incrementalRefreshingRef.current = false;
          });
      }
    }

    if (handledSyncTaskIdRef.current === syncTask.id) {
      return;
    }

    if (
      syncTask.status === "completed" ||
      syncTask.status === "partial_success"
    ) {
      handledSyncTaskIdRef.current = syncTask.id;
      void refreshCatalog({ rethrow: true }).catch((error) => {
        notify.error(errorMessage(error));
      });
      return;
    }

    if (syncTask.status === "failed") {
      handledSyncTaskIdRef.current = syncTask.id;
    }
  }, [
    currentRecordKind,
    refreshCatalog,
    syncTask,
    syncTask?.id,
    syncTask?.progress?.completed_adapter_ids,
    syncTask?.record_kind,
    syncTask?.status,
  ]);

  async function handleSync() {
    handledSyncTaskIdRef.current = null;
    try {
      if (webRecordMode) {
        const selected = selectedWebSourceId
          ? webAccountWorkspace.accounts.find(
              (item) => item.web_sync?.source_id === selectedWebSourceId,
            )
          : undefined;
        await (selected
          ? webAccountWorkspace.syncAccount(selected)
          : webAccountWorkspace.syncAll());
        return;
      }
      await startSync({
        dry_run: false,
        record_kind: currentRecordKind,
        source_id: null,
      });
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleSearchIndexRebuild() {
    try {
      await rebuildSearchIndex();
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  function openExportDialog(
    mode: ConversationExportMode,
    turnIds: string[] = [],
  ) {
    setExportVisibility({ ...contentVisibility });
    setExportDialog({ mode, turnIds });
  }

  async function handleConfirmExport() {
    if (!selectedSessionId || !exportDialog) return;
    const turnIds = exportDialog.turnIds;
    setExporting(true);
    try {
      const exportSession = webRecordMode
        ? exportWebRecordSession
        : exportConversationSession;
      await exportSession(
        selectedSessionId,
        outputRoot,
        false,
        turnIds,
        exportVisibility,
      );
      notify.show(
        turnIds.length > 0
          ? {
              messageKey: "conversation.status.exportedSelected",
              messageParams: { count: turnIds.length },
              tone: "success",
            }
          : { messageKey: "conversation.status.exported", tone: "success" },
      );
      setExportDialog(null);
    } catch (error) {
      notify.error(errorMessage(error));
    } finally {
      setExporting(false);
    }
  }

  const handleCloseSession = useCallback(() => {
    useTurnJumpStore.getState().clearHighlight();
    closeSession();
  }, [closeSession]);

  const handleUserTurnSelect = useCallback(
    (turnId: string) => {
      useTurnJumpStore.getState().clearHighlight();
      selectTurn(turnId);
    },
    [selectTurn],
  );

  const handleOpenSession = useCallback(
    (sessionId: string) => {
      useTurnJumpStore.getState().clearHighlight();
      setSubagentNavigation(null);
      openSession(sessionId);
      refetchOpenSessionDetail(sessionId);
    },
    [openSession, refetchOpenSessionDetail],
  );

  /**
   * 从父轮次锚点下钻到子代理会话：只按需拉取这一个子会话详情。
   */
  const handleOpenSubagentSession = useCallback(
    (target: SubagentSessionTarget) => {
      useTurnJumpStore.getState().clearHighlight();
      setSubagentNavigation(target);
      openDetachedSession(target.childSessionId, {
        returnOrigin: {
          kind: "parent-session",
          parentSessionId: target.parentSessionId,
          parentTurnIndex: target.parentTurnIndex ?? null,
          agentRole: target.agentRole ?? undefined,
        },
        // push：保留底层 memory / search-dialog / browser 来源供逐级回退。
        returnOriginMode: "push",
      });
      refetchOpenSessionDetail(target.childSessionId);
    },
    [openDetachedSession, refetchOpenSessionDetail],
  );

  /**
   * 子会话回跳父会话，通过统一 turnJump 状态机定位到派发该子代理的父轮次。
   * `popOrigin` 默认 true（内容区面包屑自行出栈）；顶栏主返回按钮已先出栈，故传 false。
   */
  const handleReturnToParentSession = useCallback(
    (
      breadcrumb: ParentSessionBreadcrumb,
      options?: { popOrigin?: boolean },
    ) => {
      setSubagentNavigation(null);
      const shouldPop =
        (options?.popOrigin ?? true) &&
        returnStack[returnStack.length - 1]?.kind === "parent-session";
      if (shouldPop) popReturnOrigin();
      useTurnJumpStore.getState().requestJump({
        recordKind: currentRecordKind,
        sessionId: breadcrumb.parentSessionId,
        turn:
          breadcrumb.parentTurnIndex != null
            ? { kind: "turn-index", turnIndex: breadcrumb.parentTurnIndex }
            : null,
        block: { kind: "prompt" },
        source: "subagent-return",
      });
      refetchOpenSessionDetail(breadcrumb.parentSessionId);
    },
    [currentRecordKind, popReturnOrigin, refetchOpenSessionDetail, returnStack],
  );

  const noopSetPendingParentFocus = useCallback(() => {}, []);

  const {
    backLabelKey,
    backText,
    handleNavigateBack,
    handleReturnToBrowser,
    showBrowserShortcut,
  } = useConversationReturnNavigation({
    closeSession: handleCloseSession,
    effectiveContentSearchDialogOpen,
    handleReturnToParentSession,
    onReturnToMemory,
    onReturnToSkillInvocations,
    popReturnOrigin,
    returnStack,
    sessionView,
    setEffectiveContentSearchDialogOpen,
    setPendingParentFocus: noopSetPendingParentFocus,
    setReopenSearchHitKey,
    setReturnStack,
    setSubagentNavigation,
    t,
  });

  const activeParentBreadcrumb = useMemo<ParentSessionBreadcrumb | null>(() => {
    const current = sessionDetail?.session;
    if (!current) return null;
    if (subagentNavigation?.childSessionId === current.id) {
      return parentBreadcrumbFor({
        agentRole: subagentNavigation.agentRole ?? undefined,
        parentSessionId: subagentNavigation.parentSessionId,
        parentTurnIndex: subagentNavigation.parentTurnIndex,
      });
    }
    return parentSessionBreadcrumb(current);
  }, [sessionDetail?.session, subagentNavigation]);

  const handleOpenSearchHit = useCallback(
    (hit: ConversationSearchHit) => {
      setSubagentNavigation(null);
      const returnOrigin: ConversationReturnOrigin = {
        kind: "search-dialog",
        recordKind: currentRecordKind,
        activeHitKey: getHitKey(hit),
      };
      // 主会话与子代理会话统一走 turnJump 状态机，子代理不再丢失 turn_id / block_id。
      useTurnJumpStore.getState().requestJump({
        recordKind: currentRecordKind,
        sessionId: hit.session.id,
        turn: { kind: "turn-id", turnId: hit.turn_id },
        block: hit.block_id
          ? {
              kind: "block-id",
              blockId: hit.block_id,
              cardType: hit.card_type,
            }
          : { kind: "prompt" },
        returnOrigin,
        returnOriginMode: "replace",
        source: "search-dialog",
      });
      if (hit.card_type !== "prompt") {
        // 命中跳转必须让该命中所属的聚合项（或 Answer 骨架）可见：
        // 保存的是聚合键，因此此前在别的宿主里关掉同类卡片时也能恢复定位。
        const semanticRole =
          cardDefinitions.get(hit.card_type)?.semantic_role ?? null;
        const visibilityKey = conversationContentVisibilityKey(
          hit.card_type,
          semanticRole,
        );
        updateContentVisibility(visibilityKey, true);
      }
      refetchOpenSessionDetail(hit.session.id);
    },
    [
      cardDefinitions,
      currentRecordKind,
      refetchOpenSessionDetail,
      updateContentVisibility,
    ],
  );

  const handleTurnSelectionChange = toggleTurnSelection;

  function handleBulkExport() {
    if (!sessionDetail || selectedTurnIds.size === 0) return;
    const turnIds = sessionDetail.turns
      .map((turnDetail) => turnDetail.turn.id)
      .filter((turnId) => selectedTurnIds.has(turnId));
    openExportDialog("turns", turnIds);
  }

  const syncingAdapterIds = useMemo(() => {
    if (!syncRunning || !syncTask) return new Set<string>();
    if (syncTask.adapter_id) {
      return new Set([canonicalConversationAppId(syncTask.adapter_id)]);
    }
    return new Set(
      adapters.map((adapter) => canonicalConversationAppId(adapter.id)),
    );
  }, [adapters, syncRunning, syncTask]);

  const completedAdapterIds = useMemo(() => {
    return new Set(
      (syncTask?.progress?.completed_adapter_ids ?? []).map((id) =>
        canonicalConversationAppId(id),
      ),
    );
  }, [syncTask?.progress?.completed_adapter_ids]);

  const toolbarNode =
    sessionView === "browser" ? (
      <ConversationsBrowserToolbar
        clearModelTagFilters={clearModelTagFilters}
        clearSkillFilters={clearSkillFilters}
        compact={appSettings.conversations.sessionToolbarCompact}
        contentQuery={effectiveContentQuery}
        contentSearchResultCount={
          effectiveContentSearchResult
            ? effectiveContentSearchResult.totalCount
            : null
        }
        contentSearchSearching={Boolean(globalSearch?.activeTask)}
        contentSearchSearchingQuery={globalSearch?.activeTask?.query}
        currentRecordKind={currentRecordKind}
        isShortIdQuery={isConversationShortIdQuery}
        onManageModelTags={() => onOpenSettings("models.tags")}
        onOpenContentSearch={() => setEffectiveContentSearchDialogOpen(true)}
        onOpenScriptMarket={() => setImportDialogOpen(true)}
        onOpenSettings={() => onOpenSettings("conversations.sessions")}
        onOpenSkillInvocations={onOpenSkillInvocations}
        onQueryChange={setQuery}
        onRebuildSearchIndex={() => void handleSearchIndexRebuild()}
        onSync={() => void handleSync()}
        pruneModelTagFilters={pruneModelTagFilters}
        pruneSkillFilters={pruneSkillFilters}
        query={query}
        searchCommitDelayMs={SESSION_SEARCH_COMMIT_DELAY_MS}
        searchIndexRunning={searchIndexRunning}
        selectedModelTagIds={selectedModelTagIds}
        selectedSkillIds={selectedSkillIds}
        sessionSearchLoading={sessionSearchLoading}
        sessionSortBy={sessionSortBy}
        sessionSortDirection={sessionSortDirection}
        setSessionSortBy={setSessionSortBy}
        setSessionSortDirection={setSessionSortDirection}
        syncRunning={syncRunning}
        t={t}
        toggleModelTagFilter={toggleModelTagFilter}
        toggleSkillFilter={toggleSkillFilter}
        webAccountWorkspace={webAccountWorkspace}
        webRecordMode={webRecordMode}
      />
    ) : (
      <ConversationDetailToolbar
        backLabel={t(backLabelKey)}
        backText={backText}
        contentCardColors={appSettings.conversations.contentCardColors}
        contentCardDefaultVisibility={
          appSettings.conversations.contentCardDefaultVisibility
        }
        contentCardOrder={appSettings.conversations.contentCardOrder}
        contentCardToolbarLimit={
          appSettings.conversations.contentCardToolbarLimit
        }
        contentTypeCounts={contentTypeCounts}
        contentVisibility={contentVisibility}
        onBack={handleNavigateBack}
        onContentVisibilityChange={updateContentVisibility}
        onExport={() =>
          openExportDialog(
            selectedTurnIds.size > 0 ? "turns" : "session",
            selectedTurnIds.size > 0 ? [...selectedTurnIds] : [],
          )
        }
        onOpenContentCardSettings={() =>
          onOpenSettings("conversations.sessions")
        }
        onResetContentVisibility={resetContentVisibility}
        onReturnToBrowser={handleReturnToBrowser}
        showBrowserShortcut={showBrowserShortcut}
        t={t}
      />
    );

  return (
    <ConversationShell
      headerActions={
        sessionView === "browser" ? (
          <PageMetrics
            metrics={[
              {
                label: t("conversation.toolbar.apps"),
                value: appGroups.length,
              },
              {
                label: t("conversation.toolbar.sessions"),
                value: sessions.length,
              },
              {
                label: t("conversation.toolbar.turns"),
                value: sessionTurnCount,
              },
              ...buildSearchIndexHeaderMetrics(
                searchIndexStatus,
                searchIndexRunning,
                t,
              ),
            ]}
          />
        ) : (
          <PageMetrics
            metrics={[
              {
                label: t("conversation.toolbar.turns"),
                value: visibleSessionTurns.length,
              },
              {
                label: t("conversation.toolbar.selected"),
                value: selectedTurnCount,
              },
            ]}
          />
        )
      }
      style={conversationStyle}
      title={t(
        webRecordMode
          ? "conversation.webRecords.title"
          : "conversation.sessions.title",
      )}
      toolbar={toolbarNode}
      onManualOpen={onManualOpen}
      t={t}
    >
      <ConversationSearchDialog
        activeTask={globalSearch?.activeTask ?? null}
        adapterId={effectiveContentSearchAdapterId}
        appMetaById={appMetaById}
        commitDelayMs={CONTENT_SEARCH_COMMIT_DELAY_MS}
        commitImmediatelyWhen={isConversationShortIdQuery}
        contentCardColors={appSettings.conversations.contentCardColors}
        contentCardOrder={appSettings.conversations.contentCardOrder}
        includePrompts={effectiveContentSearchIncludesPrompts}
        loading={effectiveContentSearchLoading}
        loadingMore={effectiveContentSearchLoadingMore}
        onAdapterChange={setContentSearchAdapterId}
        onApplyFilters={handleApplyContentSearchFilters}
        onCancelActiveTask={
          globalSearch
            ? () => void globalSearch.cancelActiveSearch()
            : undefined
        }
        onCardKindToggle={toggleContentSearchCardKind}
        onClose={() => {
          setEffectiveContentSearchDialogOpen(false);
          setReopenSearchHitKey(null);
        }}
        onConfirmConflictReplace={
          globalSearch
            ? () => void globalSearch.confirmConflictReplace()
            : undefined
        }
        onDismissConflictKeepWaiting={globalSearch?.dismissConflictKeepWaiting}
        onLoadMore={
          globalSearch
            ? () => void globalSearch.loadMore()
            : handleLoadMoreSearchResults
        }
        onOpenHit={handleOpenSearchHit}
        onPromptToggle={() =>
          setContentSearchIncludesPrompts((current) => !current)
        }
        onQueryChange={(nextQuery) => {
          setReopenSearchHitKey(null);
          setContentQuery(nextQuery);
        }}
        onSemanticRoleToggle={toggleContentSearchSemanticRole}
        onShowAllCardTypes={showAllContentSearchCardTypes}
        onSubmitSearch={
          globalSearch
            ? (nextQuery, filters) => {
                setReopenSearchHitKey(null);
                void globalSearch.submitSearch({
                  adapterId: filters.adapterId,
                  cardKinds: filters.cardKinds,
                  includePrompts: filters.includePrompts,
                  query: nextQuery,
                  recordKind: currentRecordKind,
                  semanticRoles: filters.semanticRoles,
                });
              }
            : undefined
        }
        open={effectiveContentSearchDialogOpen}
        pendingConflict={globalSearch?.pendingConflict ?? null}
        preferredActiveHitKey={reopenSearchHitKey}
        query={effectiveContentQuery}
        result={effectiveContentSearchResult}
        selectedCardKinds={effectiveContentSearchCardKinds}
        selectedSemanticRoles={effectiveContentSearchSemanticRoles}
        t={t}
      />
      {exportDialog ? (
        <ConversationExportDialog
          contentCardColors={appSettings.conversations.contentCardColors}
          contentCardOrder={appSettings.conversations.contentCardOrder}
          contentTypeCounts={exportContentTypeCounts}
          defaultVisibility={
            appSettings.conversations.contentCardDefaultVisibility
          }
          exporting={exporting}
          mode={exportDialog.mode}
          onClose={() => setExportDialog(null)}
          onConfirm={handleConfirmExport}
          onOutputRootChange={setOutputRoot}
          onPickOutputRoot={() =>
            selectTargetDirectory(t("conversation.export.pickOutputRoot"))
          }
          onVisibilityChange={(type, checked) =>
            setExportVisibility((current) => ({ ...current, [type]: checked }))
          }
          outputRoot={outputRoot}
          turnCount={
            exportDialog.mode === "turns"
              ? exportDialog.turnIds.length
              : (sessionDetail?.turns.length ?? 0)
          }
          t={t}
          visibility={exportVisibility}
        />
      ) : null}

      {importDialogOpen ? (
        <ConversationImportDialog
          onClose={handleCloseImportDialog}
          onScriptInstalled={handleScriptInstalled}
          recordKind={currentRecordKind}
        />
      ) : null}

      <WebAccountWorkspace t={t} workspace={webAccountWorkspace} />

      <div className="grid min-h-0 flex-1 grid-cols-1 grid-rows-1">
        <div
          aria-hidden={sessionView === "detail"}
          className="col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col"
          inert={sessionView === "detail"}
          style={
            sessionView === "detail" ? { visibility: "hidden" } : undefined
          }
        >
          <AppSessionBrowser
            active={sessionView === "browser"}
            appShortcuts={appShortcuts}
            columnMinWidth={appSettings.columnMinWidth}
            completedAdapterIds={completedAdapterIds}
            groups={appGroups}
            hasMoreSessions={Boolean(hasNextPage)}
            initialScrollTop={getBrowserScrollTop()}
            loadingMoreSessions={isFetchingNextPage}
            onAppSelect={selectApp}
            onLoadMoreSessions={handleLoadMoreSessions}
            onProjectSelect={selectProject}
            onScrollTopChange={setBrowserScrollTop}
            onSessionOpen={handleOpenSession}
            recordKind={currentRecordKind}
            selectedAppId={selectedAppId}
            selectedProjectKey={selectedProjectKey}
            syncingAdapterIds={syncingAdapterIds}
            t={t}
          />
        </div>
        {sessionView === "detail" ? (
          <div className="col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col">
            <SessionTurnWorkspace
              active={sessionView === "detail"}
              activeHighlight={activeHighlight}
              adapterVersion={
                adapters.find(
                  (adapter) =>
                    canonicalConversationAppId(adapter.id) ===
                    canonicalConversationAppId(
                      sessionDetail?.session.adapter_id ?? "",
                    ),
                )?.version ?? "unknown"
              }
              contentCardColors={appSettings.conversations.contentCardColors}
              hasInFlightTurnJump={hasInFlightTurnJump}
              onClearSidebarFiltersForTurnRef={clearSidebarFiltersForTurnRef}
              onExpandRailTurnRef={expandRailTurnRef}
              onExport={() => openExportDialog("session")}
              onCopyError={(message) => notify.error(message)}
              onOpenSubagentSession={handleOpenSubagentSession}
              onPickOutputRoot={() =>
                selectTargetDirectory(t("conversation.export.pickOutputRoot"))
              }
              onReturnToParentSession={handleReturnToParentSession}
              onTurnSelect={handleUserTurnSelect}
              onTurnSelectionChange={handleTurnSelectionChange}
              parentBreadcrumb={activeParentBreadcrumb}
              columnMinWidth={appSettings.columnMinWidth}
              outputRoot={outputRoot}
              resultPreviewLineLimit={
                appSettings.conversations.resultPreviewLineLimit
              }
              selectedTurnDetail={selectedTurnDetail}
              selectedTurnId={selectedTurnId}
              selectedTurnIds={selectedTurnIds}
              session={sessionDetail}
              setOutputRoot={setOutputRoot}
              settledTx={settledTx}
              t={t}
              recordKind={currentRecordKind}
              translationSettings={appSettings.conversationTranslation}
              turns={visibleSessionTurns}
              visibility={contentVisibility}
            />
          </div>
        ) : null}
      </div>
    </ConversationShell>
  );
}

export function resolveConversationNavigationTarget(
  session: ConversationSessionDetail,
  target: ConversationNavigationTarget,
): {
  blockFound: boolean;
  blockId: string | null;
  cardType: ConversationSearchCardType | null;
  turnId: string;
} | null {
  const resolved = resolveTurnJumpTarget(session, {
    turn: parseTurnLocatorFromLegacy(target.turnId, null),
    block: target.blockId
      ? { kind: "block-id", blockId: target.blockId }
      : null,
  });
  if (!resolved) return null;
  return {
    blockFound: resolved.blockFound,
    blockId: resolved.blockFound ? resolved.blockId : null,
    cardType: resolved.blockFound ? resolved.cardType : null,
    turnId: resolved.turnId,
  };
}

export function ConversationShell({
  children,
  headerActions,
  onManualOpen,
  style,
  t,
  title,
  toolbar,
}: {
  children: ReactNode;
  headerActions?: ReactNode;
  onManualOpen: () => void;
  style?: CSSProperties;
  t: Translator;
  title: string;
  toolbar?: ReactNode;
}) {
  return (
    <WorkspacePageShell
      header={
        <PageHeader
          actions={headerActions}
          eyebrow={t("conversation.eyebrow")}
          icon={<AppWindow size={21} />}
          title={title}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      }
      style={style}
      toolbar={toolbar}
    >
      {children}
    </WorkspacePageShell>
  );
}

export { conversationContentTypesForTurns } from "../../components/conversations/conversationContentCardHelpers";

export function canonicalConversationAppName(
  appId: string,
  originalName?: string,
): string {
  const trimmed = originalName?.trim();
  if (trimmed) return trimmed;
  return resolveAppIdentity(appId)?.displayName ?? appId;
}

export function groupConversationSessionsByApp(
  adapters: ConversationAdapter[],
  sessions: ConversationSessionListItem[],
  recordKind?: ConversationRecordKind,
): ConversationAppSessionGroup[] {
  const sessionsByApp = new Map<string, ConversationSessionListItem[]>();
  for (const session of sessions) {
    const canonicalId = canonicalConversationAppId(session.adapter_id);
    const appSessions = sessionsByApp.get(canonicalId) ?? [];
    appSessions.push(session);
    sessionsByApp.set(canonicalId, appSessions);
  }

  const appMap = new Map<string, ConversationAppSummary>();
  for (const adapter of adapters) {
    const canonicalId = canonicalConversationAppId(adapter.id);
    if (!appMap.has(canonicalId)) {
      appMap.set(canonicalId, {
        appKind: resolveConversationAppKind(adapter.app_kind, canonicalId),
        id: canonicalId,
        name: canonicalConversationAppName(
          canonicalId,
          adapter.id === canonicalId ? adapter.name : undefined,
        ),
      });
    }
  }

  const groups: ConversationAppSessionGroup[] = [];
  for (const [appId, app] of appMap) {
    groups.push(createAppSessionGroup(app, sessionsByApp.get(appId) ?? []));
  }

  for (const [appId, appSessions] of sessionsByApp) {
    if (appMap.has(appId)) continue;
    const isWeb = appId.endsWith("-web");
    if (recordKind === "session" && isWeb) continue;
    if (recordKind === "web" && !isWeb) continue;
    groups.push(
      createAppSessionGroup(
        {
          appKind: resolveConversationAppKind(undefined, appId),
          id: appId,
          name: canonicalConversationAppName(appId),
        },
        appSessions,
      ),
    );
  }

  return groups;
}

function createAppSessionGroup(
  app: ConversationAppSummary,
  sessions: ConversationSessionListItem[],
): ConversationAppSessionGroup {
  return {
    app,
    projectGroups: groupConversationSessionsByProject(sessions),
    sessions,
    turnCount: sessions.reduce(
      (total, session) => total + session.turn_count,
      0,
    ),
  };
}

const NO_PROJECT_GROUP_KEY = "__assetiweave_no_project__";

export function groupConversationSessionsByProject(
  sessions: ConversationSessionListItem[],
): ConversationProjectSessionGroup[] {
  const groups: ConversationProjectSessionGroup[] = [];
  const groupByKey = new Map<string, ConversationProjectSessionGroup>();

  for (const session of sessions) {
    const projectPath = normalizedProjectPath(session);
    const key = projectPath ?? NO_PROJECT_GROUP_KEY;
    let group = groupByKey.get(key);
    if (!group) {
      group = {
        key,
        projectPath,
        sessions: [],
        turnCount: 0,
      };
      groupByKey.set(key, group);
      groups.push(group);
    }

    group.sessions.push(session);
    group.turnCount += session.turn_count;
  }

  return groups;
}

function normalizedProjectPath(session: ConversationSessionListItem) {
  const projectPath = session.project_path?.trim() || session.last_cwd?.trim();
  return projectPath ? projectPath : null;
}

function sortConversationSessions(
  sessions: ConversationSessionListItem[],
  sortBy: ConversationSessionSortBy,
  sortDirection: "asc" | "desc",
) {
  return [...sessions].sort((left, right) => {
    const direction = sortDirection === "asc" ? 1 : -1;
    let primary = 0;

    if (sortBy === "started") {
      primary = compareOptionalDate(left.started_at, right.started_at);
    } else if (sortBy === "title") {
      primary = left.title.localeCompare(right.title);
    } else if (sortBy === "turn-count") {
      primary = left.turn_count - right.turn_count;
    } else {
      primary = compareOptionalDate(left.updated_at, right.updated_at);
    }

    if (primary !== 0) {
      return primary * direction;
    }

    return (
      left.title.localeCompare(right.title) || left.id.localeCompare(right.id)
    );
  });
}

function sortConversationTurns(
  turns: ConversationTurnDetail[],
  sortBy: ConversationTurnSortBy,
  sortDirection: "asc" | "desc",
) {
  return [...turns].sort((left, right) => {
    const direction = sortDirection === "asc" ? 1 : -1;
    let primary = 0;

    if (sortBy === "title") {
      primary = (conversationTurnTitle(left) ?? "").localeCompare(
        conversationTurnTitle(right) ?? "",
      );
    } else if (sortBy === "updated") {
      primary = compareOptionalDate(
        left.turn.started_at,
        right.turn.started_at,
      );
    } else {
      primary = left.turn.turn_index - right.turn.turn_index;
    }

    if (primary !== 0) {
      return primary * direction;
    }

    return left.turn.id.localeCompare(right.turn.id);
  });
}

function compareOptionalDate(
  left: string | null | undefined,
  right: string | null | undefined,
) {
  const leftTime = left ? Date.parse(left) : 0;
  const rightTime = right ? Date.parse(right) : 0;
  return leftTime - rightTime;
}

function conversationSearchCardKinds(result: ConversationSearchResult) {
  const dynamicKinds = [
    ...Object.keys(result.content_type_counts ?? {}),
    ...result.hits.map((hit) => hit.card_type),
  ].filter((kind) => kind !== "prompt");
  return [...new Set(dynamicKinds)].sort((left, right) =>
    left.localeCompare(right),
  );
}

function resolveConversationAppKind(
  explicitAppKind: string | null | undefined,
  canonicalId: string,
): string {
  for (const candidate of [explicitAppKind, canonicalId]) {
    const identity = resolveAppIdentity(candidate);
    if (identity) return identity.id;
  }
  const normalizedExplicit = normalizeAppKind(explicitAppKind);
  if (normalizedExplicit) return normalizedExplicit;
  const normalizedId = normalizeAppKind(canonicalId);
  return normalizedId || "custom";
}

function getTurnModelTags(
  resolvedModelTags: Record<string, ModelTagDefinition[]> | undefined,
  model: string | null | undefined,
): readonly ModelTagDefinition[] {
  return resolvedModelTags?.[model?.trim() ?? ""] ?? [];
}

export function SessionTurnWorkspace({
  activeHighlight,
  adapterVersion = "unknown",
  columnMinWidth = DEFAULT_COLUMN_MIN_WIDTH,
  contentCardColors,
  hasInFlightTurnJump = false,
  onClearSidebarFiltersForTurnRef,
  onCopyError,
  onExpandRailTurnRef,
  onExport,
  onOpenSubagentSession,
  onPickOutputRoot,
  onReturnToParentSession,
  active = true,
  onTurnSelect,
  onTurnSelectionChange,
  outputRoot,
  parentBreadcrumb,
  recordKind = "session",
  resultPreviewLineLimit = DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  selectedTurnDetail,
  selectedTurnId,
  selectedTurnIds,
  session,
  setOutputRoot,
  settledTx = null,
  t,
  translationSettings,
  turns,
  visibility,
}: {
  active?: boolean;
  activeHighlight?: ActiveJumpHighlight | null;
  adapterVersion?: string;
  columnMinWidth?: number;
  contentCardColors: ConversationContentCardColorSettings;
  hasInFlightTurnJump?: boolean;
  onClearSidebarFiltersForTurnRef?: {
    current: ((turnDetail: ConversationTurnDetail) => void) | null;
  };
  onExpandRailTurnRef?: { current: ((turnId: string) => void) | null };
  onExport: () => void;
  onCopyError?: (message: string) => void;
  onOpenSubagentSession?: (target: SubagentSessionTarget) => void;
  onPickOutputRoot: () => Promise<string | null>;
  onReturnToParentSession?: (breadcrumb: ParentSessionBreadcrumb) => void;
  onTurnSelect: (turnId: string) => void;
  onTurnSelectionChange: (turnId: string, checked: boolean) => void;
  outputRoot: string;
  parentBreadcrumb?: ParentSessionBreadcrumb | null;
  recordKind?: ConversationRecordKind;
  resultPreviewLineLimit?: number;
  selectedTurnDetail: ConversationTurnDetail | null;
  selectedTurnId: string | null;
  selectedTurnIds: Set<string>;
  session: ConversationSessionDetail | null;
  setOutputRoot: (value: string) => void;
  settledTx?: TurnJumpTransaction | null;
  t: Translator;
  translationSettings?: ResolvedConversationTranslationSettings;
  turns: ConversationTurnDetail[];
  visibility: ConversationContentVisibility;
}) {
  const [turnListCollapsed, setTurnListCollapsed] = useState(false);
  const [hiddenSystemSessionId, setHiddenSystemSessionId] = useState<
    string | null
  >(null);
  const [selectedSidebarTagState, setSidebarTagFilter] = useState<{
    sessionId: string;
    tagId: string;
  } | null>(null);
  const currentSessionId = session?.session.id ?? null;
  const hideSystemTurns =
    currentSessionId != null && hiddenSystemSessionId === currentSessionId;
  const turnListScrollRef = useRef<HTMLDivElement>(null);
  const turnListVirtualRef = useRef<VirtualizedCollectionHandle | null>(null);
  const hasSystemTurns = useMemo(
    () => turns.some((item) => item.turn.prompt_kind === "system"),
    [turns],
  );
  const systemFilterActive = hideSystemTurns && hasSystemTurns;
  const systemFilteredTurns = useMemo(
    () =>
      systemFilterActive
        ? turns.filter((item) => item.turn.prompt_kind !== "system")
        : turns,
    [systemFilterActive, turns],
  );
  const resolvedModelTags = session?.resolved_model_tags;
  const sidebarTagEntries = useMemo(() => {
    const resolved = resolvedModelTags ?? {};
    const orderedTags = new Map<string, string>();
    for (const tags of Object.values(resolved)) {
      for (const tag of tags) {
        if (!orderedTags.has(tag.id)) orderedTags.set(tag.id, tag.name);
      }
    }
    const counts = new Map<string, number>();
    for (const item of systemFilteredTurns) {
      const tags = getTurnModelTags(resolved, item.turn.model);
      for (const tag of tags) {
        counts.set(tag.id, (counts.get(tag.id) ?? 0) + 1);
      }
    }
    const entries: { id: string; name: string; count: number }[] = [];
    for (const [id, name] of orderedTags) {
      const count = counts.get(id) ?? 0;
      if (count > 0) entries.push({ id, name, count });
    }
    return entries;
  }, [resolvedModelTags, systemFilteredTurns]);
  // 选中态严格绑定当前会话，且标签消失后自动回落 `all`，避免跨会话残留。
  const selectedSidebarTagId =
    selectedSidebarTagState?.sessionId === currentSessionId &&
    sidebarTagEntries.some(
      (entry) => entry.id === selectedSidebarTagState.tagId,
    )
      ? selectedSidebarTagState.tagId
      : "all";
  const tagFilterActive = selectedSidebarTagId !== "all";
  const displayedTurns = useMemo(
    () =>
      tagFilterActive
        ? systemFilteredTurns.filter((item) =>
            getTurnModelTags(resolvedModelTags, item.turn.model).some(
              (tag) => tag.id === selectedSidebarTagId,
            ),
          )
        : systemFilteredTurns,
    [
      resolvedModelTags,
      selectedSidebarTagId,
      systemFilteredTurns,
      tagFilterActive,
    ],
  );
  const clearSidebarFiltersForTurn = useCallback(
    (targetTurn: ConversationTurnDetail) => {
      if (targetTurn.turn.prompt_kind === "system") {
        setHiddenSystemSessionId(null);
      }
      if (selectedSidebarTagId !== "all") {
        const targetTags = getTurnModelTags(
          resolvedModelTags,
          targetTurn.turn.model,
        );
        if (!targetTags.some((tag) => tag.id === selectedSidebarTagId)) {
          setSidebarTagFilter(null);
        }
      }
    },
    [resolvedModelTags, selectedSidebarTagId],
  );
  useEffect(() => {
    if (!onClearSidebarFiltersForTurnRef) return;
    onClearSidebarFiltersForTurnRef.current = clearSidebarFiltersForTurn;
    return () => {
      if (
        onClearSidebarFiltersForTurnRef.current === clearSidebarFiltersForTurn
      ) {
        onClearSidebarFiltersForTurnRef.current = null;
      }
    };
  }, [clearSidebarFiltersForTurn, onClearSidebarFiltersForTurnRef]);
  const lastHandledSettledTxIdRef = useRef<number | null>(null);
  useEffect(() => {
    if (
      settledTx &&
      settledTx.resolvedSessionId === currentSessionId &&
      settledTx.resolvedTurnId &&
      settledTx.txId !== lastHandledSettledTxIdRef.current
    ) {
      lastHandledSettledTxIdRef.current = settledTx.txId;
      const targetTurn = turns.find(
        (item) => item.turn.id === settledTx.resolvedTurnId,
      );
      if (targetTurn) {
        clearSidebarFiltersForTurn(targetTurn);
      }
      return;
    }
    if (hasInFlightTurnJump) return;
    if (
      (!systemFilterActive && !tagFilterActive) ||
      displayedTurns.length === 0
    )
      return;
    const stillVisible =
      selectedTurnId != null &&
      displayedTurns.some((item) => item.turn.id === selectedTurnId);
    if (!stillVisible) {
      onTurnSelect(displayedTurns[0]!.turn.id);
    }
  }, [
    clearSidebarFiltersForTurn,
    currentSessionId,
    displayedTurns,
    hasInFlightTurnJump,
    onTurnSelect,
    selectedTurnId,
    settledTx,
    systemFilterActive,
    tagFilterActive,
    turns,
  ]);
  const selectedTurnIndex = selectedTurnId
    ? displayedTurns.findIndex((item) => item.turn.id === selectedTurnId)
    : -1;
  const selectedTurnListKey =
    selectedTurnId && selectedTurnIndex >= 0
      ? `${selectedTurnId}:${selectedTurnIndex}`
      : null;
  const scrolledTurnTxIdRef = useRef<number | null>(null);
  useEffect(() => {
    if (!settledTx || !selectedTurnListKey) return;
    if (scrolledTurnTxIdRef.current === settledTx.txId) return;
    if (settledTx.resolvedSessionId !== currentSessionId) return;
    if (settledTx.resolvedTurnId !== selectedTurnId) return;

    let cancelled = false;
    let interrupted = false;
    let attempts = 0;
    let pendingFrame: number | null = null;
    const MAX_ATTEMPTS = 4;
    const scrollElement = turnListScrollRef.current;

    const handleInterrupt = () => {
      interrupted = true;
      if (pendingFrame !== null) {
        window.cancelAnimationFrame(pendingFrame);
        pendingFrame = null;
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (
        event.key === "ArrowUp" ||
        event.key === "ArrowDown" ||
        event.key === "PageUp" ||
        event.key === "PageDown" ||
        event.key === "Home" ||
        event.key === "End" ||
        event.key === " " ||
        event.key === "Spacebar"
      ) {
        handleInterrupt();
      }
    };

    if (scrollElement) {
      scrollElement.addEventListener("wheel", handleInterrupt, {
        passive: true,
      });
      scrollElement.addEventListener("touchstart", handleInterrupt, {
        passive: true,
      });
      scrollElement.addEventListener("pointerdown", handleInterrupt, {
        passive: true,
      });
      scrollElement.addEventListener("keydown", handleKeyDown);
    }

    const scheduleRealign = () => {
      if (cancelled || interrupted) return;
      pendingFrame = window.requestAnimationFrame(() => {
        pendingFrame = null;
        if (cancelled || interrupted) return;
        turnListVirtualRef.current?.scrollToKey(selectedTurnListKey, {
          align: "center",
          behavior: "auto",
        });
      });
    };

    const attemptScroll = () => {
      if (cancelled || interrupted) return;
      const didScroll = Boolean(
        turnListVirtualRef.current?.scrollToKey(selectedTurnListKey, {
          align: "center",
          behavior: "auto",
        }),
      );
      if (didScroll) {
        scrolledTurnTxIdRef.current = settledTx.txId;
        scheduleRealign();
        return;
      }
      attempts += 1;
      if (attempts >= MAX_ATTEMPTS) return;
      pendingFrame = window.requestAnimationFrame(() => {
        pendingFrame = null;
        attemptScroll();
      });
    };

    attemptScroll();

    return () => {
      cancelled = true;
      if (pendingFrame !== null) {
        window.cancelAnimationFrame(pendingFrame);
        pendingFrame = null;
      }
      if (scrollElement) {
        scrollElement.removeEventListener("wheel", handleInterrupt);
        scrollElement.removeEventListener("touchstart", handleInterrupt);
        scrollElement.removeEventListener("pointerdown", handleInterrupt);
        scrollElement.removeEventListener("keydown", handleKeyDown);
      }
    };
  }, [currentSessionId, selectedTurnId, selectedTurnListKey, settledTx]);
  const toggleTurnList = useCallback(() => {
    setTurnListCollapsed((current) => !current);
  }, []);
  const turnListToggle = (
    <TurnListToggleButton
      collapsed={turnListCollapsed}
      onClick={toggleTurnList}
      t={t}
    />
  );
  const systemFilterToggle = hasSystemTurns ? (
    <PillTabs
      activeId={systemFilterActive ? "hide" : "all"}
      ariaLabel={t("conversation.turnSidebar.filterAria")}
      items={[
        { id: "all", label: t("conversation.turnSidebar.filterAll") },
        { id: "hide", label: t("conversation.turnSidebar.hideSystem") },
      ]}
      onSelect={(id) =>
        setHiddenSystemSessionId(id === "hide" ? currentSessionId : null)
      }
      size="sm"
    />
  ) : null;
  const [railExpandedTurnId, setRailExpandedTurnId] = useState<string | null>(
    null,
  );
  useEffect(() => {
    if (!onExpandRailTurnRef) return;
    onExpandRailTurnRef.current = setRailExpandedTurnId;
    return () => {
      if (onExpandRailTurnRef.current === setRailExpandedTurnId) {
        onExpandRailTurnRef.current = null;
      }
    };
  }, [onExpandRailTurnRef]);

  const handleRailSubagentOpen = useCallback(
    (portal: SubagentDispatchPortalViewModel, turn: ConversationTurnRecord) => {
      // 历史锚点可能只有 external_id，没有可用子会话主键：保持可见但不可跳转。
      if (portal.unresolved || !portal.childSessionId) return;
      onOpenSubagentSession?.({
        agentRole: portal.agentRole ?? null,
        childSessionId: portal.childSessionId,
        parentSessionId: session?.session.id ?? "",
        parentTurnId: turn.id,
        parentTurnIndex: turn.turn_index ?? 0,
      });
    },
    [onOpenSubagentSession, session?.session.id],
  );

  const previewPanel = (
    <section className="h-full min-h-0 min-w-0">
      {session && selectedTurnDetail ? (
        <TurnPreview
          key={`${session.session.id}:${selectedTurnDetail.turn.id}`}
          active={active}
          activeHighlight={activeHighlight}
          adapterVersion={adapterVersion}
          contentCardColors={contentCardColors}
          onExport={onExport}
          onCopyError={onCopyError}
          onOpenSubagent={handleRailSubagentOpen}
          onPickOutputRoot={onPickOutputRoot}
          onReturnToParentSession={onReturnToParentSession}
          outputRoot={outputRoot}
          parentBreadcrumb={parentBreadcrumb}
          recordKind={recordKind}
          resultPreviewLineLimit={resultPreviewLineLimit}
          session={session}
          setOutputRoot={setOutputRoot}
          t={t}
          translationSettings={translationSettings}
          turnDetail={selectedTurnDetail}
          turnListToggle={turnListCollapsed ? turnListToggle : undefined}
          visibility={visibility}
        />
      ) : session ? (
        <ConversationSelectionState
          label={t("conversation.turn.noSelection")}
        />
      ) : (
        <ConversationPreviewLoadingState
          label={t("conversation.turn.previewLoading")}
        />
      )}
    </section>
  );

  if (turnListCollapsed) {
    return (
      <section className="conversation-readable conversation-surface min-h-0 flex-1 overflow-hidden rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]">
        {previewPanel}
      </section>
    );
  }

  return (
    <ResizableColumns
      ariaLabel={t("layout.resizeColumns")}
      className="conversation-readable conversation-surface h-full min-h-0 flex-1 rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]"
      columns={[
        { defaultWeight: 0.42 },
        { defaultWeight: 1.58, minWidthScale: 1.35 },
      ]}
      handleClassName="max-[920px]:hidden"
      minimumWidth={columnMinWidth}
      responsiveClassName="max-[920px]:w-full max-[920px]:grid-cols-1"
      scrollBarLabel={t("layout.scrollColumns")}
      scrollLeftLabel={t("layout.scrollColumnsLeft")}
      scrollRightLabel={t("layout.scrollColumnsRight")}
      storageKey="assetiweave.conversationDetailColumns.v1"
    >
      <ColumnPanel
        actions={
          <>
            {systemFilterToggle}
            {turnListToggle}
          </>
        }
        badge={
          session ? (
            <SessionShortIdChip
              sessionId={session.session.id}
              shortId={session.short_id}
              t={t}
            />
          ) : null
        }
        className="max-[920px]:border-r-0 max-[920px]:border-b"
        title={t("conversation.column.turns")}
        icon={<Layers3 size={16} />}
        scrollRef={turnListScrollRef}
        subheader={
          session && sidebarTagEntries.length > 0 ? (
            <SessionTurnSidebarTagFilter
              entries={sidebarTagEntries}
              onSelect={(id) =>
                setSidebarTagFilter(
                  id === "all"
                    ? null
                    : { sessionId: session.session.id, tagId: id },
                )
              }
              selectedId={selectedSidebarTagId}
              t={t}
              totalCount={systemFilteredTurns.length}
            />
          ) : null
        }
      >
        {!session ? (
          <ConversationLoadingState label={t("conversation.session.loading")} />
        ) : session.turns.length === 0 ? (
          <EmptyPanel>{t("conversation.turn.empty")}</EmptyPanel>
        ) : turns.length === 0 ? (
          <EmptyPanel>{t("conversation.turn.emptyForSearch")}</EmptyPanel>
        ) : displayedTurns.length === 0 ? (
          <EmptyPanel>
            {tagFilterActive
              ? t("conversation.turn.emptyForModelTagFilter")
              : t("conversation.turn.emptyForSystemFilter")}
          </EmptyPanel>
        ) : (
          <RenderActivityProvider scrollElementRef={turnListScrollRef}>
            <VirtualizedCollection
              contentVisibilityContainmentEnabled={
                renderingFlags.contentVisibilityContainment
              }
              deferredRenderingEnabled={
                renderingFlags.deferredSkeletonRendering &&
                displayedTurns.length >= 12
              }
              eagerKeys={
                selectedTurnListKey ? new Set([selectedTurnListKey]) : undefined
              }
              enabled={renderingFlags.conversationListVirtualization}
              estimateSize={192}
              fallback={() => <TurnListItemSkeleton />}
              getItemKey={(item, index) => `${item.turn.id}:${index}`}
              gap={0}
              items={displayedTurns}
              minItems={VIRTUALIZATION_MIN_ITEMS}
              pinnedKeys={
                selectedTurnListKey ? new Set([selectedTurnListKey]) : undefined
              }
              ref={turnListVirtualRef}
              renderItem={(item) => (
                <TurnListItem
                  index={item.turn.turn_index + 1}
                  modelTags={getTurnModelTags(
                    resolvedModelTags,
                    item.turn.model,
                  )}
                  onOpenSubagent={handleRailSubagentOpen}
                  onSelect={() => {
                    onTurnSelect(item.turn.id);
                    setRailExpandedTurnId(item.turn.id);
                  }}
                  onSelectionChange={(checked) =>
                    onTurnSelectionChange(item.turn.id, checked)
                  }
                  onToggleRail={() =>
                    setRailExpandedTurnId((current) =>
                      current === item.turn.id ? null : item.turn.id,
                    )
                  }
                  railExpanded={railExpandedTurnId === item.turn.id}
                  selected={item.turn.id === selectedTurnId}
                  selectedForExport={selectedTurnIds.has(item.turn.id)}
                  t={t}
                  turnDetail={item}
                />
              )}
              scrollElementRef={turnListScrollRef}
              size="compact"
            />
          </RenderActivityProvider>
        )}
      </ColumnPanel>
      {previewPanel}
    </ResizableColumns>
  );
}

function TurnListItemSkeleton() {
  return (
    <div
      aria-hidden="true"
      className="conversation-row grid h-48 animate-pulse gap-3 px-4 py-4"
    >
      <div className="h-4 w-3/4 rounded bg-theme-control" />
      <div className="h-3 w-full rounded bg-theme-control/75" />
      <div className="h-3 w-2/3 rounded bg-theme-control/60" />
    </div>
  );
}

export function ConversationSelectionState({ label }: { label: string }) {
  return (
    <div aria-live="polite" className="conversation-selection-state">
      <div className="conversation-selection-state-content">
        <span aria-hidden="true" className="conversation-selection-orb">
          <Layers3 size={25} />
        </span>
        <p className="max-w-sm text-center text-body-sm font-semibold leading-6 text-on-surface">
          {label}
        </p>
      </div>
    </div>
  );
}

function TurnListToggleButton({
  collapsed,
  onClick,
  t,
}: {
  collapsed: boolean;
  onClick: () => void;
  t: Translator;
}) {
  const label = t(
    collapsed
      ? "conversation.turnSidebar.expand"
      : "conversation.turnSidebar.collapse",
  );

  return (
    <button
      aria-expanded={!collapsed}
      aria-label={label}
      className={iconButtonRecipe({
        className:
          "size-8 shrink-0 border border-theme-control-border bg-theme-control text-on-surface-variant shadow-[var(--theme-shadow-control-inset)]",
      })}
      onClick={onClick}
      title={label}
      type="button"
    >
      {collapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
    </button>
  );
}

function TurnListItem({
  index,
  modelTags,
  onOpenSubagent,
  onSelect,
  onSelectionChange,
  onToggleRail,
  railExpanded,
  selected,
  selectedForExport,
  t,
  turnDetail,
}: {
  index?: number;
  modelTags: readonly ModelTagDefinition[];
  onOpenSubagent: (
    portal: SubagentDispatchPortal,
    turn: ConversationTurnRecord,
  ) => void;
  onSelect: () => void;
  onSelectionChange: (checked: boolean) => void;
  onToggleRail: () => void;
  railExpanded: boolean;
  selected: boolean;
  selectedForExport: boolean;
  t: Translator;
  turnDetail: ConversationTurnDetail;
}) {
  const turn = turnDetail.turn;
  const isSystemTurn = turn.prompt_kind === "system";
  const title =
    conversationTurnTitle(turnDetail) ??
    t("conversation.markdown.untitledTurn");
  const answerPreview =
    conversationTurnPreview(turnDetail) ?? t("conversation.markdown.empty");
  const subagents = useMemo(
    () => collectSubagentPortals(turnDetail),
    [turnDetail],
  );
  const hasSubagents = subagents.length > 0;

  return (
    <article
      className={`conversation-row flex min-h-48 flex-col overflow-hidden ${selected ? "text-on-surface" : ""}`}
      data-conversation-turn-row-id={turn.id}
      data-selected={selected}
    >
      <div className="grid min-h-0 flex-1 grid-cols-[auto_minmax(0,1fr)]">
        <label className="flex px-4 py-3 pr-3">
          <input
            aria-label={t("conversation.turn.selectForExport", { title })}
            checked={selectedForExport}
            className="mt-1 size-4 rounded border-theme-control-border bg-theme-control [accent-color:rgb(var(--color-primary-strong))]"
            onChange={(event) => onSelectionChange(event.target.checked)}
            type="checkbox"
          />
        </label>
        <button
          aria-label={t("conversation.turn.select", { title })}
          className="flex min-h-0 min-w-0 flex-col overflow-hidden py-3 pr-4 text-left"
          onClick={onSelect}
          type="button"
        >
          <div className="flex min-w-0 items-start justify-between gap-3">
            <TruncatedText
              as="h3"
              className={`min-w-0 break-words text-body-sm font-semibold ${
                isSystemTurn ? "text-on-surface-variant" : "text-on-surface"
              }`}
              lines={2}
              tooltip={title}
            >
              {typeof index === "number" ? (
                <span className="mr-1.5 inline-flex items-center justify-center rounded-full bg-theme-control px-1.5 py-0.5 font-mono text-code-xs font-semibold text-on-surface-muted align-middle">
                  #{index}
                </span>
              ) : null}
              {isSystemTurn ? (
                <span className="mr-1.5 inline-flex items-center rounded-full border border-theme-card-border/70 bg-theme-control/55 px-1.5 py-0.5 text-code-xs font-medium text-on-surface-variant align-middle">
                  {t("conversation.turn.systemBadge")}
                </span>
              ) : null}
              {modelTags.length > 0 ? (
                <span className="mr-1.5 inline-flex align-middle">
                  <ModelTagBadgeGroup
                    maxVisible={2}
                    size="xs"
                    t={t}
                    tags={modelTags}
                  />
                </span>
              ) : null}
              {title}
            </TruncatedText>
            {hasSubagents ? (
              <span
                aria-expanded={railExpanded}
                aria-label={t("conversation.turn.railToggleSubagents", {
                  count: subagents.length,
                })}
                className="inline-flex shrink-0 items-center gap-1 rounded-full bg-theme-control px-2 py-1 text-code-sm text-on-surface-muted"
                onClick={(event) => {
                  event.stopPropagation();
                  onToggleRail();
                }}
                role="button"
                tabIndex={0}
              >
                {t("conversation.turn.childCount", {
                  count: subagents.length,
                })}
                <ChevronRight
                  className={`size-3 transition-transform ${
                    railExpanded ? "rotate-90" : ""
                  }`}
                />
              </span>
            ) : null}
          </div>
          <TruncatedText
            as="p"
            className="mt-2 text-body-sm text-on-surface-variant"
            lines={2}
          >
            {answerPreview}
          </TruncatedText>
        </button>
      </div>
      {railExpanded && hasSubagents ? (
        <div className="px-4 pb-3 pl-11">
          <SubagentChipList
            className=""
            onOpen={(portal) => onOpenSubagent(portal, turn)}
            portals={subagents}
            t={t}
          />
        </div>
      ) : null}
    </article>
  );
}

export function TurnPreview({
  active = true,
  activeHighlight,
  adapterVersion = "unknown",
  contentCardColors,
  onExport,
  onCopyError,
  onOpenSubagent,
  onPickOutputRoot,
  onReturnToParentSession,
  outputRoot,
  parentBreadcrumb,
  recordKind = "session",
  resultPreviewLineLimit,
  session,
  setOutputRoot,
  t,
  translationSettings,
  turnDetail,
  turnListToggle,
  visibility = DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
}: {
  active?: boolean;
  activeHighlight?: ActiveJumpHighlight | null;
  adapterVersion?: string;
  contentCardColors?: ConversationContentCardColorSettings;
  onExport?: () => void;
  onCopyError?: (message: string) => void;
  onOpenSubagent?: (
    portal: SubagentDispatchPortalViewModel,
    turn: ConversationTurnRecord,
  ) => void;
  onPickOutputRoot?: () => Promise<string | null>;
  onReturnToParentSession?: (breadcrumb: ParentSessionBreadcrumb) => void;
  outputRoot?: string;
  parentBreadcrumb?: ParentSessionBreadcrumb | null;
  recordKind?: ConversationRecordKind;
  resultPreviewLineLimit?: number;
  session: ConversationSessionDetail;
  setOutputRoot?: (value: string) => void;
  t: Translator;
  translationSettings?: ResolvedConversationTranslationSettings;
  turnDetail: ConversationTurnDetail;
  turnListToggle?: ReactNode;
  visibility?: ConversationContentVisibility;
}) {
  const title =
    conversationTurnTitle(turnDetail) ??
    t("conversation.markdown.untitledTurn");
  const turnModelTags = getTurnModelTags(
    session.resolved_model_tags,
    turnDetail.turn.model,
  );
  const [commandProjections, setCommandProjections] = useState<
    ConversationCommandProjection[]
  >([]);
  const requestedProjectionPartIdsRef = useRef(new Set<string>());
  const commandPartById = useMemo(
    () =>
      new Map(
        turnDetail.parts.flatMap((part) =>
          part.command?.trim() ? [[part.id, part] as const] : [],
        ),
      ),
    [turnDetail.parts],
  );
  const activeBlockId =
    activeHighlight &&
    activeHighlight.sessionId === session.session.id &&
    activeHighlight.turnId === turnDetail.turn.id
      ? activeHighlight.blockId
      : null;
  const previewScrollRef = useRef<HTMLDivElement>(null);
  const previewContentRef = useRef<HTMLDivElement>(null);
  const presentation = useMemo(
    () => buildConversationTurnPresentation(turnDetail, commandProjections),
    [commandProjections, turnDetail],
  );
  const contentController = useConversationContentController({
    blocks: presentation ? collectConversationTurnBlocks([presentation]) : [],
    onCopyError,
    onTranslationError: onCopyError,
    recordKind,
    scopeKey: turnDetail.turn.id,
    t,
    translationSettings: translationSettings ?? DEFAULT_TRANSLATION_SETTINGS,
  });

  const handleCommandPartsVisible = useCallback(
    (partIds: string[]) => {
      const parts = partIds.flatMap((partId) => {
        if (requestedProjectionPartIdsRef.current.has(partId)) return [];
        const part = commandPartById.get(partId);
        if (!part?.command?.trim()) return [];
        requestedProjectionPartIdsRef.current.add(partId);
        return [
          { partId, command: part.command, commandLabel: part.command_label },
        ];
      });
      if (parts.length === 0) return;
      void projectConversationCommandParts({
        adapterId: session.session.adapter_id,
        adapterVersion,
        parts,
      })
        .then((projections) => {
          setCommandProjections((current) => {
            const merged = new Map(
              current.map((projection) => [projection.part_id, projection]),
            );
            projections.forEach((projection) =>
              merged.set(projection.part_id, projection),
            );
            return [...merged.values()];
          });
        })
        .catch((error) => {
          onCopyError?.(
            t("conversation.content.projectionFailed", {
              message: errorMessage(error),
            }),
          );
        });
    },
    [
      adapterVersion,
      commandPartById,
      onCopyError,
      session.session.adapter_id,
      t,
    ],
  );

  useTurnPreviewScrollConvergence({
    active,
    contentRef: previewContentRef,
    scrollContainerRef: previewScrollRef,
    targetDomId: activeBlockId ? conversationCardDomId(activeBlockId) : null,
    txId:
      activeHighlight &&
      activeHighlight.sessionId === session.session.id &&
      activeHighlight.turnId === turnDetail.turn.id
        ? activeHighlight.txId
        : null,
  });

  return (
    <div className="conversation-readable flex h-full min-h-0 flex-col">
      <header className="conversation-section-header flex shrink-0 items-center justify-between gap-3 px-4 py-2.5">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          {turnListToggle}
          {parentBreadcrumb && onReturnToParentSession ? (
            <Button
              aria-label={
                parentBreadcrumb.parentTurnNumber === undefined
                  ? t("conversation.subagent.backToParent", {
                      id: parentBreadcrumb.parentShortId,
                    })
                  : t("conversation.subagent.backToParentTurn", {
                      id: parentBreadcrumb.parentShortId,
                      turn: parentBreadcrumb.parentTurnNumber,
                    })
              }
              className="h-8 shrink-0 gap-1.5 rounded-full border border-primary/30 bg-theme-control/70 px-3 text-code-sm text-primary hover:bg-primary/10"
              onClick={() => onReturnToParentSession(parentBreadcrumb)}
              size="sm"
              type="button"
              variant="outline"
            >
              <ArrowLeft aria-hidden="true" className="size-3.5" />
              <span>
                {parentBreadcrumb.parentTurnNumber === undefined
                  ? t("conversation.subagent.backToParent", {
                      id: parentBreadcrumb.parentShortId,
                    })
                  : t("conversation.subagent.backToParentTurn", {
                      id: parentBreadcrumb.parentShortId,
                      turn: parentBreadcrumb.parentTurnNumber,
                    })}
              </span>
            </Button>
          ) : null}
          {parentBreadcrumb?.agentRole ? (
            <Badge
              className="shrink-0 px-2.5 py-0.5 text-xs normal-case tracking-normal"
              tone="primary"
            >
              {parentBreadcrumb.agentRole}
            </Badge>
          ) : null}
          <div className="flex min-w-0 items-center gap-2">
            <TruncatedText
              as="h2"
              className="text-body-sm font-semibold text-on-surface"
              tooltip={
                session.session.title || t("conversation.session.untitled")
              }
            >
              {session.session.title || t("conversation.session.untitled")}
            </TruncatedText>
            {recordKind !== "web" &&
            (session.session.project_path || session.session.last_cwd) ? (
              <TruncatedText
                className="hidden font-mono text-code-xs text-on-surface-muted sm:inline-block"
                inline
              >
                {abbreviateHomePath(
                  session.session.project_path ||
                    session.session.last_cwd ||
                    "",
                )}
              </TruncatedText>
            ) : null}
          </div>
        </div>
      </header>
      <RenderSafeScrollSurface
        active={active}
        aria-label={title}
        className="min-h-0 flex-1"
        ref={previewScrollRef}
        scrollRole="primary"
        tabIndex={0}
      >
        <RenderActivityProvider scrollElementRef={previewScrollRef}>
          <div
            className="render-safe-scroll-content px-5 py-5"
            ref={previewContentRef}
          >
            {presentation ? (
              <ConversationTurn
                key={turnDetail.turn.id}
                activeBlockId={activeBlockId}
                colors={contentCardColors}
                controller={contentController}
                modelTags={turnModelTags}
                onCommandPartsVisible={handleCommandPartsVisible}
                onCopyError={onCopyError}
                onOpenSubagent={onOpenSubagent}
                presentation={presentation}
                recordKind={recordKind}
                resultPreviewLineLimit={resultPreviewLineLimit}
                t={t}
                translationSettings={translationSettings}
                turnDetail={turnDetail}
                visibility={visibility}
              />
            ) : null}
          </div>
        </RenderActivityProvider>
      </RenderSafeScrollSurface>
    </div>
  );
}

export function preferredConversationTurnId(
  turns: ConversationTurnDetail[],
  currentTurnId: string | null,
) {
  const current = currentTurnId
    ? turns.find((turnDetail) => turnDetail.turn.id === currentTurnId)
    : null;
  if (current && current.parts.length > 0) return current.turn.id;
  const firstWithContent = turns.find(
    (turnDetail) => turnDetail.parts.length > 0,
  );
  if (firstWithContent) return firstWithContent.turn.id;
  return current?.turn.id ?? turns[0]?.turn.id ?? null;
}

function errorMessage(error: unknown) {
  return formatErrorMessage(error);
}

/** 同步任务的终态：挂载时已处于这些状态的任务视为“历史已完成”，不再触发目录刷新。 */
function isTerminalConversationSyncStatus(status?: string | null): boolean {
  return (
    status === "completed" ||
    status === "partial_success" ||
    status === "failed" ||
    status === "cancelled"
  );
}
