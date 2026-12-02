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
  ArrowDownWideNarrow,
  ArrowLeft,
  ChevronRight,
  Download,
  Layers3,
  PackageCheck,
  PanelLeftClose,
  PanelLeftOpen,
  RefreshCw,
  Settings,
} from "lucide-react";
import {
  DataToolbar,
  DebouncedToolbarSearch,
  ToolbarActionButton,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
  ToolbarTextButton,
} from "../../components/common/DataToolbar";
import { PageMetrics } from "../../components/common/PageMetrics";
import { PillTabs } from "../../components/common/PillTabs";
import {
  RenderActivityProvider,
  RenderSafeScrollSurface,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
} from "../../components/common/rendering";
import type { NotificationMessage } from "../../components/notifications/NotificationBanner";
import {
  conversationCardColor,
  conversationCardLabel,
  conversationCardDomId,
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentType,
  type ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import {
  buildConversationTurnPresentation,
  collectConversationTurnBlocks,
  ConversationTurn,
} from "../../components/conversations/ConversationTurn";
import { SubagentChipList } from "../../components/conversations/ConversationTurnRail";
import {
  collectSubagentPortals,
  mainConversationTurns,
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
  conversationCardPresentationKind,
  isRedundantConversationCardKind,
  useConversationCardKindRegistry,
} from "../../components/conversations/ConversationCardKindRegistry";
import { ConversationContentFilter } from "../../components/conversations/ConversationToolbarControls";
import { SessionShortIdChip } from "../../components/conversations/SessionShortIdChip";
import { ModelTagBadgeGroup } from "../../components/conversations/ModelTagBadge";
import { ModelTagFilterDropdown } from "../../components/conversations/ModelTagFilterDropdown";
import { SessionTurnSidebarTagFilter } from "../../components/conversations/SessionTurnSidebarTagFilter";
import { ConversationImportDialog } from "../../components/conversations/ConversationImportDialog";
import { ConversationExportDialog } from "../../components/conversations/ConversationExportDialog";
import { WebAccountSwitcherBar } from "../../components/conversations/WebAccountSwitcherBar";
import { WebAccountManagerDialog } from "../../components/conversations/webAccounts/WebAccountManagerDialog";
import { WebAccountReauthBanner } from "../../components/conversations/webAccounts/WebAccountReauthBanner";
import { WebAccountTakeoverNotice } from "../../components/conversations/webAccounts/WebAccountTakeoverNotice";
import { accountPrimaryLabel } from "../../components/conversations/webAccounts/webAccountPresentation";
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
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
} from "../../components/common/CollapsibleHeader";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useQueryScope } from "../../app/query/QueryScopeProvider";
import {
  conversationAdaptersQueryOptions,
  conversationKeys,
  conversationSessionDetailQueryOptions,
  conversationSessionsQueryOptions,
  isWebRecordAdapter,
  modelTagsQueryOptions,
  loadAllConversationSessionPages,
} from "../../app/query/conversationQueries";
import { accountKeys } from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { cancelPublicTask } from "../../services/taskCenterService";
import { startWebAccountVerifyTask } from "../../services/accounts";
import {
  isActiveTaskState,
  type TaskStageView,
  type TaskView,
} from "../../types/taskCenter";
import { useWebAccounts } from "../../hooks/conversations/useWebAccounts";
import { useI18n, type Translator } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { formatErrorMessage } from "../../utils/error";
import { DEFAULT_COLUMN_MIN_WIDTH } from "../../store/settings/settingsSchema";
import {
  DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  resolveAgentCapability,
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
  AccountView,
  AppKind,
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
import { conversationIdFragment } from "../../utils/conversationIds";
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

const SESSION_PAGE_SIZE = 100;
const SESSION_SEARCH_COMMIT_DELAY_MS = 700;
const CONTENT_SEARCH_COMMIT_DELAY_MS = 700;
const CONVERSATION_SHORT_ID_PATTERN = /^[0-9a-f]{8}$/i;

export function isConversationShortIdQuery(value: string) {
  return CONVERSATION_SHORT_ID_PATTERN.test(value.trim());
}

type ListConversationSessionPage = (params: {
  query?: string | null;
  limit?: number;
  offset?: number;
}) => Promise<ConversationSessionListItem[]>;

import {
  ConversationSearchDialog,
  ConversationSearchTrigger,
  ConversationContentSearchResults,
  getHitKey,
  type ConversationSearchAppChipMeta,
} from "../../components/conversations/ConversationSearchDialog";
import { useOptionalConversationSearch } from "../../app/backgroundTasks/ConversationSearchProvider";
import { buildSearchIndexHeaderMetrics } from "../../app/backgroundTasks/searchIndexStorage";

type ConversationPageNotification = Omit<NotificationMessage, "id">;

export { loadAllConversationSessionPages, ConversationContentSearchResults };

export function ConversationsPage({
  appShortcuts,
  navigationTarget,
  onManualOpen,
  onNavigationTargetConsumed,
  onNotify,
  onNotifyError,
  onOpenSettings,
  onReady,
  recordKind = "session",
}: {
  activeSubNavId?: string;
  appShortcuts: AppShortcut[];
  navigationTarget?: ConversationNavigationTarget | null;
  onManualOpen: () => void;
  onNavigationTargetConsumed?: (nonce: string) => void;
  onNotify: (notification: ConversationPageNotification) => void;
  onNotifyError: (message: string) => void;
  onOpenSettings: (panel?: SettingsPanelId) => void;
  onReady?: () => void;
  recordKind?: "session" | "web";
}) {
  const { t } = useI18n();
  const currentRecordKind: ConversationRecordKind = recordKind;
  const {
    activeSearchTarget,
    appSettings,
    clearModelTagFilters,
    clearSessionDetail: clearConversationSelection,
    closeSession,
    contentQuery,
    contentSearchCardKinds,
    contentSearchIncludesPrompts,
    contentSearchLoading,
    contentSearchResult,
    contentSearchSemanticRoles,
    contentVisibility,
    conversationSync,
    detachedSessionId,
    ensureContentVisibility,
    exportDialog,
    getBrowserScrollTop,
    exportVisibility,
    exporting,
    focusSearchTarget,
    importDialogOpen,
    openConversationTarget,
    openDetachedSession,
    openSession,
    outputRoot,
    pruneModelTagFilters,
    query,
    reconcileAppSelection,
    reconcileProjectSelection,
    reconcileTurnSelection,
    reconcileSessionSelection,
    searchIndex,
    selectApp,
    selectProject,
    selectTurn,
    selectedAppId,
    selectedModelTagIds,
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
    setSessionSortBy,
    setSessionSortDirection,
    showAllContentSearchCardTypes,
    showSessionBrowser,
    toggleContentSearchCardKind,
    toggleContentSearchSemanticRole,
    toggleModelTagFilter,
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
  const queryScope = useQueryScope();
  const fallbackScope = useMemo<QueryScope>(
    () => ({ tenantId: "default", epoch: 1 }),
    [],
  );
  const activeScope = queryScope ?? fallbackScope;
  const taskCenter = useOptionalTaskCenter();
  const taskCenterTasks = taskCenter?.tasks ?? EMPTY_TASKS;
  const {
    accounts: webAccounts,
    accountsLoading: webAccountsLoading,
    accountsError: webAccountsError,
    selectedSourceId: selectedWebSourceId,
    setSelectedSourceId: setSelectedWebSourceId,
    syncAccount: syncWebAccountItem,
    syncAll: syncAllWebAccountsItems,
  } = useWebAccounts({
    activeScope,
    enabled: webRecordMode,
    onError: onNotifyError,
  });
  const [manageWebAccountsOpen, setManageWebAccountsOpen] = useState(false);
  const [dismissedTakeoverTaskIds, setDismissedTakeoverTaskIds] = useState<
    ReadonlySet<string>
  >(() => new Set());

  const accountTaskRunning = useMemo(
    () =>
      taskCenterTasks.some(
        (task) => isActiveTaskState(task.state) && isWebAccountTask(task),
      ),
    [taskCenterTasks],
  );
  const takeoverTask = useMemo(
    () =>
      taskCenterTasks.find(
        (task) =>
          isActiveTaskState(task.state) &&
          isWebAccountTask(task) &&
          !dismissedTakeoverTaskIds.has(task.id) &&
          findWaitingInteractiveStage(task) !== null,
      ) ?? null,
    [dismissedTakeoverTaskIds, taskCenterTasks],
  );
  const takeoverStage = useMemo(
    () => (takeoverTask ? findWaitingInteractiveStage(takeoverTask) : null),
    [takeoverTask],
  );
  const takeoverMetadata = takeoverStage?.metadata ?? null;
  const takeoverAccount = useMemo(() => {
    const accountId = readMetadataString(takeoverMetadata, "account_id");
    if (!accountId) return null;
    return (
      webAccounts.find((item) => item.account.id === accountId) ?? null
    );
  }, [takeoverMetadata, webAccounts]);
  const takeoverAccountLabel = useMemo(() => {
    if (takeoverAccount) return accountPrimaryLabel(takeoverAccount);
    return (
      readMetadataString(takeoverMetadata, "site_id") ??
      readMetadataString(takeoverMetadata, "account_id") ??
      takeoverTask?.title ??
      ""
    );
  }, [takeoverAccount, takeoverMetadata, takeoverTask?.title]);
  const reauthWebAccounts = useMemo(
    () =>
      webRecordMode
        ? webAccounts.filter(
            (account) => account.account.status === "needs_reauth",
          )
        : [],
    [webAccounts, webRecordMode],
  );

  const adaptersQuery = useQuery(
    conversationAdaptersQueryOptions(activeScope, currentRecordKind),
  );
  const sessionsQuery = useQuery(
    conversationSessionsQueryOptions(
      activeScope,
      currentRecordKind,
      query,
      webRecordMode ? selectedWebSourceId : null,
      selectedModelTagIds,
    ),
  );
  const modelTagsQuery = useQuery(modelTagsQueryOptions(activeScope));
  const availableModelTags = useMemo(
    () => modelTagsQuery.data ?? [],
    [modelTagsQuery.data],
  );
  useEffect(() => {
    if (!modelTagsQuery.data) return;
    pruneModelTagFilters(modelTagsQuery.data.map((tag) => tag.id));
  }, [modelTagsQuery.data, pruneModelTagFilters]);
  const sessionDetailQuery = useQuery({
    ...conversationSessionDetailQueryOptions(
      activeScope,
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
    () => sessionsQuery.data ?? [],
    [sessionsQuery.data],
  );
  const sessionDetail: ConversationSessionDetail | null =
    sessionDetailQuery.data ?? null;
  /** 从父轮次锚点下钻时保留的溯源上下文；搜索命中打开子会话时依赖会话元数据兜底。 */
  const [subagentNavigation, setSubagentNavigation] =
    useState<SubagentSessionTarget | null>(null);
  /** 返回父会话后要定位的轮次；父会话详情到达后由工作区消费一次。 */
  const [pendingParentFocus, setPendingParentFocus] = useState<{
    sessionId: string;
    turnId?: string | null;
    turnIndex?: number | null;
  } | null>(null);
  const [contentSearchDialogOpen, setContentSearchDialogOpen] = useState(false);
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
  const conversationSyncRunning =
    syncTask?.status === "running" || syncTask?.status === "cancelling";
  /** 账号流水线（同步/登录/验证）运行时同样禁用冲突的同步按钮。 */
  const syncRunning = conversationSyncRunning || accountTaskRunning;
  const searchIndexRunning = searchIndexTask?.status === "running";
  const notifiedDetailErrorRef = useRef<unknown>(null);
  const sessionSearchLoading = sessionsQuery.isFetching;

  const sessionCatalogReady = sessionsQuery.data !== undefined;

  useEffect(() => {
    function handleGlobalKeyDown(event: globalThis.KeyboardEvent) {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setEffectiveContentSearchDialogOpen((current) => !current);
      }
    }
    window.addEventListener("keydown", handleGlobalKeyDown);
    return () => window.removeEventListener("keydown", handleGlobalKeyDown);
  }, [setEffectiveContentSearchDialogOpen]);

  useEffect(() => {
    if (sessionsQuery.data !== undefined) {
      reconcileSessionSelection(
        sessionsQuery.data.map((session) => session.id),
      );
    }
  }, [reconcileSessionSelection, sessionsQuery.data]);

  useEffect(() => {
    const error = sessionDetailQuery.error;
    if (!error) {
      notifiedDetailErrorRef.current = null;
      return;
    }
    // 同一次失败只上报一次；重试或换会话后产生新的错误对象才会再次上报。
    if (notifiedDetailErrorRef.current === error) return;
    notifiedDetailErrorRef.current = error;
    onNotifyError(errorMessage(error));
  }, [onNotifyError, sessionDetailQuery.error]);
  const importedSourceNamesRef = useRef<Map<string, string>>(new Map());
  const startedNavigationNonceRef = useRef<string | null>(null);
  const consumedNavigationNonceRef = useRef<string | null>(null);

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
  const availableContentTypes = useMemo(
    () =>
      conversationContentTypesForTurns(
        selectedTurnDetail
          ? [selectedTurnDetail]
          : (sessionDetail?.turns ?? []),
      ),
    [selectedTurnDetail, sessionDetail],
  );
  const visibleSessionTurns = useMemo(
    () => sortConversationTurns(sessionDetail?.turns ?? [], "index", "asc"),
    [sessionDetail],
  );
  const selectedTurnCount = selectedTurnIds.size;
  const exportAvailableContentTypes = useMemo(() => {
    if (!exportDialog || !sessionDetail) return [];
    const selectedIds = new Set(exportDialog.turnIds);
    const turnDetails =
      exportDialog.mode === "turns"
        ? sessionDetail.turns.filter((turnDetail) =>
            selectedIds.has(turnDetail.turn.id),
          )
        : sessionDetail.turns;
    return conversationContentTypesForTurns(turnDetails);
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
    const kinds =
      sessionDetail?.turns.flatMap((turnDetail) =>
        turnDetail.projected_content_nodes.map((node) =>
          conversationCardPresentationKind(node.node_type, node.semantic_role),
        ),
      ) ?? [];
    if (kinds.length === 0) return;
    ensureContentVisibility(kinds);
  }, [ensureContentVisibility, sessionDetail]);

  useEffect(() => {
    if (globalSearch?.lastError && globalSearch.dialogOpen) {
      onNotifyError(globalSearch.lastError);
      globalSearch.clearLastError();
    }
  }, [globalSearch, onNotifyError]);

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
          onNotifyError(errorMessage(error));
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
    onNotifyError,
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
      onNotifyError(errorMessage(error));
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
    onNotifyError,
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
    reconcileTurnSelection(
      sessionDetail.turns.map((turnDetail) => turnDetail.turn.id),
      preferredConversationTurnId(sessionDetail.turns, selectedTurnId),
    );
  }, [
    clearConversationSelection,
    reconcileTurnSelection,
    selectedTurnId,
    sessionDetail,
  ]);

  useEffect(() => {
    if (
      !activeSearchTarget ||
      sessionDetail?.session.id !== activeSearchTarget.sessionId
    ) {
      return;
    }
    if (
      sessionDetail.turns.some(
        (turnDetail) => turnDetail.turn.id === activeSearchTarget.turnId,
      )
    ) {
      selectTurn(activeSearchTarget.turnId);
    }
  }, [activeSearchTarget, selectTurn, sessionDetail]);

  const consumeNavigationTarget = useCallback(
    (nonce: string) => {
      if (consumedNavigationNonceRef.current === nonce) return;
      consumedNavigationNonceRef.current = nonce;
      onNavigationTargetConsumed?.(nonce);
    },
    [onNavigationTargetConsumed],
  );

  useEffect(() => {
    if (
      !navigationTarget ||
      navigationTarget.recordKind !== currentRecordKind ||
      startedNavigationNonceRef.current === navigationTarget.nonce ||
      consumedNavigationNonceRef.current === navigationTarget.nonce ||
      !sessionCatalogReady
    ) {
      return;
    }
    const targetSession = sessions.find(
      (session) =>
        session.id === navigationTarget.sessionId ||
        conversationIdFragment(session.id) === navigationTarget.sessionId ||
        session.id.startsWith(navigationTarget.sessionId),
    );
    if (!targetSession) {
      // 深链目标可能被模型标签筛选拦截：先清空筛选等待无过滤目录刷新，再决定是否报错。
      if (selectedModelTagIds.length > 0) {
        clearModelTagFilters();
        return;
      }
      onNotifyError(t("conversation.navigation.sessionMissing"));
      consumeNavigationTarget(navigationTarget.nonce);
      return;
    }

    startedNavigationNonceRef.current = navigationTarget.nonce;
    openConversationTarget({
      appId: targetSession.adapter_id,
      projectKey:
        currentRecordKind === "web"
          ? null
          : (normalizedProjectPath(targetSession) ?? NO_PROJECT_GROUP_KEY),
      turnId: navigationTarget.turnId ?? null,
      searchTarget:
        navigationTarget.blockId && navigationTarget.turnId
          ? {
              blockId: navigationTarget.blockId,
              turnId: navigationTarget.turnId,
              sessionId: targetSession.id,
            }
          : null,
      sessionId: targetSession.id,
    });
  }, [
    clearModelTagFilters,
    consumeNavigationTarget,
    currentRecordKind,
    navigationTarget,
    onNotifyError,
    openConversationTarget,
    selectedModelTagIds,
    sessionCatalogReady,
    sessions,
    t,
  ]);

  useEffect(() => {
    const matchesTargetSession = Boolean(
      navigationTarget &&
      sessionDetail &&
      (sessionDetail.session.id === navigationTarget.sessionId ||
        conversationIdFragment(sessionDetail.session.id) ===
          navigationTarget.sessionId ||
        sessionDetail.session.id.startsWith(navigationTarget.sessionId)),
    );
    if (
      !navigationTarget ||
      navigationTarget.recordKind !== currentRecordKind ||
      consumedNavigationNonceRef.current === navigationTarget.nonce ||
      startedNavigationNonceRef.current !== navigationTarget.nonce ||
      !matchesTargetSession ||
      !sessionDetail
    ) {
      return;
    }
    const resolved = resolveConversationNavigationTarget(
      sessionDetail,
      navigationTarget,
    );
    if (!resolved) {
      onNotifyError(t("conversation.navigation.turnMissing"));
      consumeNavigationTarget(navigationTarget.nonce);
      return;
    }

    selectTurn(resolved.turnId);
    if (navigationTarget.blockId) {
      if (!resolved.blockFound) {
        onNotifyError(t("conversation.navigation.blockMissing"));
      } else {
        const searchTarget = {
          blockId: resolved.blockId ?? navigationTarget.blockId,
          cardType: resolved.cardType ?? undefined,
          turnId: resolved.turnId,
          sessionId: sessionDetail.session.id,
        };
        focusSearchTarget(
          searchTarget,
          resolved.cardType && resolved.cardType !== "prompt"
            ? conversationCardPresentationKind(resolved.cardType)
            : undefined,
        );
      }
    }
    consumeNavigationTarget(navigationTarget.nonce);
  }, [
    consumeNavigationTarget,
    currentRecordKind,
    focusSearchTarget,
    navigationTarget,
    onNotifyError,
    selectTurn,
    sessionDetail,
    t,
  ]);

  const refreshCatalog = useCallback(
    async (options: { rethrow?: boolean } = {}) => {
      try {
        // 只失效当前 recordKind 的适配器/目录/详情，刷新 session 时不误杀 web 缓存。
        await queryClient.invalidateQueries({
          predicate: (query) => {
            const key = query.queryKey;
            if (!Array.isArray(key) || key[0] !== "tenant") return false;
            if (
              key[1] !== activeScope.tenantId ||
              key[2] !== activeScope.epoch
            ) {
              return false;
            }
            if (key[3] !== "conversations") return false;
            if (
              key[4] !== "adapters" &&
              key[4] !== "sessions" &&
              key[4] !== "detail"
            ) {
              return false;
            }
            return key[5] === currentRecordKind;
          },
        });
        if (webRecordMode) {
          await queryClient.invalidateQueries({
            queryKey: accountKeys.root(activeScope),
          });
        }
        // 目录陈旧后的会话对账由 sessionsQuery.data 的既有 effect 统一处理，
        // 这里不再额外 fetchQuery，避免一次刷新发出双份重复 IPC。
      } catch (error) {
        if (options.rethrow) throw error;
        onNotifyError(errorMessage(error));
      }
    },
    [activeScope, currentRecordKind, onNotifyError, queryClient, webRecordMode],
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
        queryKey: conversationKeys.detail(
          activeScope,
          currentRecordKind,
          sessionId,
        ),
        exact: true,
      });
    },
    [
      activeScope,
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
        onNotifyError(errorMessage(error));
      });
      return;
    }

    if (syncTask.status === "failed") {
      handledSyncTaskIdRef.current = syncTask.id;
      onNotifyError(
        syncTask.error?.message ?? t("conversation.sync.description.failed"),
      );
    }
  }, [
    currentRecordKind,
    onNotifyError,
    refreshCatalog,
    syncTask,
    syncTask?.error?.message,
    syncTask?.id,
    syncTask?.progress?.completed_adapter_ids,
    syncTask?.record_kind,
    syncTask?.status,
    t,
  ]);

  async function handleSync() {
    handledSyncTaskIdRef.current = null;
    try {
      await startSync({
        dry_run: false,
        record_kind: currentRecordKind,
        source_id: webRecordMode ? selectedWebSourceId : null,
      });
    } catch (error) {
      onNotifyError(errorMessage(error));
    }
  }

  const handleSelectWebAccount = useCallback(
    (account: AccountView | null) => {
      setSelectedWebSourceId(account?.web_sync?.source_id ?? null);
      if (account?.web_sync?.site_id) {
        selectApp(canonicalConversationAppId(account.web_sync.site_id));
      }
    },
    [selectApp, setSelectedWebSourceId],
  );

  const handleManageWebAccounts = useCallback(() => {
    setManageWebAccountsOpen(true);
  }, []);

  /**
   * 账号变更后只失效账号与当前网页记录的会话缓存，不触发任何对话同步任务；
   * 同步进行中的状态由任务中心事件驱动。
   */
  const handleWebAccountsChanged = useCallback(async () => {
    await queryClient.invalidateQueries({
      queryKey: accountKeys.root(activeScope),
    });
    await queryClient.invalidateQueries({
      predicate: (query) => {
        const key = query.queryKey;
        if (!Array.isArray(key) || key[0] !== "tenant") return false;
        if (key[1] !== activeScope.tenantId || key[2] !== activeScope.epoch) {
          return false;
        }
        if (key[3] !== "conversations") return false;
        if (
          key[4] !== "adapters" &&
          key[4] !== "sessions" &&
          key[4] !== "detail"
        ) {
          return false;
        }
        return key[5] === "web";
      },
    });
  }, [activeScope, queryClient]);

  const handleVerifyWebAccount = useCallback(
    async (account: AccountView) => {
      try {
        await startWebAccountVerifyTask({ account_id: account.account.id });
        await handleWebAccountsChanged();
      } catch (error) {
        onNotifyError(errorMessage(error));
      }
    },
    [handleWebAccountsChanged, onNotifyError],
  );

  const handleCancelWebAccountTakeover = useCallback(async () => {
    const taskId = takeoverTask?.id;
    if (!taskId) return;
    // 先记下已取消的任务，避免取消请求往返期间重复弹窗。
    setDismissedTakeoverTaskIds((current) => {
      if (current.has(taskId)) return current;
      const next = new Set(current);
      next.add(taskId);
      return next;
    });
    try {
      await cancelPublicTask(taskId);
    } catch (error) {
      onNotifyError(errorMessage(error));
    }
  }, [onNotifyError, takeoverTask?.id]);

  async function handleSearchIndexRebuild() {
    try {
      await rebuildSearchIndex();
    } catch (error) {
      onNotifyError(errorMessage(error));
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
      onNotify(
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
      onNotifyError(errorMessage(error));
    } finally {
      setExporting(false);
    }
  }

  const handleOpenSession = useCallback(
    (sessionId: string) => {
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
      setSubagentNavigation(target);
      setPendingParentFocus(null);
      openDetachedSession(target.childSessionId);
      refetchOpenSessionDetail(target.childSessionId);
    },
    [openDetachedSession, refetchOpenSessionDetail],
  );

  /**
   * 子会话顶栏面包屑回跳父会话，并把父轮次作为一次性定位目标。
   */
  const handleReturnToParentSession = useCallback(
    (breadcrumb: ParentSessionBreadcrumb) => {
      setSubagentNavigation(null);
      // 从检索命中的子代理会话返回时，当前 App/项目分组可能还停在别处：
      // 父会话若在目录里，顺手把分组切回它自己的位置，否则会被目录对账立刻关闭。
      const parentSession = sessions.find(
        (session) => session.id === breadcrumb.parentSessionId,
      );
      if (parentSession) {
        openConversationTarget({
          appId: parentSession.adapter_id,
          projectKey:
            currentRecordKind === "web"
              ? null
              : (normalizedProjectPath(parentSession) ?? NO_PROJECT_GROUP_KEY),
          turnId: null,
          searchTarget: null,
          sessionId: parentSession.id,
        });
      } else {
        openSession(breadcrumb.parentSessionId);
      }
      setPendingParentFocus({
        sessionId: breadcrumb.parentSessionId,
        turnIndex: breadcrumb.parentTurnIndex ?? null,
      });
      refetchOpenSessionDetail(breadcrumb.parentSessionId);
    },
    [
      currentRecordKind,
      openConversationTarget,
      openSession,
      refetchOpenSessionDetail,
      sessions,
    ],
  );

  const handleConsumeParentFocus = useCallback(() => {
    setPendingParentFocus(null);
  }, []);

  /**
   * 顶栏返回浏览视图：控制器只清会话选择，页面级子代理溯源状态必须一起清，
   * 否则下次打开会话时会带着上一次下钻留下的面包屑/定位目标。
   */
  const handleCloseSession = useCallback(() => {
    setSubagentNavigation(null);
    setPendingParentFocus(null);
    closeSession();
  }, [closeSession]);

  const activeParentBreadcrumb = useMemo<ParentSessionBreadcrumb | null>(() => {
    const current = sessionDetail?.session;
    if (!current) return null;
    if (subagentNavigation?.childSessionId === current.id) {
      return {
        agentRole: subagentNavigation.agentRole ?? undefined,
        parentSessionId: subagentNavigation.parentSessionId,
        parentShortId: conversationIdFragment(
          subagentNavigation.parentSessionId,
        ),
        parentTurnIndex: subagentNavigation.parentTurnIndex,
        parentTurnNumber: subagentNavigation.parentTurnIndex + 1,
      };
    }
    return parentSessionBreadcrumb(current);
  }, [sessionDetail?.session, subagentNavigation]);

  const activeParentFocus =
    pendingParentFocus?.sessionId === sessionDetail?.session.id
      ? pendingParentFocus
      : null;

  const handleOpenSearchHit = useCallback(
    (hit: ConversationSearchHit) => {
      // 子代理会话默认 user_visible = 0，不在会话目录里，必须走游离会话通道。
      if (hit.session.execution_origin === SUBAGENT_EXECUTION_ORIGIN) {
        setSubagentNavigation(null);
        openDetachedSession(hit.session.id);
      } else {
        openConversationTarget({
          appId: hit.session.adapter_id,
          projectKey:
            currentRecordKind === "web"
              ? null
              : (normalizedProjectPath(hit.session) ?? NO_PROJECT_GROUP_KEY),
          turnId: hit.turn_id,
          searchTarget: {
            blockId: hit.block_id,
            cardType: hit.card_type,
            turnId: hit.turn_id,
            sessionId: hit.session.id,
          },
          sessionId: hit.session.id,
        });
      }
      if (hit.card_type !== "prompt") {
        updateContentVisibility(hit.card_type, true);
      }
      refetchOpenSessionDetail(hit.session.id);
    },
    [
      currentRecordKind,
      openConversationTarget,
      openDetachedSession,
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
      subtitle={t(
        webRecordMode
          ? "conversation.webRecords.subtitle"
          : "conversation.sessions.subtitle",
      )}
      onManualOpen={onManualOpen}
      t={t}
    >
      {sessionView === "browser" ? (
        <DataToolbar
          actions={
            <>
              <ToolbarTextButton
                icon={<Settings size={16} />}
                label={t("toolbar.settings")}
                onClick={() => onOpenSettings("conversations.sessions")}
              />
              <ToolbarActionButton
                disabled={searchIndexRunning}
                icon={<Layers3 size={17} />}
                label={
                  searchIndexRunning
                    ? t("conversation.searchIndex.building")
                    : t("conversation.searchIndex.rebuild")
                }
                onClick={() => void handleSearchIndexRebuild()}
                text={
                  searchIndexRunning
                    ? t("conversation.searchIndex.building")
                    : t("conversation.searchIndex.rebuild")
                }
              />
              <ToolbarActionButton
                disabled={syncRunning}
                icon={<PackageCheck size={17} />}
                label={t("conversation.scriptMarket.inlineTitle")}
                onClick={() => setImportDialogOpen(true)}
                text={t("conversation.scriptMarket.inlineTitle")}
              />
              <ToolbarActionButton
                disabled={syncRunning}
                icon={<RefreshCw size={17} />}
                label={
                  syncRunning
                    ? t("conversation.toolbar.syncing")
                    : t("conversation.toolbar.sync")
                }
                onClick={() => void handleSync()}
                primary
                text={
                  syncRunning
                    ? t("conversation.toolbar.syncing")
                    : t("conversation.toolbar.sync")
                }
              />
            </>
          }
          ariaLabel={t("conversation.toolbar.aria")}
          compact={appSettings.conversations.sessionToolbarCompact}
          leading={
            <>
              <DebouncedToolbarSearch
                className="w-[min(22rem,100%)] max-[980px]:w-64"
                commitDelayMs={SESSION_SEARCH_COMMIT_DELAY_MS}
                commitImmediatelyWhen={isConversationShortIdQuery}
                onChange={setQuery}
                placeholder={t("conversation.toolbar.searchPlaceholder")}
                resetSignal={currentRecordKind}
                searching={sessionSearchLoading}
                submitLabel={t("conversation.toolbar.searchSubmit")}
                value={query}
              />
              <ConversationSearchTrigger
                activeQuery={effectiveContentQuery}
                onClick={() => setEffectiveContentSearchDialogOpen(true)}
                placeholder={t("conversation.search.contentPlaceholder")}
                resultCount={
                  effectiveContentSearchResult
                    ? effectiveContentSearchResult.totalCount
                    : null
                }
                resultCountLabel={
                  effectiveContentSearchResult
                    ? t("conversation.search.triggerResults", {
                        count: effectiveContentSearchResult.totalCount,
                      })
                    : undefined
                }
                searching={Boolean(globalSearch?.activeTask)}
                searchingLabel={t("conversation.search.triggerSearching")}
                searchingQuery={globalSearch?.activeTask?.query}
                shortcut="⌘K"
              />
              <ToolbarSingleSelectDropdown
                ariaLabel={t("conversation.toolbar.sessionSort")}
                icon={<ArrowDownWideNarrow size={15} />}
                onChange={setSessionSortBy}
                options={[
                  {
                    label: t("conversation.toolbar.sort.updated"),
                    value: "updated",
                  },
                  {
                    label: t("conversation.toolbar.sort.started"),
                    value: "started",
                  },
                  { label: t("toolbar.sort.name"), value: "title" },
                  {
                    label: t("conversation.toolbar.sort.turnCount"),
                    value: "turn-count",
                  },
                ]}
                value={sessionSortBy}
              />
              <ToolbarSortDirectionButton
                direction={sessionSortDirection}
                label={t("toolbar.sort.direction.label")}
                onClick={() =>
                  setSessionSortDirection(
                    sessionSortDirection === "desc" ? "asc" : "desc",
                  )
                }
                title={t(
                  sessionSortDirection === "desc"
                    ? "toolbar.sort.direction.descTitle"
                    : "toolbar.sort.direction.ascTitle",
                )}
              />
              {availableModelTags.length > 0 ? (
                <ModelTagFilterDropdown
                  onClear={clearModelTagFilters}
                  onManageModelTags={() => onOpenSettings("models.tags")}
                  onToggleTag={toggleModelTagFilter}
                  selectedTagIds={selectedModelTagIds}
                  t={t}
                  tags={availableModelTags}
                />
              ) : null}
            </>
          }
          sticky
          stickyBleed
        />
      ) : (
        <div className="sticky top-[calc(var(--app-toolbar-top)+var(--app-notification-offset,0px))] z-10 -mx-[var(--app-page-x)] bg-theme-toolbar/78 shadow-[0_12px_28px_rgb(var(--theme-panel-shadow)/0.18)] backdrop-blur-xl">
          <section
            aria-label={t("conversation.content.filterAria")}
            className="conversation-section-header flex min-w-0 flex-nowrap items-center gap-3 overflow-x-auto px-[var(--app-page-x)] py-3"
          >
            <ToolbarActionButton
              icon={<ArrowLeft size={16} />}
              label={t("conversation.session.backToBrowser")}
              onClick={handleCloseSession}
              text={t("conversation.session.back")}
            />
            <ConversationContentFilter
              availableTypes={availableContentTypes}
              colors={appSettings.conversations.contentCardColors}
              onChange={(type, checked) =>
                updateContentVisibility(type, checked)
              }
              t={t}
              visibility={contentVisibility}
            />
            <div className="ml-auto flex shrink-0 items-center gap-2">
              <ToolbarActionButton
                icon={<Download size={16} />}
                label={t("conversation.session.exportMarkdown")}
                onClick={() =>
                  openExportDialog(
                    selectedTurnIds.size > 0 ? "turns" : "session",
                    selectedTurnIds.size > 0 ? [...selectedTurnIds] : [],
                  )
                }
                text={t("toolbar.export")}
              />
            </div>
          </section>
        </div>
      )}

      <ConversationSearchDialog
        activeTask={globalSearch?.activeTask ?? null}
        adapterId={effectiveContentSearchAdapterId}
        appMetaById={appMetaById}
        commitDelayMs={CONTENT_SEARCH_COMMIT_DELAY_MS}
        commitImmediatelyWhen={isConversationShortIdQuery}
        contentCardColors={appSettings.conversations.contentCardColors}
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
        onClose={() => setEffectiveContentSearchDialogOpen(false)}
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
        onQueryChange={setContentQuery}
        onPromptToggle={() =>
          setContentSearchIncludesPrompts((current) => !current)
        }
        onSemanticRoleToggle={toggleContentSearchSemanticRole}
        onShowAllCardTypes={showAllContentSearchCardTypes}
        onSubmitSearch={
          globalSearch
            ? (nextQuery, filters) =>
                void globalSearch.submitSearch({
                  query: nextQuery,
                  recordKind: currentRecordKind,
                  adapterId: filters.adapterId,
                  cardKinds: filters.cardKinds,
                  semanticRoles: filters.semanticRoles,
                  includePrompts: filters.includePrompts,
                })
            : undefined
        }
        open={effectiveContentSearchDialogOpen}
        pendingConflict={globalSearch?.pendingConflict ?? null}
        query={effectiveContentQuery}
        result={effectiveContentSearchResult}
        selectedCardKinds={effectiveContentSearchCardKinds}
        selectedSemanticRoles={effectiveContentSearchSemanticRoles}
        t={t}
      />
      {exportDialog ? (
        <ConversationExportDialog
          availableTypes={exportAvailableContentTypes}
          contentCardColors={appSettings.conversations.contentCardColors}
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
          onNotify={onNotify}
          onNotifyError={onNotifyError}
          onScriptInstalled={handleScriptInstalled}
          recordKind={currentRecordKind}
        />
      ) : null}

      {webRecordMode ? (
        <WebAccountManagerDialog
          accounts={webAccounts}
          error={webAccountsError}
          loading={webAccountsLoading}
          onAccountsChanged={handleWebAccountsChanged}
          onClose={() => setManageWebAccountsOpen(false)}
          onNotify={(message) => onNotify({ message, tone: "success" })}
          onNotifyError={onNotifyError}
          open={manageWebAccountsOpen}
          t={t}
        />
      ) : null}

      {takeoverTask && takeoverAccountLabel ? (
        <WebAccountTakeoverNotice
          accountLabel={takeoverAccountLabel}
          browserEngine={takeoverAccount?.web_sync?.browser_engine ?? null}
          onCancel={handleCancelWebAccountTakeover}
          t={t}
        />
      ) : null}

      {webRecordMode && sessionView === "browser" ? (
        <>
          {reauthWebAccounts.length > 0 ? (
            <WebAccountReauthBanner
              accounts={reauthWebAccounts}
              className="mt-4"
              onManage={handleManageWebAccounts}
              onVerify={handleVerifyWebAccount}
              t={t}
            />
          ) : null}
          <WebAccountSwitcherBar
            accounts={webAccounts}
            className={reauthWebAccounts.length > 0 ? "mt-3" : "mt-4"}
            loading={webAccountsLoading}
            onManageAccounts={handleManageWebAccounts}
            onSelectAccount={handleSelectWebAccount}
            onSyncAccount={(account) => void syncWebAccountItem(account)}
            onSyncAll={() => void syncAllWebAccountsItems()}
            selectedSourceId={selectedWebSourceId}
            syncRunning={syncRunning}
            t={t}
          />
        </>
      ) : null}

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
            initialScrollTop={getBrowserScrollTop()}
            onAppSelect={selectApp}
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
              adapterVersion={
                adapters.find(
                  (adapter) =>
                    canonicalConversationAppId(adapter.id) ===
                    canonicalConversationAppId(
                      sessionDetail?.session.adapter_id ?? "",
                    ),
                )?.version ?? "unknown"
              }
              activeSearchTarget={activeSearchTarget}
              contentCardColors={appSettings.conversations.contentCardColors}
              focusTurn={activeParentFocus}
              onFocusTurnConsumed={handleConsumeParentFocus}
              onExport={() => openExportDialog("session")}
              onCopyError={onNotifyError}
              onOpenSubagentSession={handleOpenSubagentSession}
              onPickOutputRoot={() =>
                selectTargetDirectory(t("conversation.export.pickOutputRoot"))
              }
              onReturnToParentSession={handleReturnToParentSession}
              onTurnSelect={selectTurn}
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
              t={t}
              recordKind={currentRecordKind}
              translationSettings={{
                ...appSettings.conversationTranslation,
                ...resolveAgentCapability(appSettings, "cardTranslation"),
              }}
              turns={visibleSessionTurns}
              visibility={contentVisibility}
            />
          </div>
        ) : null}
      </div>
    </ConversationShell>
  );
}

function normalizeLegacyTurnId(id: string) {
  if (id.startsWith("conversation-question-")) {
    return `conversation-turn-${id.slice("conversation-question-".length)}`;
  }
  if (id.startsWith("web-record-question-")) {
    return `web-record-turn-${id.slice("web-record-question-".length)}`;
  }
  return id;
}

function normalizeLegacyBlockId(blockId: string) {
  for (const suffix of ["-question", "-prompt"] as const) {
    if (blockId.endsWith(suffix)) {
      const prefix = blockId.slice(0, -suffix.length);
      return `${normalizeLegacyTurnId(prefix)}${suffix}`;
    }
  }
  return blockId;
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
  const normalizedTurnId = target.turnId
    ? normalizeLegacyTurnId(target.turnId)
    : null;
  const candidateTurns = normalizedTurnId
    ? session.turns.filter(
        (turnDetail) => turnDetail.turn.id === normalizedTurnId,
      )
    : session.turns;
  if (candidateTurns.length === 0) return null;
  if (!target.blockId) {
    return {
      blockFound: true,
      blockId: null,
      cardType: null,
      turnId: candidateTurns[0]!.turn.id,
    };
  }

  const normalizedBlockId = normalizeLegacyBlockId(target.blockId);
  for (const turnDetail of candidateTurns) {
    const turn = turnDetail.turn;
    if (matchesTurnAnchor(turn, normalizedBlockId)) {
      return {
        blockFound: true,
        blockId: `${turn.id}-prompt`,
        cardType: "prompt",
        turnId: turn.id,
      };
    }
    const block = turnDetail.projected_content_nodes.find(
      (candidate) =>
        candidate.node_id === target.blockId ||
        candidate.legacy_anchor_ids.includes(target.blockId ?? ""),
    );
    if (block) {
      return {
        blockFound: true,
        blockId: block.node_id,
        cardType: block.node_type,
        turnId: turn.id,
      };
    }
  }

  return {
    blockFound: false,
    blockId: null,
    cardType: null,
    turnId: candidateTurns[0]!.turn.id,
  };
}

/** 轮次锚点：新 `-prompt`、历史 `-question`、裸 ID、序号与 `T{n}` 全部指向该轮起始输入。 */
function matchesTurnAnchor(turn: ConversationTurnRecord, blockId: string) {
  if (
    `${turn.id}-prompt` === blockId ||
    `${turn.id}-question` === blockId ||
    turn.id === blockId
  ) {
    return true;
  }
  const numeric = Number(blockId);
  if (!Number.isNaN(numeric) && turn.turn_index === numeric) return true;
  if (blockId.startsWith("T")) {
    const tNum = Number(blockId.slice(1));
    if (!Number.isNaN(tNum) && turn.turn_index === tNum) return true;
  }
  return false;
}

function ConversationShellContent({
  children,
  headerActions,
  onManualOpen,
  style,
  subtitle,
  t,
  title,
}: {
  children: ReactNode;
  headerActions?: ReactNode;
  onManualOpen: () => void;
  style?: CSSProperties;
  subtitle: string;
  t: Translator;
  title: string;
}) {
  return (
    <div
      className="app-bounded-route flex w-full flex-col px-[var(--app-page-x)] py-6"
      style={style}
    >
      <CollapsibleHeader className="mb-5">
        <PageHeader
          actions={headerActions}
          eyebrow={t("conversation.eyebrow")}
          icon={<AppWindow size={21} />}
          title={title}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      </CollapsibleHeader>
      {children}
    </div>
  );
}

export function ConversationShell(props: {
  children: ReactNode;
  headerActions?: ReactNode;
  onManualOpen: () => void;
  style?: CSSProperties;
  subtitle: string;
  t: Translator;
  title: string;
}) {
  return (
    <CollapsibleHeaderProvider>
      <ConversationShellContent {...props} />
    </CollapsibleHeaderProvider>
  );
}

export function conversationContentTypesForTurns(
  turns: readonly ConversationTurnDetail[],
): ConversationContentType[] {
  return Array.from(
    new Set(
      turns.flatMap((turnDetail) =>
        turnDetail.projected_content_nodes.map((node) =>
          conversationCardPresentationKind(node.node_type, node.semantic_role),
        ),
      ),
    ),
  );
}

export function canonicalConversationAppId(adapterId: string): string {
  const normalized = adapterId.toLowerCase().replace(/_/g, "-");
  if (
    normalized === "codebuddy" ||
    normalized === "code-buddy" ||
    normalized === "workbuddy" ||
    normalized === "work-buddy"
  ) {
    return "codebuddy";
  }
  return adapterId;
}

export function canonicalConversationAppName(
  appId: string,
  originalName?: string,
): string {
  if (appId === "codebuddy") return "CodeBuddy";
  return originalName || appId;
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
        appKind: inferAppKindFromAdapterId(canonicalId),
        id: canonicalId,
        name: canonicalConversationAppName(canonicalId, adapter.name),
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
          appKind: inferAppKindFromAdapterId(appId),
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

function inferAppKindFromAdapterId(adapterId: string): AppKind {
  const normalized = adapterId.toLowerCase().replace(/_/g, "-");
  if (normalized === "claude" || normalized === "claude-code") return "claude";
  if (normalized === "codex") return "codex";
  if (normalized === "opencode" || normalized === "open-code")
    return "opencode";
  if (normalized === "gemini") return "gemini";
  if (normalized === "cursor") return "cursor";
  if (normalized === "antigravity") return "antigravity";
  if (normalized === "openclaw" || normalized === "open-claw")
    return "openclaw";
  if (normalized === "codebuddy" || normalized === "code-buddy")
    return "codebuddy";
  if (normalized === "workbuddy" || normalized === "work-buddy")
    return "codebuddy";
  return "custom";
}

function getTurnModelTags(
  resolvedModelTags: Record<string, ModelTagDefinition[]> | undefined,
  model: string | null | undefined,
): readonly ModelTagDefinition[] {
  return resolvedModelTags?.[model?.trim() ?? ""] ?? [];
}

export function SessionTurnWorkspace({
  activeSearchTarget,
  adapterVersion = "unknown",
  columnMinWidth = DEFAULT_COLUMN_MIN_WIDTH,
  contentCardColors,
  onExport,
  onCopyError,
  onOpenSubagentSession,
  onPickOutputRoot,
  onReturnToParentSession,
  onTurnSelect,
  onTurnSelectionChange,
  focusTurn,
  onFocusTurnConsumed,
  outputRoot,
  parentBreadcrumb,
  recordKind = "session",
  resultPreviewLineLimit = DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  selectedTurnDetail,
  selectedTurnId,
  selectedTurnIds,
  session,
  setOutputRoot,
  t,
  translationSettings,
  turns,
  visibility,
}: {
  activeSearchTarget?: ConversationSearchTarget | null;
  adapterVersion?: string;
  columnMinWidth?: number;
  contentCardColors: ConversationContentCardColorSettings;
  focusTurn?: {
    sessionId: string;
    turnId?: string | null;
    turnIndex?: number | null;
  } | null;
  onExport: () => void;
  onCopyError?: (message: string) => void;
  onFocusTurnConsumed?: () => void;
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
  const searchTargetKey = activeSearchTarget
    ? `${activeSearchTarget.sessionId ?? ""}:${activeSearchTarget.turnId}:${activeSearchTarget.blockId ?? ""}`
    : null;
  const handledSearchTargetKeyRef = useRef<string | null>(searchTargetKey);
  useEffect(() => {
    if (searchTargetKey !== handledSearchTargetKeyRef.current) {
      handledSearchTargetKeyRef.current = searchTargetKey;
      const targetTurn = activeSearchTarget?.turnId
        ? turns.find((item) => item.turn.id === activeSearchTarget.turnId)
        : null;
      if (targetTurn) {
        // 搜索命中被系统筛选或标签筛选隐藏的轮次：同时穿透解除对应筛选，保证跳转落在目标轮次。
        const hiddenBySystem =
          systemFilterActive && targetTurn.turn.prompt_kind === "system";
        const targetTags = getTurnModelTags(
          resolvedModelTags,
          targetTurn.turn.model,
        );
        const hiddenByTag =
          tagFilterActive &&
          !targetTags.some((tag) => tag.id === selectedSidebarTagId);
        if (hiddenBySystem || hiddenByTag) {
          if (hiddenBySystem) setHiddenSystemSessionId(null);
          if (hiddenByTag) setSidebarTagFilter(null);
          return;
        }
      }
    }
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
    activeSearchTarget?.turnId,
    displayedTurns,
    onTurnSelect,
    resolvedModelTags,
    searchTargetKey,
    selectedSidebarTagId,
    selectedTurnId,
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

  // 从子会话返回父会话时，一次性定位到派发该子代理的父轮次。
  useEffect(() => {
    if (!focusTurn) return;
    const allTurns = session?.turns ?? turns;
    const targetTurn = allTurns.find((item) =>
      focusTurn.turnId
        ? item.turn.id === focusTurn.turnId
        : focusTurn.turnIndex != null &&
          item.turn.turn_index === focusTurn.turnIndex,
    );
    if (targetTurn) {
      onTurnSelect(targetTurn.turn.id);
      setRailExpandedTurnId(targetTurn.turn.id);
    }
    onFocusTurnConsumed?.();
  }, [focusTurn, onFocusTurnConsumed, onTurnSelect, session, turns]);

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
          activeSearchTarget={activeSearchTarget}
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
      <section className="conversation-readable conversation-surface mt-5 min-h-0 flex-1 overflow-hidden rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]">
        {previewPanel}
      </section>
    );
  }

  return (
    <ResizableColumns
      ariaLabel={t("layout.resizeColumns")}
      className="conversation-readable conversation-surface mt-5 min-h-0 flex-1 rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]"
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
            <SessionShortIdChip sessionId={session.session.id} t={t} />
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
  activeSearchTarget,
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
  activeSearchTarget?: ConversationSearchTarget | null;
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
    activeSearchTarget?.turnId === turnDetail.turn.id
      ? activeSearchTarget.blockId
      : null;
  const previewScrollRef = useRef<HTMLDivElement>(null);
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

  // 搜索命中直达卡片：单轮正文不再套外层虚拟化，直接滚动并聚焦目标卡片。
  const scrolledBlockIdRef = useRef<string | null>(null);
  useEffect(() => {
    if (!activeBlockId) {
      scrolledBlockIdRef.current = null;
      return;
    }
    if (scrolledBlockIdRef.current === activeBlockId) return;
    if (!presentation) return;
    scrolledBlockIdRef.current = activeBlockId;
    const frame = window.requestAnimationFrame(() => {
      const element = document.getElementById(
        conversationCardDomId(activeBlockId),
      );
      element?.scrollIntoView?.({ behavior: "auto", block: "center" });
      (element as HTMLElement | null)?.focus?.();
    });
    return () => window.cancelAnimationFrame(frame);
  }, [activeBlockId, presentation]);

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
        aria-label={title}
        className="min-h-0 flex-1"
        ref={previewScrollRef}
        tabIndex={0}
      >
        <RenderActivityProvider scrollElementRef={previewScrollRef}>
          <div className="render-safe-scroll-content px-5 py-5">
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

/** 任务中心未挂载时的稳定空引用，避免每次渲染都新建数组导致派生状态抖动。 */
const EMPTY_TASKS: TaskView[] = [];

/** 后端 TaskKind 采用 PascalCase；分类键为 `account/web_*`。 */
const WEB_ACCOUNT_TASK_KINDS = new Set([
  "webaccountsync",
  "webaccountlogin",
  "webaccountverify",
]);

function isWebAccountTask(task: TaskView): boolean {
  const kind = (task.kind ?? "").trim().toLowerCase();
  if (WEB_ACCOUNT_TASK_KINDS.has(kind)) return true;
  const category = (task.category ?? "").trim().toLowerCase();
  return category.startsWith("account/web_");
}

/**
 * 接管等待阶段：阶段本身是 `waiting_interactive`，或该阶段记录了同名操作步骤
 * （浏览器窗口内等待用户确认时两种投影都可能出现）。
 */
function findWaitingInteractiveStage(task: TaskView): TaskStageView | null {
  for (const stage of task.stages ?? []) {
    const waitingStage =
      stage.id === "waiting_interactive" &&
      (stage.status === "running" || stage.status === "pending");
    const waitingStep = (stage.steps ?? []).some(
      (step) => step.operation === "waiting_interactive",
    );
    if (waitingStage || waitingStep) return stage;
  }
  return null;
}

function readMetadataString(
  metadata: Record<string, unknown> | null | undefined,
  key: string,
): string | null {
  const value = metadata?.[key];
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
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
