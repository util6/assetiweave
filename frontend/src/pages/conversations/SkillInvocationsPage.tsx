import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { MessageSquareText, Sparkles, Wrench } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { skillLocalPathRemappingsQueryOptions } from "../../app/query/catalogQueries";
import {
  conversationSkillInvocationOverviewQueryOptions,
  conversationSkillInvocationSessionsInfiniteQueryOptions,
  flattenSkillInvocationSessionPages,
} from "../../app/query/conversationQueries";
import { PageMetrics } from "../../components/common/PageMetrics";
import {
  PrimaryScrollRestorer,
  RenderActivityProvider,
  useRestoredScrollTop,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
  type VirtualizedCollectionHandle,
} from "../../components/common/rendering";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import {
  ColumnPanel,
  EmptyPanel,
} from "../../components/conversations/ConversationColumns";
import {
  ConversationListSkeleton,
  ConversationLoadingState,
} from "../../components/conversations/ConversationSkeleton";
import {
  SkillInvocationRowCard,
  SkillInvocationRowSkeleton,
  SkillRemappingRowCard,
  SkillSessionHitCard,
  SkillSessionHitSkeleton,
  SkillSessionSubheader,
} from "../../components/conversations/skillInvocations/SkillInvocationRowCards";
import { SkillInvocationsToolbar } from "../../components/conversations/skillInvocations/SkillInvocationsToolbar";
import { Badge } from "../../components/foundation/Badge";
import { PageHeader } from "../../components/foundation/PageHeader";
import {
  ResizableColumns,
  type ResizableColumnConfig,
} from "../../components/layout/ResizableColumns";
import { SkillPathRemapDialog } from "../../components/skills/SkillPathRemapDialog";
import { Button } from "../../components/ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { startConversationSkillBackfill } from "../../services/conversations";
import { notify } from "../../store/notifications/notificationStore";
import {
  useConversationUiStore,
  type SelectedSkillInvocationTarget,
} from "../../store/ui/conversationUiStore";
import type { AppShortcut } from "../../types";
import type {
  ConversationSkillInvocationSummary,
  ConversationSkillNeedsRemappingItem,
} from "../../types/skillInvocations";

const SKILL_INVOCATION_COLUMNS: ResizableColumnConfig[] = [
  { defaultWeight: 0.34, minSize: "260px", maxSize: "460px" },
  { defaultWeight: 0.66, minSize: "360px" },
];

function selectionKey(target: SelectedSkillInvocationTarget | null): string {
  if (!target) return "";
  if (target.skillId) return `skill:${target.skillId}`;
  if (target.rawPathKey) return `remap:${target.rawPathKey}`;
  return "";
}

export function SkillInvocationsPage({
  appShortcuts,
  onJumpToTurn,
  onManualOpen,
}: {
  appShortcuts?: readonly AppShortcut[] | null;
  onJumpToTurn: (target: {
    sessionId: string;
    turnId: string;
    origin: SelectedSkillInvocationTarget;
  }) => void;
  onManualOpen?: () => void;
}) {
  const { t } = useI18n();
  const query = useConversationUiStore((state) => state.skillInvocationsQuery);
  const setQuery = useConversationUiStore(
    (state) => state.setSkillInvocationsQuery,
  );
  const sessionQuery = useConversationUiStore(
    (state) => state.skillInvocationsSessionQuery,
  );
  const setSessionQuery = useConversationUiStore(
    (state) => state.setSkillInvocationsSessionQuery,
  );
  const filter = useConversationUiStore(
    (state) => state.skillInvocationsFilter,
  );
  const setFilter = useConversationUiStore(
    (state) => state.setSkillInvocationsFilter,
  );
  const setListScrollTop = useConversationUiStore(
    (state) => state.setSkillInvocationsListScrollTop,
  );
  const setSessionsScrollTop = useConversationUiStore(
    (state) => state.setSkillInvocationsSessionsScrollTop,
  );
  const [initialListScrollTop] = useState(
    () => useConversationUiStore.getState().skillInvocationsListScrollTop,
  );
  const [initialSessionsScrollTop] = useState(
    () => useConversationUiStore.getState().skillInvocationsSessionsScrollTop,
  );
  const reportListScrollTop = useRafScrollReporter(setListScrollTop);
  const reportSessionsScrollTop = useRafScrollReporter(setSessionsScrollTop);
  const [backfilling, setBackfilling] = useState(false);
  const [remapModal, setRemapModal] = useState<{
    rawPath: string | null;
    rawPathKey: string | null;
    skillSlug: string | null;
  } | null>(null);

  const skillListScrollRef = useRef<HTMLDivElement | null>(null);
  const sessionListScrollRef = useRef<HTMLDivElement | null>(null);
  const skillListVirtualRef = useRef<VirtualizedCollectionHandle | null>(null);
  const loadMoreSessionsRef = useRef<HTMLDivElement | null>(null);

  const taskCenter = useOptionalTaskCenter();
  const isBackfillRunning =
    backfilling ||
    (taskCenter?.tasks.some(
      (task) =>
        task.category === "conversation/skill_backfill" &&
        (task.state === "pending" ||
          task.state === "running" ||
          task.state === "cancelling"),
    ) ??
      false);

  const remappingsQuery = useQuery(skillLocalPathRemappingsQueryOptions());
  const savedRemappingsCount = remappingsQuery.data?.length ?? 0;
  const selectedTarget = useConversationUiStore(
    (state) => state.selectedSkillInvocationTarget,
  );
  const setSelectedTarget = useConversationUiStore(
    (state) => state.setSelectedSkillInvocationTarget,
  );

  const overviewQuery = useQuery(
    conversationSkillInvocationOverviewQueryOptions(query, filter),
  );
  const overview = overviewQuery.data;
  const skills = useMemo(() => overview?.skills ?? [], [overview?.skills]);
  const remappings = useMemo(
    () => overview?.needs_remapping ?? [],
    [overview?.needs_remapping],
  );

  const resolvedSelection =
    useMemo<SelectedSkillInvocationTarget | null>(() => {
      if (selectedTarget?.skillId) {
        if (skills.some((s) => s.skill_id === selectedTarget.skillId)) {
          return selectedTarget;
        }
      }
      if (selectedTarget?.rawPathKey) {
        if (
          remappings.some((r) => r.raw_path_key === selectedTarget.rawPathKey)
        ) {
          return selectedTarget;
        }
      }
      if (filter === "needs_remapping") {
        return remappings[0]
          ? { rawPathKey: remappings[0].raw_path_key, skillId: null }
          : null;
      }
      if (skills[0]) {
        return { skillId: skills[0].skill_id, rawPathKey: null };
      }
      if (remappings[0]) {
        return { rawPathKey: remappings[0].raw_path_key, skillId: null };
      }
      return null;
    }, [filter, remappings, selectedTarget, skills]);

  useEffect(() => {
    if (!resolvedSelection) {
      if (filter === "needs_remapping" && selectedTarget?.rawPathKey) {
        setSelectedTarget(null);
      }
      return;
    }
    if (selectionKey(resolvedSelection) !== selectionKey(selectedTarget)) {
      setSelectedTarget(resolvedSelection);
    }
  }, [filter, resolvedSelection, selectedTarget, setSelectedTarget]);

  useEffect(() => {
    const skillId = resolvedSelection?.skillId;
    if (!skillId) return;
    skillListVirtualRef.current?.scrollToKey(skillId, {
      align: "center",
      behavior: "smooth",
    });
  }, [resolvedSelection?.skillId, skills]);

  const activeSkill = useMemo<ConversationSkillInvocationSummary | null>(
    () =>
      resolvedSelection?.skillId
        ? (skills.find((s) => s.skill_id === resolvedSelection.skillId) ?? null)
        : null,
    [resolvedSelection?.skillId, skills],
  );
  const activeRemapping = useMemo<ConversationSkillNeedsRemappingItem | null>(
    () =>
      resolvedSelection?.rawPathKey
        ? (remappings.find(
            (r) => r.raw_path_key === resolvedSelection.rawPathKey,
          ) ?? null)
        : null,
    [remappings, resolvedSelection?.rawPathKey],
  );

  const sessionsQuery = useInfiniteQuery(
    conversationSkillInvocationSessionsInfiniteQueryOptions(
      resolvedSelection?.skillId ?? null,
      resolvedSelection?.rawPathKey ?? null,
      sessionQuery,
      true,
    ),
  );
  const hits = useMemo(
    () => flattenSkillInvocationSessionPages(sessionsQuery.data?.pages),
    [sessionsQuery.data?.pages],
  );
  const totalSessions =
    sessionsQuery.data?.pages[sessionsQuery.data.pages.length - 1]
      ?.total_sessions ?? hits.length;
  const hasMoreSessions = Boolean(sessionsQuery.hasNextPage);
  const loadingMoreSessions = sessionsQuery.isFetchingNextPage;
  const isFetchNextPageError = sessionsQuery.isFetchNextPageError;
  const fetchNextSessionsPage = sessionsQuery.fetchNextPage;

  useEffect(() => {
    if (
      !hasMoreSessions ||
      loadingMoreSessions ||
      isFetchNextPageError ||
      typeof IntersectionObserver !== "function"
    ) {
      return;
    }
    const target = loadMoreSessionsRef.current;
    const root = sessionListScrollRef.current;
    if (!target || !root) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          void fetchNextSessionsPage();
        }
      },
      { root, rootMargin: "240px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [
    fetchNextSessionsPage,
    hasMoreSessions,
    isFetchNextPageError,
    loadingMoreSessions,
  ]);

  async function handleStartBackfill() {
    if (isBackfillRunning) return;
    setBackfilling(true);
    try {
      // Background task feedback is delivered silently via Task Center.
      await startConversationSkillBackfill();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notify.error(
        t("conversation.skillInvocations.backfillErrorToast", { message }),
      );
    } finally {
      setBackfilling(false);
    }
  }

  const sessionSubheader =
    activeSkill || activeRemapping ? (
      <SkillSessionSubheader
        activeRemapping={activeRemapping}
        activeSkill={activeSkill}
        t={t}
      />
    ) : undefined;

  const isOverviewPending = overviewQuery.isPending;
  const isSessionsInitialPending =
    Boolean(resolvedSelection) &&
    (sessionsQuery.isPending ||
      (!sessionsQuery.data && sessionsQuery.isFetching));
  const skillsVirtualized =
    renderingFlags.conversationListVirtualization &&
    skills.length >= VIRTUALIZATION_MIN_ITEMS;
  const hitsVirtualized =
    renderingFlags.conversationListVirtualization &&
    hits.length >= VIRTUALIZATION_MIN_ITEMS;

  useRestoredScrollTop({
    ready: skills.length > 0 || remappings.length > 0,
    resetKey: "skill-invocations-list",
    scrollElementRef: skillListScrollRef,
    targetScrollTop: initialListScrollTop,
    virtualized: skillsVirtualized,
  });

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={
            <PageMetrics
              metrics={[
                {
                  label: t("conversation.skillInvocations.metricSkills"),
                  value: overview?.total_invoked_skills ?? 0,
                },
                {
                  label: t("conversation.skillInvocations.metricTurns"),
                  value: overview?.total_turn_invocations ?? 0,
                },
                {
                  label: t("conversation.skillInvocations.metricRemapping"),
                  value: overview?.total_needs_remapping ?? 0,
                },
              ]}
            />
          }
          description={t("conversation.skillInvocations.description")}
          eyebrow={t("conversation.skillInvocations.eyebrow")}
          icon={<Sparkles className="size-4" />}
          title={t("conversation.skillInvocations.title")}
          titleAction={
            onManualOpen ? (
              <ManualHelpButton onOpen={onManualOpen} />
            ) : undefined
          }
        />
      }
      toolbar={
        <SkillInvocationsToolbar
          filter={filter}
          isBackfillRunning={isBackfillRunning}
          onFilterChange={setFilter}
          onOpenRemappings={() =>
            setRemapModal({
              rawPath: null,
              rawPathKey: null,
              skillSlug: null,
            })
          }
          onQueryChange={setQuery}
          onSessionQueryChange={setSessionQuery}
          onStartBackfill={() => void handleStartBackfill()}
          query={query}
          savedRemappingsCount={savedRemappingsCount}
          sessionQuery={sessionQuery}
          t={t}
        />
      }
    >
      <PrimaryScrollRestorer
        ready={hits.length > 0}
        resetKey={
          selectionKey(resolvedSelection) || "skill-invocations-sessions"
        }
        scrollElementRef={sessionListScrollRef}
        targetScrollTop={initialSessionsScrollTop}
        virtualized={hitsVirtualized}
      />
      <ResizableColumns
        ariaLabel={t("layout.resizeColumns")}
        className="conversation-surface h-full min-h-0 flex-1 rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]"
        columns={SKILL_INVOCATION_COLUMNS}
        handleClassName="max-[960px]:hidden"
        minimumWidth={640}
        responsiveClassName="max-[960px]:w-full max-[960px]:grid-cols-1"
        scrollBarLabel={t("layout.scrollColumns")}
        scrollBarMode="auto"
        scrollLeftLabel={t("layout.scrollColumnsLeft")}
        scrollRightLabel={t("layout.scrollColumnsRight")}
        storageKey="assetiweave.skillInvocationsColumns.v1"
      >
        <ColumnPanel
          badge={
            filter === "needs_remapping" ? (
              <Badge tone="conflict">{remappings.length}</Badge>
            ) : (
              <Badge tone="neutral">{skills.length}</Badge>
            )
          }
          icon={<Sparkles size={16} />}
          onScroll={(event) =>
            reportListScrollTop(event.currentTarget.scrollTop)
          }
          scrollRef={skillListScrollRef}
          scrollRole="local"
          title={t("conversation.skillInvocations.skillsColumnTitle")}
        >
          <div className="min-w-0 p-2.5">
            {isOverviewPending ? (
              <ConversationListSkeleton />
            ) : (
              <>
                {filter !== "needs_remapping" ? (
                  skills.length === 0 ? (
                    <EmptyPanel>
                      {t("conversation.skillInvocations.emptySkills")}
                    </EmptyPanel>
                  ) : (
                    <RenderActivityProvider
                      scrollElementRef={skillListScrollRef}
                    >
                      <div className="render-safe-scroll-content">
                        <VirtualizedCollection
                          className={
                            skillsVirtualized
                              ? undefined
                              : "flex min-w-0 flex-col gap-1.5"
                          }
                          deferredRenderingEnabled={
                            renderingFlags.deferredSkeletonRendering &&
                            skillsVirtualized
                          }
                          enabled={
                            renderingFlags.conversationListVirtualization
                          }
                          estimateSize={66}
                          fallback={() => <SkillInvocationRowSkeleton />}
                          gap={6}
                          getItemKey={(skill) => skill.skill_id}
                          items={skills}
                          minItems={VIRTUALIZATION_MIN_ITEMS}
                          ref={skillListVirtualRef}
                          renderItem={(skill) => (
                            <SkillInvocationRowCard
                              onSelect={() =>
                                setSelectedTarget({
                                  skillId: skill.skill_id,
                                  rawPathKey: null,
                                })
                              }
                              selected={
                                resolvedSelection?.skillId === skill.skill_id
                              }
                              skill={skill}
                              t={t}
                            />
                          )}
                          scrollElementRef={skillListScrollRef}
                          size="compact"
                        />
                      </div>
                    </RenderActivityProvider>
                  )
                ) : null}

                {remappings.length > 0 ? (
                  <div className={filter === "needs_remapping" ? "" : "mt-4"}>
                    <div className="mb-1.5 flex items-center gap-1.5 px-2 text-caption font-semibold text-status-conflict">
                      <Wrench className="size-3.5 shrink-0" />
                      <span>
                        {t("conversation.skillInvocations.remappingSection")}
                      </span>
                    </div>
                    <div className="flex min-w-0 flex-col gap-1.5">
                      {remappings.map((item) => (
                        <SkillRemappingRowCard
                          item={item}
                          key={item.raw_path_key}
                          onSelect={() =>
                            setSelectedTarget({
                              skillId: null,
                              rawPathKey: item.raw_path_key,
                            })
                          }
                          selected={
                            resolvedSelection?.rawPathKey === item.raw_path_key
                          }
                          t={t}
                        />
                      ))}
                    </div>
                  </div>
                ) : filter === "needs_remapping" ? (
                  <EmptyPanel>
                    {t("conversation.skillInvocations.emptyRemapping")}
                  </EmptyPanel>
                ) : null}
              </>
            )}
          </div>
        </ColumnPanel>

        <ColumnPanel
          actions={
            activeRemapping ? (
              <Button
                onClick={() =>
                  setRemapModal({
                    rawPath: activeRemapping.raw_skill_path,
                    rawPathKey: activeRemapping.raw_path_key,
                    skillSlug: activeRemapping.skill_slug,
                  })
                }
                size="sm"
                type="button"
                variant="default"
              >
                <Wrench className="mr-1.5 size-3.5" />
                {t("conversation.skillPill.remapAction")}
              </Button>
            ) : undefined
          }
          badge={
            resolvedSelection && totalSessions > 0 ? (
              <Badge tone="neutral">
                {t("conversation.skillInvocations.totalSessions", {
                  loaded: hits.length,
                  total: totalSessions,
                })}
              </Badge>
            ) : undefined
          }
          icon={<MessageSquareText size={16} />}
          onScroll={(event) =>
            reportSessionsScrollTop(event.currentTarget.scrollTop)
          }
          scrollRef={sessionListScrollRef}
          scrollRole="primary"
          subheader={sessionSubheader}
          title={t("conversation.skillInvocations.sessionsColumnTitle")}
        >
          <div className="min-w-0 p-4">
            {!resolvedSelection ? (
              <EmptyPanel>
                {t("conversation.skillInvocations.selectPrompt")}
              </EmptyPanel>
            ) : isSessionsInitialPending ? (
              <ConversationLoadingState
                label={t("conversation.skillInvocations.loadingSessions")}
              />
            ) : hits.length === 0 && !sessionsQuery.isFetching ? (
              <EmptyPanel>
                {t("conversation.skillInvocations.emptyHits")}
              </EmptyPanel>
            ) : (
              <RenderActivityProvider scrollElementRef={sessionListScrollRef}>
                <div className="render-safe-scroll-content grid min-w-0 grid-cols-1 gap-3">
                  <VirtualizedCollection
                    className={
                      hitsVirtualized
                        ? undefined
                        : "grid min-w-0 grid-cols-1 gap-3"
                    }
                    contentVisibilityContainmentEnabled={
                      renderingFlags.sessionCardContentVisibilityContainment
                    }
                    deferredRenderingEnabled={
                      renderingFlags.deferredSkeletonRendering &&
                      hitsVirtualized
                    }
                    enabled={renderingFlags.conversationListVirtualization}
                    estimateSize={172}
                    fallback={() => <SkillSessionHitSkeleton />}
                    gap={12}
                    getItemKey={(session) => session.session_id}
                    items={hits}
                    minItems={VIRTUALIZATION_MIN_ITEMS}
                    renderItem={(session) => (
                      <SkillSessionHitCard
                        appShortcuts={appShortcuts}
                        onJumpToTurn={onJumpToTurn}
                        origin={resolvedSelection}
                        session={session}
                        t={t}
                      />
                    )}
                    scrollElementRef={sessionListScrollRef}
                    size="regular"
                  />
                  {hasMoreSessions ? (
                    <div
                      className="flex justify-center py-2"
                      ref={loadMoreSessionsRef}
                    >
                      <Button
                        disabled={loadingMoreSessions}
                        onClick={() => {
                          if (!loadingMoreSessions) {
                            void fetchNextSessionsPage();
                          }
                        }}
                        size="sm"
                        type="button"
                        variant="outline"
                      >
                        {loadingMoreSessions
                          ? t("conversation.session.loadingMore")
                          : t("conversation.session.loadMore")}
                      </Button>
                    </div>
                  ) : null}
                </div>
              </RenderActivityProvider>
            )}
          </div>
        </ColumnPanel>
      </ResizableColumns>
      {remapModal ? (
        <SkillPathRemapDialog
          onClose={() => setRemapModal(null)}
          open
          rawPath={remapModal.rawPath}
          rawPathKey={remapModal.rawPathKey}
          skillSlug={remapModal.skillSlug}
        />
      ) : null}
    </WorkspacePageShell>
  );
}
