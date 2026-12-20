import { memo, useEffect, useMemo, useRef } from "react";
import {
  AppWindow,
  ChevronRight,
  Folder,
  PackageCheck,
  RefreshCw,
} from "lucide-react";
import {
  RenderActivityProvider,
  RenderSafeScrollSurface,
  useRestoredScrollTop,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
} from "../common/rendering";
import { AppBrandBadge } from "../apps/AppBrandBadge";
import { ResizableColumns } from "../layout/ResizableColumns";
import { useCollapsibleHeader } from "../common/CollapsibleHeader";
import { TruncatedText } from "../foundation/TruncatedText";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { findAppShortcut } from "../../config/appIdentity";
import { DEFAULT_COLUMN_MIN_WIDTH } from "../../store/settings/settingsSchema";
import type { Translator } from "../../i18n/I18nProvider";
import { abbreviateHomePath } from "../../utils/path";
import { iconButtonRecipe } from "../../theme/recipes";
import type {
  AppKind,
  AppShortcut,
  ConversationRecordKind,
  ConversationSessionListItem,
} from "../../types";
import { ShortIdChip } from "../common/ShortIdChip";
import { ColumnPanel, EmptyPanel } from "./ConversationColumns";
import { ModelTagBadgeGroup } from "./ModelTagBadge";

export interface ConversationAppSummary {
  appKind: AppKind | (string & {});
  id: string;
  name: string;
}

export interface ConversationAppSessionGroup {
  app: ConversationAppSummary;
  projectGroups: ConversationProjectSessionGroup[];
  sessions: ConversationSessionListItem[];
  turnCount: number;
}

export interface ConversationProjectSessionGroup {
  key: string;
  projectPath: string | null;
  sessions: ConversationSessionListItem[];
  turnCount: number;
}

export const AppSessionBrowser = memo(function AppSessionBrowser({
  active = true,
  appShortcuts,
  columnMinWidth = DEFAULT_COLUMN_MIN_WIDTH,
  completedAdapterIds,
  groups,
  hasMoreSessions = false,
  initialScrollTop,
  loadingMoreSessions = false,
  onAppSelect,
  onLoadMoreSessions,
  onProjectSelect,
  onScrollTopChange,
  onSessionOpen,
  recordKind = "session",
  selectedAppId,
  selectedProjectKey,
  syncingAdapterIds,
  t,
}: {
  active?: boolean;
  appShortcuts: AppShortcut[];
  columnMinWidth?: number;
  completedAdapterIds?: Set<string>;
  groups: ConversationAppSessionGroup[];
  hasMoreSessions?: boolean;
  /** 上次离开会话列表时的滚动位置，挂载后恢复一次。 */
  initialScrollTop?: number;
  loadingMoreSessions?: boolean;
  onAppSelect: (appId: string) => void;
  onLoadMoreSessions?: () => void;
  onProjectSelect: (projectKey: string) => void;
  onScrollTopChange?: (scrollTop: number) => void;
  onSessionOpen: (sessionId: string) => void;
  recordKind?: ConversationRecordKind;
  selectedAppId: string | null;
  selectedProjectKey: string | null;
  syncingAdapterIds?: Set<string>;
  t: Translator;
}) {
  const collapsible = useCollapsibleHeader();
  const reportScrollTop = useRafScrollReporter(onScrollTopChange);
  const sessionListScrollRef = useRef<HTMLDivElement>(null);
  const loadMoreSessionsRef = useRef<HTMLDivElement>(null);
  const showProjectColumn = recordKind !== "web";
  const selectedGroup =
    groups.find((group) => group.app.id === selectedAppId) ?? null;
  const selectedProjectGroup = showProjectColumn
    ? (selectedGroup?.projectGroups.find(
        (group) => group.key === selectedProjectKey,
      ) ??
      selectedGroup?.projectGroups[0] ??
      null)
    : selectedGroup
      ? {
          key: selectedGroup.app.id,
          projectPath: null,
          sessions: selectedGroup.sessions,
          turnCount: selectedGroup.turnCount,
        }
      : null;
  const selectedShortcut = selectedGroup
    ? findConversationAppShortcut(appShortcuts, selectedGroup.app)
    : null;
  const browserColumns = showProjectColumn
    ? [
        { defaultWeight: 0.3 },
        { defaultWeight: 0.62 },
        { defaultWeight: 1.08, minWidthScale: 1.25 },
      ]
    : [{ defaultWeight: 0.36 }, { defaultWeight: 1.64, minWidthScale: 1.25 }];
  const sessionHeaderTitle = showProjectColumn
    ? selectedProjectGroup
      ? projectGroupLabel(selectedProjectGroup, t)
      : t("conversation.project.select")
    : (selectedGroup?.app.name ?? t("conversation.app.select"));
  const emptySessionsMessage = showProjectColumn
    ? t("conversation.session.emptyForProject")
    : t("conversation.session.emptyForApp");
  const sessionListVirtualized =
    renderingFlags.conversationListVirtualization &&
    (selectedProjectGroup?.sessions.length ?? 0) >= VIRTUALIZATION_MIN_ITEMS;

  useRestoredScrollTop({
    active,
    collapsible,
    ready:
      groups.length > 0 && (selectedProjectGroup?.sessions.length ?? 0) > 0,
    scrollElementRef: sessionListScrollRef,
    targetScrollTop: initialScrollTop ?? 0,
    virtualized: sessionListVirtualized,
  });

  useEffect(() => {
    if (
      !active ||
      !hasMoreSessions ||
      loadingMoreSessions ||
      !onLoadMoreSessions ||
      typeof IntersectionObserver === "undefined"
    ) {
      return;
    }
    const target = loadMoreSessionsRef.current;
    if (!target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        onLoadMoreSessions();
      },
      {
        root: sessionListScrollRef.current,
        rootMargin: "320px 0px",
      },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [active, hasMoreSessions, loadingMoreSessions, onLoadMoreSessions]);

  return (
    <ResizableColumns
      ariaLabel={t("layout.resizeColumns")}
      className="conversation-session-browser conversation-surface mt-5 h-full min-h-0 flex-1 rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]"
      columns={browserColumns}
      handleClassName="max-[1040px]:hidden"
      minimumWidth={columnMinWidth}
      responsiveClassName="max-[1040px]:w-full max-[1040px]:grid-cols-1"
      scrollBarLabel={t("layout.scrollColumns")}
      scrollLeftLabel={t("layout.scrollColumnsLeft")}
      scrollRightLabel={t("layout.scrollColumnsRight")}
      storageKey={
        showProjectColumn
          ? "assetiweave.conversationBrowserColumns.v2"
          : "assetiweave.webRecordBrowserColumns.v1"
      }
    >
      <ColumnPanel
        title={t("conversation.column.apps")}
        icon={<AppWindow size={16} />}
      >
        {groups.length === 0 ? (
          <EmptyPanel>{t("conversation.app.empty")}</EmptyPanel>
        ) : (
          groups.map((group) => (
            <AppListItem
              completed={completedAdapterIds?.has(group.app.id)}
              group={group}
              key={group.app.id}
              onSelect={() => onAppSelect(group.app.id)}
              selected={group.app.id === selectedAppId}
              shortcut={findConversationAppShortcut(appShortcuts, group.app)}
              syncing={syncingAdapterIds?.has(group.app.id)}
              t={t}
            />
          ))
        )}
      </ColumnPanel>
      {showProjectColumn ? (
        <ColumnPanel
          title={t("conversation.column.projects")}
          icon={<Folder size={16} />}
        >
          {!selectedGroup ? (
            <EmptyPanel>{t("conversation.app.select")}</EmptyPanel>
          ) : selectedGroup.projectGroups.length === 0 ? (
            <EmptyPanel>{t("conversation.session.emptyForApp")}</EmptyPanel>
          ) : (
            selectedGroup.projectGroups.map((group) => (
              <ProjectListItem
                key={group.key}
                group={group}
                onSelect={() => onProjectSelect(group.key)}
                selected={group.key === selectedProjectGroup?.key}
                t={t}
              />
            ))
          )}
        </ColumnPanel>
      ) : null}
      <section className="conversation-column flex h-full min-h-0 flex-col">
        <header className="conversation-column-header flex min-h-16 shrink-0 items-center justify-between gap-4 px-5 py-3">
          <div className="flex min-w-0 items-center gap-3">
            {selectedGroup ? (
              <ConversationAppIcon
                app={selectedGroup.app}
                shortcut={selectedShortcut}
              />
            ) : null}
            <div className="min-w-0">
              <p className="text-label-caps text-primary">
                {t("conversation.column.sessions")}
              </p>
              <TruncatedText
                as="h2"
                className="mt-1 text-title-sm text-on-surface"
              >
                {sessionHeaderTitle}
              </TruncatedText>
            </div>
          </div>
          {selectedProjectGroup ? (
            <span className="shrink-0 rounded-full bg-theme-control px-3 py-1 text-code-sm text-on-surface-variant">
              {t("conversation.project.summary", {
                sessions: selectedProjectGroup.sessions.length,
                turns: selectedProjectGroup.turnCount,
              })}
            </span>
          ) : null}
        </header>
        <RenderSafeScrollSurface
          active={active}
          className="min-h-0 flex-1 p-4"
          onScroll={(event) => reportScrollTop(event.currentTarget.scrollTop)}
          ref={sessionListScrollRef}
          scrollRole="primary"
        >
          {!selectedGroup ? (
            <EmptyPanel>{t("conversation.app.select")}</EmptyPanel>
          ) : showProjectColumn && selectedGroup.projectGroups.length === 0 ? (
            <EmptyPanel>{t("conversation.session.emptyForApp")}</EmptyPanel>
          ) : !selectedProjectGroup ? (
            <EmptyPanel>
              {showProjectColumn
                ? t("conversation.project.select")
                : t("conversation.app.select")}
            </EmptyPanel>
          ) : selectedProjectGroup.sessions.length === 0 ? (
            <EmptyPanel>{emptySessionsMessage}</EmptyPanel>
          ) : (
            <RenderActivityProvider scrollElementRef={sessionListScrollRef}>
              <div className="render-safe-scroll-content grid gap-3">
                <VirtualizedCollection
                  className={sessionListVirtualized ? undefined : "grid gap-3"}
                  contentVisibilityContainmentEnabled={
                    renderingFlags.sessionCardContentVisibilityContainment
                  }
                  deferredRenderingEnabled={
                    renderingFlags.deferredSkeletonRendering &&
                    sessionListVirtualized
                  }
                  enabled={renderingFlags.conversationListVirtualization}
                  estimateSize={132}
                  fallback={() => <SessionCardSkeleton />}
                  getItemKey={(session) => session.id}
                  gap={12}
                  items={selectedProjectGroup.sessions}
                  minItems={VIRTUALIZATION_MIN_ITEMS}
                  renderItem={(session) => (
                    <SessionCard
                      onOpen={() => onSessionOpen(session.id)}
                      session={session}
                      showProjectPath={showProjectColumn}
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
                    <button
                      className="rounded-xl border border-theme-control-border bg-theme-control/80 px-4 py-2 text-body-sm font-medium text-on-surface-variant shadow-[var(--theme-shadow-control-inset)] transition-colors hover:bg-theme-control hover:text-on-surface disabled:cursor-not-allowed disabled:opacity-55"
                      disabled={loadingMoreSessions}
                      onClick={() => {
                        if (!loadingMoreSessions) onLoadMoreSessions?.();
                      }}
                      type="button"
                    >
                      {loadingMoreSessions
                        ? t("conversation.session.loadingMore")
                        : t("conversation.session.loadMore")}
                    </button>
                  </div>
                ) : null}
              </div>
            </RenderActivityProvider>
          )}
        </RenderSafeScrollSurface>
      </section>
    </ResizableColumns>
  );
});

function SessionCardSkeleton() {
  return (
    <div
      aria-hidden="true"
      className="conversation-session-card grid min-h-32 animate-pulse gap-3 border px-4 py-4"
    >
      <div className="h-4 w-2/3 rounded bg-theme-control" />
      <div className="h-3 w-4/5 rounded bg-theme-control/75" />
      <div className="h-7 w-1/2 rounded-xl bg-theme-control/60" />
    </div>
  );
}

function ProjectListItem({
  group,
  onSelect,
  selected,
  t,
}: {
  group: ConversationProjectSessionGroup;
  onSelect: () => void;
  selected: boolean;
  t: Translator;
}) {
  const label = projectGroupLabel(group, t);

  return (
    <button
      aria-label={t("conversation.project.selectNamed", { path: label })}
      aria-pressed={selected}
      className={`conversation-row grid w-full grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-3 px-3 py-3 text-left ${selected ? "text-on-surface" : ""}`}
      data-selected={selected}
      onClick={onSelect}
      type="button"
    >
      <span className="mt-0.5 grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
        <Folder size={16} />
      </span>
      <span className="min-w-0">
        <TruncatedText className="font-mono text-code-sm font-semibold text-on-surface">
          {label}
        </TruncatedText>
        <span className="mt-1 block text-code-sm text-on-surface-variant">
          {t("conversation.project.sessionCount", {
            count: group.sessions.length,
          })}
        </span>
      </span>
      <ChevronRight
        className={selected ? "text-primary" : "text-on-surface-muted"}
        size={16}
      />
    </button>
  );
}

function projectGroupLabel(
  group: ConversationProjectSessionGroup,
  t: Translator,
) {
  return group.projectPath
    ? abbreviateHomePath(group.projectPath)
    : t("conversation.session.noProject");
}

function AppListItem({
  completed,
  group,
  onSelect,
  selected,
  shortcut,
  syncing,
  t,
}: {
  completed?: boolean;
  group: ConversationAppSessionGroup;
  onSelect: () => void;
  selected: boolean;
  shortcut: AppShortcut | null;
  syncing?: boolean;
  t: Translator;
}) {
  const isSyncing = Boolean(syncing && !completed);
  const isCompleted = Boolean(syncing && completed);

  return (
    <button
      aria-label={t("conversation.app.selectNamed", { name: group.app.name })}
      aria-pressed={selected}
      className={`conversation-row grid w-full grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-3 px-3 py-3 text-left ${selected ? "text-on-surface" : ""}`}
      data-selected={selected}
      onClick={onSelect}
      type="button"
    >
      <ConversationAppIcon app={group.app} shortcut={shortcut} />
      <span className="min-w-0">
        <TruncatedText className="text-body-sm font-semibold text-on-surface">
          {group.app.name}
        </TruncatedText>
        <span className="mt-1 flex items-center gap-1.5 text-code-sm text-on-surface-variant">
          <span>
            {t("conversation.app.sessionCount", {
              count: group.sessions.length,
            })}
          </span>
          {isSyncing ? (
            <span className="inline-flex items-center gap-1 rounded-full bg-primary/10 px-1.5 py-0.5 text-[11px] font-medium text-primary">
              <RefreshCw className="size-2.5 animate-spin" />
              <span>{t("conversation.app.syncing")}</span>
            </span>
          ) : isCompleted ? (
            <span className="inline-flex items-center gap-1 rounded-full bg-status-create/15 px-1.5 py-0.5 text-[11px] font-medium text-status-create">
              <PackageCheck className="size-2.5" />
              <span>{t("conversation.app.synced")}</span>
            </span>
          ) : null}
        </span>
      </span>
      <ChevronRight
        className={selected ? "text-primary" : "text-on-surface-muted"}
        size={16}
      />
    </button>
  );
}

function ConversationAppIcon({
  app,
  shortcut,
}: {
  app: ConversationAppSummary;
  shortcut: AppShortcut | null;
}) {
  return (
    <AppBrandBadge
      appKind={app.appKind}
      className="size-9 shrink-0"
      displayName={app.name}
      profileId={app.id}
      shortcut={shortcut}
    />
  );
}

export function findConversationAppShortcut(
  shortcuts: AppShortcut[],
  app: ConversationAppSummary,
) {
  return (
    findAppShortcut(shortcuts, {
      appKind: app.appKind,
      profileId: app.id,
      profileName: app.name,
    }) ?? null
  );
}

function SessionCard({
  onOpen,
  session,
  showProjectPath = true,
  t,
}: {
  onOpen: () => void;
  session: ConversationSessionListItem;
  showProjectPath?: boolean;
  t: Translator;
}) {
  return (
    <article className="conversation-session-card group grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-4 border px-4 py-4 text-left">
      <span className="min-w-0 select-text">
        <TruncatedText className="text-body-sm font-semibold text-on-surface">
          {session.title}
        </TruncatedText>
        {showProjectPath ? (
          <TruncatedText className="mt-1 font-mono text-code-sm text-on-surface-variant">
            {session.project_path || session.last_cwd
              ? abbreviateHomePath(session.project_path || session.last_cwd!)
              : t("conversation.session.noProject")}
          </TruncatedText>
        ) : null}
        <SessionMetaChips
          executionOrigin={session.execution_origin}
          executionPurpose={session.execution_purpose}
          modelTags={session.model_tags ?? []}
          sessionId={session.id}
          shortId={session.short_id}
          sourceLocator={session.source_locator}
          t={t}
          turns={session.turn_count}
        />
      </span>
      <button
        aria-label={t("conversation.session.open", { title: session.title })}
        className={iconButtonRecipe({
          className:
            "size-9 shrink-0 border border-theme-control-border bg-theme-control text-on-surface-variant group-hover:text-primary",
        })}
        onClick={onOpen}
        type="button"
      >
        <ChevronRight size={17} />
      </button>
    </article>
  );
}

function SessionMetaChips({
  executionOrigin,
  executionPurpose,
  modelTags,
  sessionId,
  shortId,
  sourceLocator,
  t,
  turns,
}: {
  executionOrigin?: string;
  executionPurpose?: string | null;
  modelTags: NonNullable<ConversationSessionListItem["model_tags"]>;
  sessionId: string;
  shortId?: string | null;
  sourceLocator?: string | null;
  t: Translator;
  turns: number;
}) {
  const originBadge = useMemo(() => {
    const raw = [executionOrigin, executionPurpose, sourceLocator]
      .filter((v): v is string => Boolean(v))
      .join(" ")
      .toLowerCase();
    if (raw.includes("workbuddy")) {
      return {
        label: "WorkBuddy",
        className: "border border-primary/20 bg-primary/10 text-primary",
      };
    }
    if (
      raw.includes("codebuddy-cli") ||
      raw.includes(".codebuddy") ||
      (raw.includes("cli") && !raw.includes("client"))
    ) {
      return {
        label: "CLI",
        className:
          "border border-theme-control-border bg-theme-control text-on-surface-variant",
      };
    }
    return null;
  }, [executionOrigin, executionPurpose, sourceLocator]);

  return (
    <span
      aria-label={t("conversation.session.turnCountChip", { count: turns })}
      className="mt-3 flex min-w-0 flex-wrap items-center gap-1.5"
    >
      {originBadge ? (
        <span
          className={`inline-flex h-7 items-center rounded-full px-2.5 text-code-sm font-medium ${originBadge.className}`}
        >
          {originBadge.label}
        </span>
      ) : null}
      <ModelTagBadgeGroup maxVisible={3} t={t} tags={modelTags} />
      <ShortIdChip id={sessionId} idKind="session" shortId={shortId} t={t} />
      <SessionMetaChip
        label={t("conversation.session.turnCountChip", { count: turns })}
      />
    </span>
  );
}

function SessionMetaChip({
  className = "",
  label,
}: {
  className?: string;
  label: string;
}) {
  return (
    <span
      className={`inline-flex h-7 max-w-full items-center rounded-xl border border-theme-control-border bg-theme-control/80 px-2.5 text-code-sm font-medium text-on-surface-variant shadow-[var(--theme-shadow-control-inset)] ${className}`}
    >
      {label}
    </span>
  );
}
