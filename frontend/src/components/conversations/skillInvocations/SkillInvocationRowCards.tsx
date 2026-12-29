import {
  AlertTriangle,
  ArrowUpRight,
  FolderGit2,
  MessageSquareText,
  Sparkles,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { SelectedSkillInvocationTarget } from "../../../store/ui/conversationUiStore";
import type { AppShortcut } from "../../../types";
import type {
  ConversationSkillInvocationSessionHit,
  ConversationSkillInvocationSummary,
  ConversationSkillNeedsRemappingItem,
} from "../../../types/skillInvocations";
import { abbreviateHomePath } from "../../../utils/path";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { Badge } from "../../foundation/Badge";
import {
  Skeleton,
  SkeletonList,
  SkeletonSurface,
  SkeletonText,
} from "../../foundation/skeleton";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";

export function SkillInvocationRowCard({
  onSelect,
  selected,
  skill,
  t,
}: {
  onSelect: () => void;
  selected: boolean;
  skill: ConversationSkillInvocationSummary;
  t: Translator;
}) {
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
      className={`flex h-auto w-full min-w-0 max-w-full flex-col items-stretch justify-start gap-1.5 whitespace-normal rounded-2xl border px-3 py-2.5 text-left shadow-none ${
        selected
          ? "border-primary/40 bg-primary/10 text-on-surface"
          : "border-transparent bg-transparent text-on-surface hover:border-theme-card-border hover:bg-theme-control/55"
      }`}
      data-skill-invocation-id={skill.skill_id}
      onClick={onSelect}
      variant="ghost"
    >
      <div className="flex min-w-0 items-center justify-between gap-2">
        <span className="flex min-w-0 flex-1 items-center gap-1.5 font-mono text-body-sm font-semibold text-on-surface">
          <Sparkles className="size-3.5 shrink-0 text-primary" />
          <TruncatedText className="min-w-0 flex-1">
            {skill.skill_name}
          </TruncatedText>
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
      <div className="flex min-w-0 items-center justify-between gap-2 text-caption text-on-surface-variant">
        <span className="min-w-0 flex-1">
          <TruncatedText>{skill.source_name}</TruncatedText>
        </span>
        {skill.turn_count > 0 && skill.ambiguous_turn_count > 0 ? (
          <Badge tone="conflict">
            {t("conversation.skillInvocations.ambiguousCount", {
              count: skill.ambiguous_turn_count,
            })}
          </Badge>
        ) : null}
      </div>
    </Button>
  );
}

export function SkillRemappingRowCard({
  item,
  onSelect,
  selected,
  t,
}: {
  item: ConversationSkillNeedsRemappingItem;
  onSelect: () => void;
  selected: boolean;
  t: Translator;
}) {
  return (
    <Button
      className={`flex h-auto w-full min-w-0 max-w-full flex-col items-stretch justify-start gap-1 whitespace-normal rounded-2xl border px-3 py-2.5 text-left shadow-none ${
        selected
          ? "border-status-conflict/45 bg-status-conflict/10 text-on-surface"
          : "border-transparent bg-transparent text-on-surface hover:border-theme-card-border hover:bg-theme-control/55"
      }`}
      data-skill-remapping-key={item.raw_path_key}
      onClick={onSelect}
      variant="ghost"
    >
      <div className="flex min-w-0 items-center justify-between gap-2">
        <span className="flex min-w-0 flex-1 items-center gap-1.5 font-mono text-body-sm font-semibold text-on-surface">
          <AlertTriangle className="size-3.5 shrink-0 text-status-conflict" />
          <TruncatedText className="min-w-0 flex-1">
            {item.skill_slug}
          </TruncatedText>
        </span>
        <Badge tone="conflict">
          {t("conversation.skillInvocations.turnCount", {
            count: item.turn_count,
          })}
        </Badge>
      </div>
      <span className="block min-w-0 font-mono text-caption text-on-surface-variant">
        <TruncatedText>{abbreviateHomePath(item.raw_skill_path)}</TruncatedText>
      </span>
    </Button>
  );
}

export function SkillSessionHitCard({
  appShortcuts,
  onJumpToTurn,
  origin,
  session,
  t,
}: {
  appShortcuts?: readonly AppShortcut[] | null;
  onJumpToTurn: (target: {
    sessionId: string;
    turnId: string;
    origin: SelectedSkillInvocationTarget;
  }) => void;
  origin: SelectedSkillInvocationTarget;
  session: ConversationSkillInvocationSessionHit;
  t: Translator;
}) {
  return (
    <article className="min-w-0 max-w-full overflow-hidden rounded-2xl border border-theme-card-border/80 bg-theme-control/40 p-3.5">
      <div className="flex min-w-0 items-center justify-between gap-2">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <AppBrandBadge
            appKind={session.adapter_id}
            className="size-8 shrink-0 rounded-xl"
            shortcuts={appShortcuts}
          />
          <span className="min-w-0 flex-1 font-semibold text-on-surface">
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
        <div className="mt-1 min-w-0 pl-[2.625rem] font-mono text-caption text-on-surface-variant">
          <TruncatedText>
            {abbreviateHomePath(session.project_path)}
          </TruncatedText>
        </div>
      ) : null}
      <div className="mt-2.5 flex min-w-0 flex-col gap-1.5">
        {session.matched_turns.map((turn) => (
          <Button
            className="flex h-auto w-full min-w-0 max-w-full items-center justify-between gap-3 whitespace-normal rounded-xl border border-theme-control-border/70 bg-theme-card/75 px-3 py-2 text-left font-normal shadow-none hover:border-primary/40 hover:bg-primary/5"
            data-skill-turn-id={turn.turn_id}
            key={turn.turn_id}
            onClick={() =>
              onJumpToTurn({
                sessionId: session.session_id,
                turnId: turn.turn_id,
                origin,
              })
            }
            variant="ghost"
          >
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                <Badge tone="neutral">
                  {t("conversation.skillInvocations.turnBadge", {
                    index: turn.turn_index + 1,
                  })}
                </Badge>
                {turn.mention_count > 1 ? (
                  <Badge tone="neutral">
                    {t("conversation.skillInvocations.mentionCount", {
                      count: turn.mention_count,
                    })}
                  </Badge>
                ) : null}
                {turn.attribution_status === "ambiguous_multi_source" ? (
                  <Badge tone="conflict">
                    {t("conversation.skillPill.ambiguousBadge")}
                  </Badge>
                ) : null}
              </div>
              <div className="flex min-w-0 items-center gap-1.5 text-body-sm text-on-surface-variant">
                <MessageSquareText className="size-3.5 shrink-0" />
                <TruncatedText className="min-w-0 flex-1" lines={1}>
                  {turn.prompt_preview}
                </TruncatedText>
              </div>
            </div>
            <span className="inline-flex shrink-0 items-center gap-1 self-center whitespace-nowrap text-caption font-medium text-primary">
              {t("conversation.skillInvocations.jumpToTurn")}
              <ArrowUpRight className="size-3.5" />
            </span>
          </Button>
        ))}
      </div>
    </article>
  );
}

export function SkillInvocationRowSkeleton(): React.ReactElement {
  return (
    <div className="flex min-w-0 items-center justify-between gap-2 rounded-2xl border border-theme-card-border/45 bg-theme-control/25 px-3 py-2.5">
      <div className="grid min-w-0 flex-1 gap-1.5">
        <Skeleton className="h-3.5 w-2/3 rounded-full" />
        <Skeleton className="h-3 w-1/2 rounded-full" />
      </div>
      <Skeleton className="h-5 w-14 shrink-0 rounded-full" />
    </div>
  );
}

export function SkillSessionSubheader({
  activeRemapping,
  activeSkill,
  t,
}: {
  activeRemapping: ConversationSkillNeedsRemappingItem | null;
  activeSkill: ConversationSkillInvocationSummary | null;
  t: Translator;
}) {
  if (activeSkill) {
    return (
      <div className="flex min-w-0 flex-col gap-0.5 border-b border-theme-card-border/70 px-4 py-2.5">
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
        <div className="flex min-w-0 items-center gap-1.5 font-mono text-caption text-on-surface-variant">
          <FolderGit2 className="size-3 shrink-0" />
          <TruncatedText className="min-w-0 flex-1">
            {activeSkill.git_remote_url
              ? `${activeSkill.git_remote_url} · ${abbreviateHomePath(activeSkill.display_path)}`
              : abbreviateHomePath(activeSkill.display_path)}
          </TruncatedText>
        </div>
      </div>
    );
  }
  if (activeRemapping) {
    return (
      <div className="flex min-w-0 flex-col gap-0.5 border-b border-theme-card-border/70 px-4 py-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-mono text-body-sm font-semibold text-on-surface">
            {activeRemapping.skill_slug}
          </span>
          <Badge tone="conflict">
            {t("conversation.skillPill.needsRemappingBadge")}
          </Badge>
        </div>
        <span className="block min-w-0 font-mono text-caption text-on-surface-variant">
          <TruncatedText>
            {abbreviateHomePath(activeRemapping.raw_skill_path)}
          </TruncatedText>
        </span>
      </div>
    );
  }
  return undefined;
}

export function SkillSessionHitSkeleton(): React.ReactElement {
  return (
    <SkeletonSurface className="grid min-w-0 gap-3 overflow-hidden rounded-2xl p-3.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2.5">
          <Skeleton className="size-8 shrink-0 rounded-xl" />
          <Skeleton className="h-4 w-48 rounded-full" />
        </div>
        <Skeleton className="h-5 w-16 rounded-full" />
      </div>
      <Skeleton className="h-3 w-40 rounded-full" />
      <SkeletonList>
        <div className="grid gap-2 rounded-xl border border-theme-card-border/45 bg-theme-control/25 p-3">
          <Skeleton className="h-4 w-20 rounded-full" />
          <SkeletonText lines={2} />
        </div>
      </SkeletonList>
    </SkeletonSurface>
  );
}
