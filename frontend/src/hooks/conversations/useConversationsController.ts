import { useCallback, useEffect, useRef, useState } from "react";

import { useConversationSync } from "../../app/backgroundTasks/ConversationSyncProvider";
import { useSearchIndex } from "../../app/backgroundTasks/SearchIndexProvider";
import { useAppSettings } from "../../store/settings/useAppSettings";
import {
  useConversationUiStore,
  type ConversationRecordUiSlice,
  type ConversationReturnOrigin,
  type ConversationSessionSortBy,
  type ConversationSessionView,
} from "../../store/ui/conversationUiStore";
import {
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentVisibility,
  type ConversationRecordKind,
  type ConversationSearchCardType,
  type ConversationSearchHit,
} from "../../types";

export type {
  ConversationSessionSortBy,
  ConversationSessionView,
} from "../../store/ui/conversationUiStore";

export type ConversationTurnSortBy = "index" | "updated" | "title";
export type ConversationExportMode = "session" | "turns";

export interface ConversationExportDialogState {
  mode: ConversationExportMode;
  turnIds: string[];
}

export interface ConversationSearchResultState {
  cardKinds: string[];
  semanticRoles: string[];
  includePrompts: boolean;
  recordKind: ConversationRecordKind;
  query: string;
  totalCount: number;
  hits: ConversationSearchHit[];
}

export interface ConversationSearchTarget {
  blockId: string;
  cardType?: ConversationSearchCardType;
  turnId: string;
  sessionId: string;
}

export interface ConversationOpenTarget {
  appId: string;
  projectKey: string | null;
  searchTarget?: ConversationSearchTarget | null;
  sessionId: string;
  turnId: string | null;
}

export interface ConversationReturnOriginOptions {
  /** 本次打开动作要写入返回栈的来源；缺省时不改动栈。 */
  returnOrigin?: ConversationReturnOrigin;
  /**
   * 写入方式：
   * - `"replace"`（默认）：把整个栈替换为 `[origin]`，对应「记忆页 / 搜索命中」等一次性入口；
   * - `"push"`：在当前栈末尾追加（空栈先补底 `{kind:"browser"}`），对应「父会话下钻子代理」，
   *   保留底层 memory / search-dialog / browser 来源供逐级回退。
   */
  returnOriginMode?: "replace" | "push";
}

export function useConversationsController({
  recordKind,
}: {
  recordKind: ConversationRecordKind;
}) {
  const conversationSync = useConversationSync();
  const searchIndex = useSearchIndex();
  const { settings: appSettings } = useAppSettings();
  const webRecordMode = recordKind === "web";

  /**
   * 页面级选中项/筛选条件/详情视图全部落在按 recordKind 分槽的 UI Store 里，
   * 路由卸载不再清空，切回会话页可原样恢复上次浏览上下文。
   */
  const updateSlice = useConversationUiStore((state) => state.updateSlice);
  const patchSlice = useCallback(
    (
      updater: (
        current: ConversationRecordUiSlice,
      ) => ConversationRecordUiSlice,
    ) => updateSlice(recordKind, updater),
    [recordKind, updateSlice],
  );

  // 逐字段订阅而不是订阅整块 slice：滚动位置每像素都在改 slice，
  // 订阅整块会让整页在滚动时反复重渲染。
  // store 里的 `contentVisibility` 仅保存当前窗口显式覆写；有效可见性由页面叠加全局默认派生。
  const contentVisibilityOverrides = useConversationUiStore(
    (state) => state.slices[recordKind].contentVisibility,
  );
  const detachedSessionId = useConversationUiStore(
    (state) => state.slices[recordKind].detachedSessionId,
  );
  const query = useConversationUiStore(
    (state) => state.slices[recordKind].query,
  );
  const returnStack = useConversationUiStore(
    (state) => state.slices[recordKind].returnStack,
  );
  const selectedAppId = useConversationUiStore(
    (state) => state.slices[recordKind].selectedAppId,
  );
  const selectedProjectKey = useConversationUiStore(
    (state) => state.slices[recordKind].selectedProjectKey,
  );
  const selectedSessionId = useConversationUiStore(
    (state) => state.slices[recordKind].selectedSessionId,
  );
  const selectedTurnId = useConversationUiStore(
    (state) => state.slices[recordKind].selectedQuestionId,
  );
  const selectedModelTagIds = useConversationUiStore(
    (state) => state.slices[recordKind].selectedModelTagIds,
  );
  const selectedSkillIds = useConversationUiStore(
    (state) => state.slices[recordKind].selectedSkillIds,
  );
  const sessionSortBy = useConversationUiStore(
    (state) => state.slices[recordKind].sessionSortBy,
  );
  const sessionSortDirection = useConversationUiStore(
    (state) => state.slices[recordKind].sessionSortDirection,
  );
  const sessionView = useConversationUiStore(
    (state) => state.slices[recordKind].sessionView,
  );

  /** 只在挂载时读一次滚动基线，避免逐像素滚动把整页重新渲染。 */
  const getBrowserScrollTop = useCallback(
    () => useConversationUiStore.getState().slices[recordKind].browserScrollTop,
    [recordKind],
  );

  const setBrowserScrollTop = useCallback(
    (top: number) =>
      useConversationUiStore.getState().setBrowserScrollTop(recordKind, top),
    [recordKind],
  );

  const setReturnStack = useCallback(
    (stack: ConversationReturnOrigin[]) =>
      useConversationUiStore.getState().setReturnStack(recordKind, stack),
    [recordKind],
  );

  const popReturnOrigin = useCallback(
    () => useConversationUiStore.getState().popReturnOrigin(recordKind),
    [recordKind],
  );

  /**
   * 按入口语义更新返回来源栈：默认替换，push 模式委托给 Store 的
   * `pushReturnOrigin`（唯一压栈实现，空栈自动补底 browser）。
   */
  const applyReturnOrigin = useCallback(
    (options?: ConversationReturnOriginOptions) => {
      const origin = options?.returnOrigin;
      if (!origin) return;
      if (options?.returnOriginMode === "push") {
        useConversationUiStore.getState().pushReturnOrigin(recordKind, origin);
        return;
      }
      useConversationUiStore.getState().setReturnStack(recordKind, [origin]);
    },
    [recordKind],
  );

  const [selectedTurnIds, setSelectedTurnIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [exportDialog, setExportDialog] =
    useState<ConversationExportDialogState | null>(null);
  const [exportVisibility, setExportVisibility] =
    useState<ConversationContentVisibility>({
      ...DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
    });
  const [importDialogOpen, setImportDialogOpen] = useState(false);
  const [outputRoot, setOutputRoot] = useState(
    webRecordMode
      ? "~/Desktop/assetiweave-web-records"
      : "~/Desktop/assetiweave-conversations",
  );
  const [exporting, setExporting] = useState(false);
  const [contentQuery, setContentQuery] = useState("");
  const [contentSearchCardKinds, setContentSearchCardKinds] = useState<
    string[]
  >([]);
  const [contentSearchSemanticRoles, setContentSearchSemanticRoles] = useState<
    string[]
  >([]);
  const [contentSearchIncludesPrompts, setContentSearchIncludesPrompts] =
    useState(true);
  const [contentSearchAdapterId, setContentSearchAdapterId] = useState<
    string | null
  >(null);
  const [contentSearchResult, setContentSearchResult] =
    useState<ConversationSearchResultState | null>(null);
  const [contentSearchLoading, setContentSearchLoading] = useState(false);
  const [contentSearchLoadingMore, setContentSearchLoadingMore] =
    useState(false);
  const [activeSearchTarget, setActiveSearchTarget] =
    useState<ConversationSearchTarget | null>(null);

  const setSelectedAppId = useCallback(
    (value: string | null) =>
      patchSlice((current) => ({ ...current, selectedAppId: value })),
    [patchSlice],
  );

  const setSelectedProjectKey = useCallback(
    (value: string | null) =>
      patchSlice((current) => ({ ...current, selectedProjectKey: value })),
    [patchSlice],
  );

  const setSelectedSessionId = useCallback(
    (value: string | null) =>
      patchSlice((current) => ({ ...current, selectedSessionId: value })),
    [patchSlice],
  );

  const setSelectedTurnId = useCallback(
    (value: string | null) =>
      patchSlice((current) => ({ ...current, selectedQuestionId: value })),
    [patchSlice],
  );

  const setSessionView = useCallback(
    (value: ConversationSessionView) =>
      patchSlice((current) => ({ ...current, sessionView: value })),
    [patchSlice],
  );

  const setQueryValue = useCallback(
    (value: string) => patchSlice((current) => ({ ...current, query: value })),
    [patchSlice],
  );

  const setSessionSortBy = useCallback(
    (value: ConversationSessionSortBy) =>
      patchSlice((current) => ({ ...current, sessionSortBy: value })),
    [patchSlice],
  );

  const setSessionSortDirection = useCallback(
    (value: "asc" | "desc") =>
      patchSlice((current) => ({ ...current, sessionSortDirection: value })),
    [patchSlice],
  );

  const clearSessionDetail = useCallback(() => {
    setSelectedTurnId(null);
    setSelectedTurnIds(new Set());
  }, [setSelectedTurnId]);

  const markDetached = useCallback(
    (sessionId: string | null) =>
      patchSlice((current) => ({ ...current, detachedSessionId: sessionId })),
    [patchSlice],
  );

  const openJumpSession = useCallback(
    (sessionId: string, options?: ConversationReturnOriginOptions) => {
      setSelectedTurnIds(new Set());
      setActiveSearchTarget(null);
      patchSlice((current) => ({
        ...current,
        detachedSessionId: sessionId,
        selectedSessionId: sessionId,
        sessionView: "detail",
      }));
      applyReturnOrigin(options);
    },
    [applyReturnOrigin, patchSlice],
  );

  const syncResolvedSessionId = useCallback(
    (canonicalSessionId: string) => {
      patchSlice((current) => ({
        ...current,
        detachedSessionId: current.detachedSessionId
          ? canonicalSessionId
          : current.detachedSessionId,
        selectedSessionId: canonicalSessionId,
      }));
    },
    [patchSlice],
  );

  const closeSession = useCallback(() => {
    clearSessionDetail();
    setActiveSearchTarget(null);
    markDetached(null);
    setSelectedSessionId(null);
    setSessionView("browser");
    setReturnStack([]);
  }, [
    clearSessionDetail,
    markDetached,
    setSelectedSessionId,
    setSessionView,
    setReturnStack,
  ]);

  /**
   * 打开会话详情。正常情况下把返回栈重置为 `[{kind:"browser"}]`（从列表进入）；
   * `preserveReturnStack` 是为「子会话返回父会话」准备的例外：父会话切换属于同一条
   * 回退链内部的一步，必须保留底层 memory / search-dialog 来源，等下一次返回继续消费。
   */
  const openSession = useCallback(
    (sessionId: string, options?: { preserveReturnStack?: boolean }) => {
      clearSessionDetail();
      markDetached(null);
      setSelectedSessionId(sessionId);
      setActiveSearchTarget(null);
      setSessionView("detail");
      if (!options?.preserveReturnStack) {
        setReturnStack([{ kind: "browser" }]);
      }
    },
    [
      clearSessionDetail,
      markDetached,
      setSelectedSessionId,
      setSessionView,
      setReturnStack,
    ],
  );

  /**
   * 打开不在会话目录里的子代理会话：保留选择，不参与目录对账清理。
   */
  const openDetachedSession = useCallback(
    (sessionId: string, options?: ConversationReturnOriginOptions) => {
      clearSessionDetail();
      markDetached(sessionId);
      setSelectedSessionId(sessionId);
      setActiveSearchTarget(null);
      setSessionView("detail");
      applyReturnOrigin(options);
    },
    [
      applyReturnOrigin,
      clearSessionDetail,
      markDetached,
      setSelectedSessionId,
      setSessionView,
    ],
  );

  const selectApp = useCallback(
    (appId: string) => {
      setSelectedAppId(appId);
      setSelectedProjectKey(null);
    },
    [setSelectedAppId, setSelectedProjectKey],
  );

  const selectProject = useCallback(
    (projectKey: string | null) => {
      setSelectedProjectKey(projectKey);
    },
    [setSelectedProjectKey],
  );

  const selectTurn = useCallback(
    (turnId: string | null) => {
      setSelectedTurnId(turnId);
    },
    [setSelectedTurnId],
  );

  const showSessionBrowser = useCallback(() => {
    setSessionView("browser");
  }, [setSessionView]);

  const reconcileAppSelection = useCallback(
    (appIds: readonly string[], fallbackAppId: string | null) => {
      patchSlice((current) => ({
        ...current,
        selectedAppId:
          current.selectedAppId && appIds.includes(current.selectedAppId)
            ? current.selectedAppId
            : fallbackAppId,
      }));
    },
    [patchSlice],
  );

  const reconcileProjectSelection = useCallback(
    (projectKeys: readonly string[], fallbackProjectKey: string | null) => {
      patchSlice((current) => ({
        ...current,
        selectedProjectKey:
          current.selectedProjectKey &&
          projectKeys.includes(current.selectedProjectKey)
            ? current.selectedProjectKey
            : fallbackProjectKey,
      }));
    },
    [patchSlice],
  );

  const reconcileSessionSelection = useCallback(
    (sessionIds: readonly string[]) => {
      patchSlice((current) => {
        const currentSessionId = current.selectedSessionId;
        if (!currentSessionId) return current;
        if (sessionIds.includes(currentSessionId)) return current;
        // 按需打开的子代理会话本来就不在目录里，保留它直到用户显式返回。
        if (currentSessionId === current.detachedSessionId) return current;
        return { ...current, selectedSessionId: null };
      });
    },
    [patchSlice],
  );

  const reconcileTurnSelection = useCallback(
    (turnIds: readonly string[], preferredTurnId?: string | null) => {
      const availableIds = new Set(turnIds);
      patchSlice((current) => {
        const preferred = preferredTurnId ?? current.selectedQuestionId;
        const nextTurnId =
          preferred && availableIds.has(preferred)
            ? preferred
            : (turnIds[0] ?? null);
        return { ...current, selectedQuestionId: nextTurnId };
      });
      setSelectedTurnIds((current) => {
        const next = new Set(
          [...current].filter((turnId) => availableIds.has(turnId)),
        );
        return next.size === current.size ? current : next;
      });
    },
    [patchSlice],
  );

  const openConversationTarget = useCallback(
    (
      target: ConversationOpenTarget,
      options?: ConversationReturnOriginOptions,
    ) => {
      clearSessionDetail();
      setActiveSearchTarget(target.searchTarget ?? null);
      patchSlice((current) => ({
        ...current,
        detachedSessionId: null,
        selectedAppId: target.appId,
        selectedProjectKey: target.projectKey,
        selectedQuestionId: target.turnId,
        selectedSessionId: target.sessionId,
        sessionView: "detail",
      }));
      applyReturnOrigin(options);
    },
    [applyReturnOrigin, clearSessionDetail, patchSlice],
  );

  const focusSearchTarget = useCallback(
    (target: ConversationSearchTarget, visibleType?: string) => {
      setActiveSearchTarget(target);
      patchSlice((current) => ({
        ...current,
        contentVisibility: visibleType
          ? { ...current.contentVisibility, [visibleType]: true }
          : current.contentVisibility,
        selectedQuestionId: target.turnId,
      }));
    },
    [patchSlice],
  );

  const updateContentVisibility = useCallback(
    (type: string, checked: boolean) => {
      patchSlice((current) => ({
        ...current,
        contentVisibility: { ...current.contentVisibility, [type]: checked },
      }));
    },
    [patchSlice],
  );

  /** 清空当前窗口全部显式覆写，立即回归全局默认显示配置。 */
  const resetContentVisibility = useCallback(() => {
    patchSlice((current) =>
      Object.keys(current.contentVisibility).length === 0
        ? current
        : { ...current, contentVisibility: {} },
    );
  }, [patchSlice]);

  const toggleTurnSelection = useCallback(
    (turnId: string, checked: boolean) => {
      setSelectedTurnIds((current) => {
        const next = new Set(current);
        if (checked) next.add(turnId);
        else next.delete(turnId);
        return next;
      });
    },
    [],
  );

  const showAllContentSearchCardTypes = useCallback(() => {
    setContentSearchCardKinds([]);
    setContentSearchSemanticRoles([]);
    setContentSearchIncludesPrompts(true);
  }, []);

  const toggleContentSearchCardKind = useCallback((kind: string) => {
    setContentSearchCardKinds((current) =>
      current.includes(kind)
        ? current.filter((candidate) => candidate !== kind)
        : [...current, kind],
    );
  }, []);

  const toggleContentSearchSemanticRole = useCallback((role: string) => {
    setContentSearchSemanticRoles((current) =>
      current.includes(role)
        ? current.filter((candidate) => candidate !== role)
        : [...current, role],
    );
  }, []);

  const toggleModelTagFilter = useCallback(
    (tagId: string) => {
      patchSlice((current) => ({
        ...current,
        selectedModelTagIds: current.selectedModelTagIds.includes(tagId)
          ? current.selectedModelTagIds.filter(
              (candidate) => candidate !== tagId,
            )
          : [...current.selectedModelTagIds, tagId],
      }));
    },
    [patchSlice],
  );

  const clearModelTagFilters = useCallback(() => {
    patchSlice((current) =>
      current.selectedModelTagIds.length === 0
        ? current
        : { ...current, selectedModelTagIds: [] },
    );
  }, [patchSlice]);

  const toggleSkillFilter = useCallback(
    (skillId: string) => {
      patchSlice((current) => ({
        ...current,
        selectedSkillIds: current.selectedSkillIds.includes(skillId)
          ? current.selectedSkillIds.filter(
              (candidate) => candidate !== skillId,
            )
          : [...current.selectedSkillIds, skillId],
      }));
    },
    [patchSlice],
  );

  const clearSkillFilters = useCallback(() => {
    patchSlice((current) =>
      current.selectedSkillIds.length === 0
        ? current
        : { ...current, selectedSkillIds: [] },
    );
  }, [patchSlice]);

  const pruneSkillFilters = useCallback(
    (validIds: readonly string[]) => {
      const validIdSet = new Set(validIds);
      patchSlice((current) => {
        const next = current.selectedSkillIds.filter((skillId) =>
          validIdSet.has(skillId),
        );
        return next.length === current.selectedSkillIds.length
          ? current
          : { ...current, selectedSkillIds: next };
      });
    },
    [patchSlice],
  );

  /** 设置页删改标签后，用现有合法 ID 对账，避免幽灵筛选锁死列表。 */
  const pruneModelTagFilters = useCallback(
    (validIds: readonly string[]) => {
      const validIdSet = new Set(validIds);
      patchSlice((current) => {
        const next = current.selectedModelTagIds.filter((tagId) =>
          validIdSet.has(tagId),
        );
        return next.length === current.selectedModelTagIds.length
          ? current
          : { ...current, selectedModelTagIds: next };
      });
    },
    [patchSlice],
  );

  /**
   * recordKind 是同一组件实例内的真实切换（而非首次挂载）时才清理一次性操作态。
   * 持久选择与筛选由 Store 分槽各自持有，不再在挂载/切换时清空。
   */
  const previousRecordKindRef = useRef(recordKind);
  useEffect(() => {
    if (previousRecordKindRef.current === recordKind) return;
    previousRecordKindRef.current = recordKind;
    setSelectedTurnIds(new Set());
    setContentQuery("");
    setContentSearchAdapterId(null);
    setContentSearchCardKinds([]);
    setContentSearchSemanticRoles([]);
    setContentSearchIncludesPrompts(true);
    setContentSearchResult(null);
    setContentSearchLoading(false);
    setContentSearchLoadingMore(false);
    setActiveSearchTarget(null);
    setExportDialog(null);
    setImportDialogOpen(false);
    setOutputRoot(
      recordKind === "web"
        ? "~/Desktop/assetiweave-web-records"
        : "~/Desktop/assetiweave-conversations",
    );
  }, [recordKind]);

  return {
    activeSearchTarget,
    appSettings,
    clearModelTagFilters,
    clearSkillFilters,
    clearSessionDetail,
    closeSession,
    contentQuery,
    contentSearchAdapterId,
    contentSearchCardKinds,
    contentSearchIncludesPrompts,
    contentSearchLoading,
    contentSearchLoadingMore,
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
    focusSearchTarget,
    openConversationTarget,
    openDetachedSession,
    openJumpSession,
    openSession,
    outputRoot,
    pruneModelTagFilters,
    pruneSkillFilters,
    popReturnOrigin,
    query,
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
    setContentSearchAdapterId,
    setContentSearchCardKinds,
    setContentSearchIncludesPrompts,
    setContentSearchLoading,
    setContentSearchLoadingMore,
    setContentSearchResult,
    setContentSearchSemanticRoles,
    setExportDialog,
    setExportVisibility,
    setExporting,
    setImportDialogOpen,
    setOutputRoot,
    setQuery: setQueryValue,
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
    reconcileAppSelection,
    reconcileProjectSelection,
    reconcileTurnSelection,
    reconcileSessionSelection,
    resetContentVisibility,
    updateContentVisibility,
  };
}
