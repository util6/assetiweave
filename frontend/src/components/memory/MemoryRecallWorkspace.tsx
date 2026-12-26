import {
  Brain,
  CheckCircle2,
  Clock,
  LoaderCircle,
  MessageCircle,
  Plus,
  Search,
  Square,
  XCircle,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  memoryKeys,
  memoryRecallSessionQueryOptions,
} from "../../app/query/memoryQueries";
import {
  cancelMemoryRecallTurn,
  createMemoryRecallSession,
  emptyMemoryScope,
  getMemoryRecallSession,
  searchMemoryRecall,
  sendMemoryRecallTurn,
} from "../../services/memory";
import { notify } from "../../store/notifications/notificationStore";
import { useMemoryUiStore } from "../../store/ui/memoryUiStore";
import type {
  MemoryNavigationTarget,
  MemoryRecallContentReference,
  MemoryRecallSession,
  MemoryRecallTurn,
} from "../../types/memory";
import type { Translator } from "../../i18n/I18nProvider";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { AppSkeleton } from "../foundation/skeleton";
import { ResizableColumns } from "../layout/ResizableColumns";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { useCollapsibleHeader } from "../common/CollapsibleHeader";
import {
  RenderActivityProvider,
  RenderSafeScrollSurface,
  useRestoredScrollTop,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
} from "../common/rendering";
import { Button } from "../ui/button";
import { Input } from "../ui/input";

/** 会话已失效（后端清理/重启）时的自动重建上限，避免异常态下无限建会话。 */
const MAX_AUTO_CREATE_ATTEMPTS = 2;

export function MemoryRecallWorkspace({
  onNavigate,
  t,
}: {
  onNavigate?: (target: MemoryNavigationTarget) => void;
  t: Translator;
}) {
  const queryClient = useQueryClient();

  const collapsible = useCollapsibleHeader();
  const recallScrollRef = useRef<HTMLDivElement | null>(null);
  const recallSessionId = useMemoryUiStore((state) => state.recallSessionId);
  const setRecallSessionId = useMemoryUiStore(
    (state) => state.setRecallSessionId,
  );
  const projectPath = useMemoryUiStore((state) => state.recallProjectPath);
  const setProjectPath = useMemoryUiStore(
    (state) => state.setRecallProjectPath,
  );
  const query = useMemoryUiStore((state) => state.recallDraft);
  const setQuery = useMemoryUiStore((state) => state.setRecallDraft);
  const setRecallScrollTop = useMemoryUiStore(
    (state) => state.setRecallScrollTop,
  );
  const [initialRecallScrollTop] = useState(
    () => useMemoryUiStore.getState().recallScrollTop,
  );
  const reportRecallScrollTop = useRafScrollReporter(setRecallScrollTop);

  const [busy, setBusy] = useState(false);
  const [creating, setCreating] = useState(!recallSessionId);
  const [initialSessionError, setInitialSessionError] = useState<string | null>(
    null,
  );
  const autoCreateAttemptsRef = useRef(0);
  const handledExpiredSessionsRef = useRef<Set<string>>(new Set());

  const sessionQuery = useQuery({
    ...memoryRecallSessionQueryOptions(recallSessionId ?? "none"),
    enabled: Boolean(recallSessionId),
  });
  const session = recallSessionId ? (sessionQuery.data ?? null) : null;
  const loading = recallSessionId
    ? sessionQuery.isLoading && !session
    : creating;
  const turnsVirtualized =
    (session?.turns.length ?? 0) >= VIRTUALIZATION_MIN_ITEMS;

  useRestoredScrollTop({
    collapsible,
    ready: Boolean(session) && session!.turns.length > 0,
    resetKey: session?.id ?? "memory-recall",
    scrollElementRef: recallScrollRef,
    targetScrollTop: initialRecallScrollTop,
    virtualized: turnsVirtualized,
  });

  const cacheSession = useCallback(
    (next: MemoryRecallSession) => {
      queryClient.setQueryData(memoryKeys.recallSession(next.id), next);
      setInitialSessionError(null);
      setRecallSessionId(next.id);
    },
    [queryClient, setRecallSessionId],
  );

  // 首次进入（或用户显式新建后）才创建会话，切走再回来直接复用活跃会话。
  useEffect(() => {
    if (recallSessionId) return;
    if (autoCreateAttemptsRef.current >= MAX_AUTO_CREATE_ATTEMPTS) {
      setCreating(false);
      return;
    }
    autoCreateAttemptsRef.current += 1;
    let cancelled = false;
    setCreating(true);
    void createMemoryRecallSession(emptyMemoryScope())
      .then((nextSession) => {
        if (cancelled) return;
        queryClient.setQueryData(
          memoryKeys.recallSession(nextSession.id),
          nextSession,
        );
        setInitialSessionError(null);
        setRecallSessionId(nextSession.id);
      })
      .catch((createError) => {
        if (!cancelled) setInitialSessionError(errorMessage(createError));
      })
      .finally(() => {
        if (!cancelled) setCreating(false);
      });
    return () => {
      cancelled = true;
    };
  }, [queryClient, recallSessionId, setRecallSessionId]);

  // 后端会话已被清理时回退重建，而不是把用户永久钉在失效会话上。
  useEffect(() => {
    if (!recallSessionId) return;
    if (!sessionQuery.isSuccess || sessionQuery.data !== null) return;
    if (handledExpiredSessionsRef.current.has(recallSessionId)) return;
    handledExpiredSessionsRef.current.add(recallSessionId);
    setRecallSessionId(null);
  }, [
    recallSessionId,
    sessionQuery.data,
    sessionQuery.isSuccess,
    setRecallSessionId,
  ]);

  useEffect(() => {
    if (!session?.activeTurnId) return;
    const sessionId = session.id;
    let polling = false;
    const interval = window.setInterval(() => {
      if (polling) return;
      polling = true;
      void getMemoryRecallSession(sessionId)
        .then((next) => {
          if (next) {
            queryClient.setQueryData(memoryKeys.recallSession(next.id), next);
          }
        })
        .catch((pollError) => {
          notify.error(errorMessage(pollError), {
            dedupeKey: "memory.recall.poll-error",
          });
        })
        .finally(() => {
          polling = false;
        });
    }, 1000);
    return () => window.clearInterval(interval);
  }, [queryClient, session?.activeTurnId, session?.id]);

  async function startSession() {
    setBusy(true);
    try {
      const nextSession = await createMemoryRecallSession({
        ...emptyMemoryScope(),
        project_path: projectPath.trim() || null,
      });
      cacheSession(nextSession);
      setQuery("");
    } catch (startError) {
      notify.error(errorMessage(startError), {
        dedupeKey: "memory.recall.start-session-error",
      });
    } finally {
      setBusy(false);
    }
  }

  async function sendTurn() {
    if (!session || !query.trim() || session.activeTurnId) return;
    setBusy(true);
    try {
      cacheSession(await sendMemoryRecallTurn(session.id, query));
      setQuery("");
    } catch (sendError) {
      notify.error(errorMessage(sendError), {
        dedupeKey: "memory.recall.send-turn-error",
      });
    } finally {
      setBusy(false);
    }
  }

  async function cancelTurn() {
    const turnId = session?.activeTurnId;
    if (!turnId) return;
    setBusy(true);
    try {
      cacheSession(await cancelMemoryRecallTurn(turnId));
    } catch (cancelError) {
      notify.error(errorMessage(cancelError), {
        dedupeKey: "memory.recall.cancel-turn-error",
      });
    } finally {
      setBusy(false);
    }
  }

  if (loading) {
    return (
      <AppSkeleton
        label={t("common.loading")}
        layout="columns"
        layoutProps={{ columns: 2 }}
        scope="content"
      />
    );
  }
  if (!session) {
    return (
      <EmptyState
        description={
          initialSessionError ??
          (sessionQuery.error ? errorMessage(sessionQuery.error) : null) ??
          t("memory.recall.browserDescription")
        }
        icon={<Search size={20} />}
        title={t("memory.recall.browserTitle")}
      />
    );
  }

  const activeTurn = session.turns.find(
    (turn) => turn.id === session.activeTurnId,
  );

  return (
    <ResizableColumns
      className="h-full min-h-0 flex-1"
      columns={[
        { defaultWeight: 0.75, maxSize: "48%", minSize: 260 },
        { defaultWeight: 1.65, minSize: 360 },
      ]}
      handleClassName="max-xl:hidden"
      responsiveClassName="max-xl:!grid max-xl:!w-full max-xl:grid-cols-1 max-xl:gap-4"
      scrollBarMode="auto"
      separatorVariant="gap"
      storageKey="assetiweave.memoryRecallColumns.v1"
    >
      {/* 左栏：会话范围控制面板 */}
      <Panel
        className="flex h-full min-h-0 flex-col overflow-hidden p-4"
        variant="default"
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-theme-control-border/60 pb-3 text-title-sm font-semibold text-on-surface">
          <Brain className="size-4 text-primary" />
          <span>{t("memory.recall.session")}</span>
        </div>

        <RenderSafeScrollSurface
          className="mt-4 min-h-0 flex-1 pr-1"
          tabIndex={0}
        >
          <div className="flex flex-col gap-4">
            <label className="flex flex-col gap-1.5 text-body-sm">
              <span className="font-medium text-on-surface">
                {t("memory.recall.projectPath")}
              </span>
              <Input
                aria-label={t("memory.recall.projectPath")}
                disabled={session.turns.length > 0}
                onChange={(event) => setProjectPath(event.target.value)}
                placeholder={t("memory.recall.projectPlaceholder")}
                value={projectPath}
              />
            </label>

            <div className="flex flex-wrap gap-2">
              <Button
                disabled={busy || Boolean(session.activeTurnId)}
                onClick={() => void startSession()}
                size="sm"
                variant="outline"
              >
                <Plus className="mr-1.5 size-3.5" />
                {t("memory.recall.newSession")}
              </Button>
              {activeTurn ? (
                <Button
                  disabled={busy}
                  onClick={() => void cancelTurn()}
                  size="sm"
                  variant="destructive"
                >
                  <Square className="mr-1.5 size-3.5" />
                  {t("common.cancel")}
                </Button>
              ) : null}
            </div>

            <div className="flex flex-col gap-2 rounded-xl border border-theme-control-border/60 bg-theme-control/25 p-3.5 text-body-sm">
              <div className="flex items-center justify-between text-caption">
                <span className="text-on-surface-variant">
                  {t("memory.recall.turnCount")}:
                </span>
                <strong className="font-mono text-on-surface">
                  {session.turnCount}
                </strong>
              </div>
              <div className="flex items-center justify-between text-caption">
                <span className="text-on-surface-variant">
                  {t("memory.recall.agent")}:
                </span>
                <span className="font-mono text-on-surface">
                  {session.agentId}
                  {session.model ? ` · ${session.model}` : ""}
                </span>
              </div>
              <div className="flex items-center justify-between text-caption">
                <span className="text-on-surface-variant">
                  {t("memory.recall.status")}:
                </span>
                <span className="font-medium text-primary">
                  {turnStatusLabel(session, t)}
                </span>
              </div>
            </div>
          </div>
        </RenderSafeScrollSurface>
      </Panel>

      {/* 右栏：对话回溯工作区 */}
      <Panel
        className="flex h-full min-h-0 flex-1 flex-col overflow-hidden p-4"
        variant="default"
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-theme-control-border/60 pb-3 text-title-sm font-semibold text-on-surface">
          <MessageCircle className="size-4 text-primary" />
          <span>{t("memory.recall.conversation")}</span>
        </div>

        <div className="flex min-h-0 flex-1 flex-col gap-4 pt-3">
          <RenderSafeScrollSurface
            className="min-h-0 flex-1 pr-1"
            onScroll={(event) =>
              reportRecallScrollTop(event.currentTarget.scrollTop)
            }
            ref={recallScrollRef}
            scrollRole="primary"
            tabIndex={0}
          >
            {session.turns.length === 0 ? (
              <EmptyState
                description={t("memory.recall.emptyDescription")}
                icon={<MessageCircle size={20} />}
                title={t("memory.recall.emptyTitle")}
              />
            ) : (
              <RenderActivityProvider scrollElementRef={recallScrollRef}>
                <div className="render-safe-scroll-content">
                  <VirtualizedCollection
                    className={
                      session.turns.length >= VIRTUALIZATION_MIN_ITEMS
                        ? undefined
                        : "grid gap-3"
                    }
                    contentVisibilityContainmentEnabled={
                      renderingFlags.sessionCardContentVisibilityContainment
                    }
                    deferredRenderingEnabled={
                      renderingFlags.deferredSkeletonRendering &&
                      session.turns.length >= VIRTUALIZATION_MIN_ITEMS
                    }
                    estimateSize={180}
                    fallback={() => (
                      <div
                        aria-hidden="true"
                        className="h-36 animate-pulse rounded-2xl border border-theme-card-border/60 bg-theme-card/65 p-4"
                      />
                    )}
                    gap={12}
                    getItemKey={(turn) => turn.id}
                    items={session.turns}
                    minItems={VIRTUALIZATION_MIN_ITEMS}
                    renderItem={(turn) => (
                      <RecallTurn
                        onNavigate={(reference) =>
                          void openReference(
                            reference,
                            turn,
                            session,
                            onNavigate,
                          )
                        }
                        t={t}
                        turn={turn}
                      />
                    )}
                    scrollElementRef={recallScrollRef}
                    size="regular"
                  />
                </div>
              </RenderActivityProvider>
            )}
          </RenderSafeScrollSurface>

          <div className="flex shrink-0 flex-col gap-2.5 border-t border-theme-control-border/60 pt-3">
            <textarea
              aria-label={t("memory.recall.query")}
              className="min-h-20 w-full resize-none rounded-xl border border-theme-control-border bg-theme-control/40 p-3 text-body-sm text-on-surface outline-none placeholder:text-outline transition-all focus:border-primary focus:bg-theme-control/60"
              disabled={Boolean(session.activeTurnId) || busy}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                  event.preventDefault();
                  void sendTurn();
                }
              }}
              placeholder={t("memory.recall.queryPlaceholder")}
              value={query}
            />
            <div className="flex items-center justify-between gap-3">
              <span className="text-caption text-on-surface-variant">
                {t("memory.recall.sendHint")}
              </span>
              <Button
                disabled={
                  busy || Boolean(session.activeTurnId) || !query.trim()
                }
                onClick={() => void sendTurn()}
                size="sm"
              >
                {busy ? (
                  <LoaderCircle className="mr-1.5 size-3.5 animate-spin" />
                ) : (
                  <Search className="mr-1.5 size-3.5" />
                )}
                {t("memory.recall.send")}
              </Button>
            </div>
          </div>
        </div>
      </Panel>
    </ResizableColumns>
  );
}

function RecallTurn({
  onNavigate,
  t,
  turn,
}: {
  onNavigate: (reference: MemoryRecallContentReference) => void;
  t: Translator;
  turn: MemoryRecallTurn;
}) {
  return (
    <article className="flex flex-col gap-2.5 rounded-xl border border-theme-control-border/60 bg-surface-elevated/40 p-4 shadow-sm">
      <div className="flex items-center justify-between gap-3 text-caption text-on-surface-variant">
        <span className="font-semibold text-on-surface">
          {t("memory.recall.turn")} {turn.sequence + 1}
        </span>
        <span className="inline-flex items-center gap-1">
          {turn.status === "running" ? (
            <LoaderCircle className="size-3 animate-spin text-primary" />
          ) : turn.status === "completed" ? (
            <CheckCircle2 className="size-3 text-status-create" />
          ) : turn.status === "failed" ? (
            <XCircle className="size-3 text-status-remove" />
          ) : (
            <Clock className="size-3 text-outline" />
          )}
          <span>{turnStatusLabel(turn, t)}</span>
        </span>
      </div>

      <div className="rounded-lg bg-theme-control/40 px-3 py-2 text-body-sm text-on-surface">
        {turn.userText}
      </div>

      {turn.structuredOutput ? (
        <div className="flex flex-col gap-2.5 pt-1">
          <div className="whitespace-pre-wrap text-body-sm text-on-surface">
            {turn.structuredOutput.answer}
          </div>
          {turn.structuredOutput.contentReferences.length > 0 ? (
            <div className="flex flex-wrap gap-1.5">
              {turn.structuredOutput.contentReferences.map(
                (reference, index) => (
                  <Button
                    key={`${reference.blockId}:${index}`}
                    onClick={() => onNavigate(reference)}
                    size="sm"
                    variant="outline"
                  >
                    {t("memory.recall.openReference")} {index + 1}
                  </Button>
                ),
              )}
            </div>
          ) : null}
          {turn.structuredOutput.followUpSuggestions.length > 0 ? (
            <div className="flex flex-col gap-1 rounded-lg border border-theme-control-border/40 bg-theme-control/20 p-2.5 text-caption text-on-surface-variant">
              <span className="font-medium text-on-surface">
                {t("memory.recall.followUps")}
              </span>
              {turn.structuredOutput.followUpSuggestions.map((suggestion) => (
                <span key={suggestion}>· {suggestion}</span>
              ))}
            </div>
          ) : null}
        </div>
      ) : turn.lastError ? (
        <div className="rounded-lg border border-status-remove/30 bg-status-remove/10 p-2.5 text-caption text-status-remove">
          {turn.lastError}
        </div>
      ) : null}
    </article>
  );
}

function turnStatusLabel(
  value: MemoryRecallSession | MemoryRecallTurn,
  t?: Translator,
) {
  const status =
    "turns" in value
      ? (value.turns.find((turn) => turn.id === value.activeTurnId)?.status ??
        value.status)
      : value.status;
  if (!t) return status;
  return t(`memory.recall.status.${status}` as never);
}

async function openReference(
  reference: MemoryRecallContentReference,
  turn: MemoryRecallTurn,
  session: MemoryRecallSession,
  onNavigate: ((target: MemoryNavigationTarget) => void) | undefined,
) {
  if (!onNavigate) return;
  try {
    const result = await searchMemoryRecall({
      query: turn.userText,
      scope: session.scope,
      limit: 50,
    });
    const hit = result?.hits.find(
      (item) =>
        item.block_id === reference.blockId &&
        item.turn_id === reference.turnId,
    );
    if (!hit) {
      notify.error({
        messageKey: "memory.recall.referenceUnavailable",
        dedupeKey: "memory.recall.open-reference-error",
      });
      return;
    }
    onNavigate({
      record_kind: hit.record_kind,
      source_id: hit.source_id,
      session_id: hit.session_id,
      turn_id: hit.turn_id,
      part_id: hit.part_id,
      block_id: hit.block_id,
    });
  } catch (referenceError) {
    notify.error(errorMessage(referenceError), {
      dedupeKey: "memory.recall.open-reference-error",
    });
  }
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
