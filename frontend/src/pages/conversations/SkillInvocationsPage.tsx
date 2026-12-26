import { useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  AlertTriangle,
  ArrowUpRight,
  FolderGit2,
  MessageSquareText,
  RefreshCw,
  Sparkles,
  Wrench,
} from "lucide-react";

import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import {
  conversationSkillInvocationOverviewQueryOptions,
  conversationSkillInvocationSessionsQueryOptions,
} from "../../app/query/conversationQueries";
import { skillLocalPathRemappingsQueryOptions } from "../../app/query/catalogQueries";
import { SkillPathRemapDialog } from "../../components/skills/SkillPathRemapDialog";
import { DebouncedToolbarSearch } from "../../components/common/DataToolbar";
import { PageMetrics } from "../../components/common/PageMetrics";
import { PillTabs } from "../../components/common/PillTabs";
import { RenderSafeScrollSurface } from "../../components/common/rendering/RenderSafeScrollSurface";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { EmptyPanel } from "../../components/conversations/ConversationColumns";
import { Badge } from "../../components/foundation/Badge";
import { PageHeader } from "../../components/foundation/PageHeader";
import { TruncatedText } from "../../components/foundation/TruncatedText";
import { Button } from "../../components/ui/button";
import { resolveAppIdentity } from "../../config/appIdentity";
import { useI18n } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { startConversationSkillBackfill } from "../../services/conversations";
import { notify } from "../../store/notifications/notificationStore";
import {
  useConversationUiStore,
  type SelectedSkillInvocationTarget,
} from "../../store/ui/conversationUiStore";
import type {
  ConversationSkillInvocationSummary,
  ConversationSkillNeedsRemappingItem,
  SkillInvocationOverviewFilter,
} from "../../types/skillInvocations";
import { abbreviateHomePath } from "../../utils/path";

function selectionKey(target: SelectedSkillInvocationTarget | null): string {
  if (!target) return "";
  if (target.skillId) return `skill:${target.skillId}`;
  if (target.rawPathKey) return `remap:${target.rawPathKey}`;
  return "";
}

export function SkillInvocationsPage({
  onJumpToTurn,
  onManualOpen,
}: {
  onJumpToTurn: (target: {
    sessionId: string;
    turnId: string;
    origin: SelectedSkillInvocationTarget;
  }) => void;
  onManualOpen?: () => void;
}) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const [sessionQuery, setSessionQuery] = useState("");
  const [filter, setFilter] = useState<SkillInvocationOverviewFilter>("all");
  const [backfilling, setBackfilling] = useState(false);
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
  const [remapModal, setRemapModal] = useState<{
    rawPath: string | null;
    rawPathKey: string | null;
    skillSlug: string | null;
  } | null>(null);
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

  const resolvedSelection = useMemo<SelectedSkillInvocationTarget | null>(() => {
    if (selectedTarget?.skillId) {
      if (skills.some((s) => s.skill_id === selectedTarget.skillId)) {
        return selectedTarget;
      }
    }
    if (selectedTarget?.rawPathKey) {
      if (remappings.some((r) => r.raw_path_key === selectedTarget.rawPathKey)) {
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
    const escaped =
      typeof CSS !== "undefined" && typeof CSS.escape === "function"
        ? CSS.escape(skillId)
        : skillId.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const targetEl = document.querySelector(
      `[data-skill-invocation-id="${escaped}"]`,
    );
    if (targetEl && typeof targetEl.scrollIntoView === "function") {
      targetEl.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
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

  const sessionsQuery = useQuery(
    conversationSkillInvocationSessionsQueryOptions(
      resolvedSelection?.skillId ?? null,
      resolvedSelection?.rawPathKey ?? null,
      sessionQuery,
      true,
    ),
  );
  const hits = sessionsQuery.data ?? [];

  const filterItems = useMemo(
    () => [
      { id: "all", label: t("conversation.skillInvocations.filterAll") },
      { id: "invoked", label: t("conversation.skillInvocations.filterInvoked") },
      { id: "unused", label: t("conversation.skillInvocations.filterUnused") },
      {
        id: "needs_remapping",
        label: t("conversation.skillInvocations.filterRemapping"),
      },
    ],
    [t],
  );

  async function handleStartBackfill() {
    if (isBackfillRunning) return;
    setBackfilling(true);
    try {
      await startConversationSkillBackfill();
      notify.success(t("conversation.skillInvocations.backfillStartedToast"));
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notify.error(
        t("conversation.skillInvocations.backfillErrorToast", { message }),
      );
    } finally {
      setBackfilling(false);
    }
  }

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={
            <div className="flex items-center gap-2">
              <Button
                disabled={isBackfillRunning}
                onClick={() => void handleStartBackfill()}
                size="sm"
                type="button"
                variant="outline"
              >
                <RefreshCw
                  className={`mr-1.5 size-3.5 ${isBackfillRunning ? "animate-spin" : ""}`}
                />
                {t("conversation.skillInvocations.backfillAction")}
              </Button>
              {savedRemappingsCount > 0 ? (
                <Button
                  onClick={() =>
                    setRemapModal({
                      rawPath: null,
                      rawPathKey: null,
                      skillSlug: null,
                    })
                  }
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <Wrench className="mr-1.5 size-3.5" />
                  {t("conversation.skillRemap.manageAction", {
                    count: savedRemappingsCount,
                  })}
                </Button>
              ) : null}
              {onManualOpen ? <ManualHelpButton onOpen={onManualOpen} /> : null}
            </div>
          }
          description={t("conversation.skillInvocations.description")}
          eyebrow={t("conversation.skillInvocations.eyebrow")}
          title={t("conversation.skillInvocations.title")}
        />
      }
      toolbar={
        <div className="flex flex-wrap items-center justify-between gap-3">
          <PageMetrics
            className="ml-0 justify-start"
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
          <PillTabs
            activeId={filter}
            ariaLabel={t("conversation.skillInvocations.title")}
            items={filterItems}
            onSelect={(nextId) =>
              setFilter(nextId as SkillInvocationOverviewFilter)
            }
          />
        </div>
      }
    >
      <div className="grid min-h-0 flex-1 grid-cols-[minmax(280px,360px)_minmax(0,1fr)] gap-4 overflow-hidden max-[960px]:grid-cols-1">
        <section className="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-theme-card-border bg-theme-card/85 shadow-[var(--theme-shadow-card)] backdrop-blur-xl">
          <div className="border-b border-theme-card-border/70 p-3">
            <DebouncedToolbarSearch
              className="w-full"
              commitDelayMs={250}
              onChange={setQuery}
              placeholder={t("conversation.skillInvocations.searchPlaceholder")}
              submitLabel={t("conversation.toolbar.searchSubmit")}
              value={query}
            />
          </div>
          <RenderSafeScrollSurface
            className="min-h-0 flex-1 overflow-y-auto p-2.5"
            scrollRole="local"
          >
            {filter !== "needs_remapping" ? (
              skills.length === 0 ? (
                <div className="p-2">
                  <EmptyPanel>
                    {t("conversation.skillInvocations.emptySkills")}
                  </EmptyPanel>
                </div>
              ) : (
                <div className="flex flex-col gap-1.5">
                  {skills.map((skill) => {
                    const selected =
                      resolvedSelection?.skillId === skill.skill_id;
                    const ambiguousOnly =
                      skill.turn_count === 0 && skill.ambiguous_turn_count > 0;
                    const countLabel =
                      skill.turn_count > 0
                        ? t("conversation.skillInvocations.turnCount", {
                            count: skill.turn_count,
                          })
                        : ambiguousOnly
                          ? t("conversation.skillInvocations.ambiguousCount", {
                              count: skill.ambiguous_turn_count,
                            })
                          : t("conversation.skillInvocations.unused");
                    return (
                      <Button
                        className={`h-auto w-full flex-col items-stretch justify-start gap-1.5 rounded-2xl border px-3 py-2.5 text-left shadow-none ${
                          selected
                            ? "border-primary/40 bg-primary/10 text-on-surface"
                            : "border-transparent bg-transparent text-on-surface hover:border-theme-card-border hover:bg-theme-control/55"
                        }`}
                        data-skill-invocation-id={skill.skill_id}
                        key={skill.skill_id}
                        onClick={() =>
                          setSelectedTarget({
                            skillId: skill.skill_id,
                            rawPathKey: null,
                          })
                        }
                        variant="ghost"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="flex min-w-0 items-center gap-1.5 font-mono text-body-sm font-semibold text-on-surface">
                            <Sparkles className="size-3.5 shrink-0 text-primary" />
                            <TruncatedText>{skill.skill_name}</TruncatedText>
                          </span>
                          <Badge
                            tone={
                              skill.turn_count > 0
                                ? "primary"
                                : ambiguousOnly
                                  ? "conflict"
                                  : "neutral"
                            }
                          >
                            {countLabel}
                          </Badge>
                        </div>
                        <div className="flex items-center justify-between gap-2 text-caption text-on-surface-variant">
                          <span className="min-w-0">
                            <TruncatedText>{skill.source_name}</TruncatedText>
                          </span>
                          {skill.turn_count > 0 &&
                          skill.ambiguous_turn_count > 0 ? (
                            <Badge tone="conflict">
                              {t("conversation.skillInvocations.ambiguousCount", {
                                count: skill.ambiguous_turn_count,
                              })}
                            </Badge>
                          ) : null}
                        </div>
                      </Button>
                    );
                  })}
                </div>
              )
            ) : null}

            {remappings.length > 0 ? (
              <div className={filter === "needs_remapping" ? "" : "mt-4"}>
                <div className="mb-1.5 flex items-center gap-1.5 px-2 text-caption font-semibold text-status-conflict">
                  <Wrench className="size-3.5 shrink-0" />
                  <span>{t("conversation.skillInvocations.remappingSection")}</span>
                </div>
                <div className="flex flex-col gap-1.5">
                  {remappings.map((item) => {
                    const selected =
                      resolvedSelection?.rawPathKey === item.raw_path_key;
                    return (
                      <Button
                        className={`h-auto w-full flex-col items-stretch justify-start gap-1 rounded-2xl border px-3 py-2.5 text-left shadow-none ${
                          selected
                            ? "border-status-conflict/45 bg-status-conflict/10 text-on-surface"
                            : "border-transparent bg-transparent text-on-surface hover:border-theme-card-border hover:bg-theme-control/55"
                        }`}
                        data-skill-remapping-key={item.raw_path_key}
                        key={item.raw_path_key}
                        onClick={() =>
                          setSelectedTarget({
                            skillId: null,
                            rawPathKey: item.raw_path_key,
                          })
                        }
                        variant="ghost"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="flex min-w-0 items-center gap-1.5 font-mono text-body-sm font-semibold text-on-surface">
                            <AlertTriangle className="size-3.5 shrink-0 text-status-conflict" />
                            <TruncatedText>{item.skill_slug}</TruncatedText>
                          </span>
                          <Badge tone="conflict">
                            {t("conversation.skillInvocations.turnCount", {
                              count: item.turn_count,
                            })}
                          </Badge>
                        </div>
                        <span className="font-mono text-caption text-on-surface-variant">
                          <TruncatedText>
                            {abbreviateHomePath(item.raw_skill_path)}
                          </TruncatedText>
                        </span>
                      </Button>
                    );
                  })}
                </div>
              </div>
            ) : filter === "needs_remapping" ? (
              <div className="p-2">
                <EmptyPanel>
                  {t("conversation.skillInvocations.emptyRemapping")}
                </EmptyPanel>
              </div>
            ) : null}
          </RenderSafeScrollSurface>
        </section>

        <section className="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-theme-card-border bg-theme-card/85 shadow-[var(--theme-shadow-card)] backdrop-blur-xl">
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-theme-card-border/70 px-4 py-3">
            <div className="min-w-0">
              {activeSkill ? (
                <div className="flex flex-col gap-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-body-sm font-semibold text-on-surface">
                      {activeSkill.skill_name}
                    </span>
                    <Badge tone="neutral">{activeSkill.source_name}</Badge>
                    <Badge tone={activeSkill.turn_count > 0 ? "primary" : "neutral"}>
                      {t("conversation.skillInvocations.turnCount", {
                        count: activeSkill.turn_count,
                      })}
                    </Badge>
                    <Badge tone="neutral">
                      {t("conversation.skillInvocations.sessionCount", {
                        count: activeSkill.session_count,
                      })}
                    </Badge>
                  </div>
                  <div className="flex items-center gap-1.5 font-mono text-caption text-on-surface-variant">
                    <FolderGit2 className="size-3 shrink-0" />
                    <TruncatedText>
                      {activeSkill.git_remote_url
                        ? `${activeSkill.git_remote_url} · ${activeSkill.display_path}`
                        : abbreviateHomePath(activeSkill.display_path)}
                    </TruncatedText>
                  </div>
                </div>
              ) : activeRemapping ? (
                <div className="flex flex-col gap-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-body-sm font-semibold text-on-surface">
                      {activeRemapping.skill_slug}
                    </span>
                    <Badge tone="conflict">
                      {t("conversation.skillPill.needsRemappingBadge")}
                    </Badge>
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
                  </div>
                  <span className="font-mono text-caption text-on-surface-variant">
                    <TruncatedText>
                      {abbreviateHomePath(activeRemapping.raw_skill_path)}
                    </TruncatedText>
                  </span>
                </div>
              ) : (
                <span className="text-body-sm text-on-surface-variant">
                  {t("conversation.skillInvocations.selectPrompt")}
                </span>
              )}
            </div>
            <div className="w-64 max-w-full">
              <DebouncedToolbarSearch
                className="w-full"
                commitDelayMs={250}
                onChange={setSessionQuery}
                placeholder={t(
                  "conversation.skillInvocations.sessionSearchPlaceholder",
                )}
                submitLabel={t("conversation.toolbar.searchSubmit")}
                value={sessionQuery}
              />
            </div>
          </div>

          <RenderSafeScrollSurface
            className="min-h-0 flex-1 overflow-y-auto p-4"
            scrollRole="primary"
          >
            {!resolvedSelection ? (
              <EmptyPanel>
                {t("conversation.skillInvocations.selectPrompt")}
              </EmptyPanel>
            ) : hits.length === 0 && !sessionsQuery.isFetching ? (
              <EmptyPanel>
                {t("conversation.skillInvocations.emptyHits")}
              </EmptyPanel>
            ) : (
              <div className="flex flex-col gap-3">
                {hits.map((session) => {
                  const identity = resolveAppIdentity(session.adapter_id);
                  return (
                    <article
                      className="rounded-2xl border border-theme-card-border/80 bg-theme-control/40 p-3.5"
                      key={session.session_id}
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2">
                          <Badge tone="neutral">
                            {identity?.displayName ?? session.adapter_id}
                          </Badge>
                          <span className="min-w-0 font-semibold text-on-surface">
                            <TruncatedText>{session.title}</TruncatedText>
                          </span>
                        </div>
                        <Badge tone="primary">
                          {t("conversation.skillInvocations.turnCount", {
                            count: session.turn_count,
                          })}
                        </Badge>
                      </div>
                      {session.project_path ? (
                        <div className="mt-1 font-mono text-caption text-on-surface-variant">
                          <TruncatedText>
                            {abbreviateHomePath(session.project_path)}
                          </TruncatedText>
                        </div>
                      ) : null}
                      <div className="mt-2.5 flex flex-col gap-1.5">
                        {session.matched_turns.map((turn) => (
                          <Button
                            className="h-auto w-full items-start justify-between gap-3 rounded-xl border border-theme-control-border/70 bg-theme-card/75 px-3 py-2 text-left shadow-none hover:border-primary/40 hover:bg-primary/5"
                            data-skill-turn-id={turn.turn_id}
                            key={turn.turn_id}
                            onClick={() =>
                              onJumpToTurn({
                                sessionId: session.session_id,
                                turnId: turn.turn_id,
                                origin: resolvedSelection,
                              })
                            }
                            variant="ghost"
                          >
                            <div className="flex min-w-0 flex-1 flex-col gap-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <Badge tone="neutral">
                                  {t("conversation.skillInvocations.turnBadge", {
                                    index: turn.turn_index,
                                  })}
                                </Badge>
                                {turn.mention_count > 1 ? (
                                  <Badge tone="neutral">
                                    {t(
                                      "conversation.skillInvocations.mentionCount",
                                      { count: turn.mention_count },
                                    )}
                                  </Badge>
                                ) : null}
                                {turn.attribution_status ===
                                "ambiguous_multi_source" ? (
                                  <Badge tone="conflict">
                                    {t("conversation.skillPill.ambiguousBadge")}
                                  </Badge>
                                ) : null}
                              </div>
                              <div className="flex items-start gap-1.5 text-body-sm text-on-surface-variant">
                                <MessageSquareText className="mt-0.5 size-3.5 shrink-0" />
                                <TruncatedText lines={2}>
                                  {turn.prompt_preview}
                                </TruncatedText>
                              </div>
                            </div>
                            <span className="inline-flex shrink-0 items-center gap-1 self-center text-caption font-medium text-primary">
                              {t("conversation.skillInvocations.jumpToTurn")}
                              <ArrowUpRight className="size-3.5" />
                            </span>
                          </Button>
                        ))}
                      </div>
                    </article>
                  );
                })}
              </div>
            )}
          </RenderSafeScrollSurface>
        </section>
      </div>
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
