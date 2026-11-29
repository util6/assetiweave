import { memo } from "react";
import { CornerDownLeft, Folder, MessageSquare } from "lucide-react";
import clsx from "clsx";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSearchHit } from "../../types";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import { abbreviateHomePath } from "../../utils/path";
import { ShortIdChip } from "../common/ShortIdChip";
import {
  type ConversationSearchAppChipMeta,
  conversationSearchCardTypeLabel,
  formatRelativeTime,
  getHitKey,
  highlightMatch,
  renderHitSnippet,
  SearchCardTypeBadge,
  SearchHitMetaChip,
} from "./conversationSearchHelpers";
import { useConversationCardKindRegistry } from "./ConversationCardKindRegistry";
import { TruncatedText } from "../foundation/TruncatedText";

export interface ConversationSearchCardItemProps {
  active?: boolean;
  appMetaById?: ReadonlyMap<string, ConversationSearchAppChipMeta>;
  colors: ConversationContentCardColorSettings;
  hit: ConversationSearchHit;
  onClick: (hit: ConversationSearchHit) => void;
  onMouseEnter?: (hit: ConversationSearchHit) => void;
  query: string;
  refCallback?: (element: HTMLElement | null) => void;
  showProjectPath?: boolean;
  t: Translator;
}

export const ConversationSearchCardItem = memo(
  function ConversationSearchCardItem({
    active = false,
    appMetaById,
    colors,
    hit,
    onClick,
    onMouseEnter,
    query,
    refCallback,
    showProjectPath = true,
    t,
  }: ConversationSearchCardItemProps) {
    const { definitions } = useConversationCardKindRegistry();
    const hitKey = getHitKey(hit);
    const appMeta = appMetaById?.get(hit.session.adapter_id);
    const appName = appMeta?.name ?? hit.session.adapter_id;
    const relativeTime = formatRelativeTime(hit.session.updated_at);
    const definition = definitions.get(hit.card_type);
    const cardTypeLabel =
      definition?.label ?? conversationSearchCardTypeLabel(hit.card_type, t);

    return (
      <div
        className={clsx(
          "conversation-search-card group relative flex w-full flex-col gap-2 rounded-2xl border p-4 text-left transition-[background-color,border-color,box-shadow,transform] duration-150 focus-within:ring-2 focus-within:ring-primary/60",
          active
            ? "border-primary/50 bg-primary/10 shadow-[inset_3px_0_0_0_rgb(var(--color-primary-strong)),0_2px_12px_rgb(var(--theme-glow)/0.12)]"
            : "border-theme-card-border/60 bg-theme-card/40 hover:border-theme-card-border hover:bg-theme-control-hover/70 hover:shadow-sm",
        )}
        data-hit-key={hitKey}
        onMouseEnter={() => onMouseEnter?.(hit)}
        ref={refCallback}
      >
        <button
          aria-label={t("conversation.search.openHit", {
            title: hit.session.title,
            type: cardTypeLabel,
          })}
          aria-selected={active}
          className="absolute inset-0 z-0 cursor-pointer rounded-2xl focus-visible:outline-none"
          onClick={() => onClick(hit)}
          type="button"
        />

        {/* Line 1: Metadata row */}
        <div className="pointer-events-none relative z-10 flex min-w-0 items-center justify-between gap-2">
          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
            <SearchCardTypeBadge
              cardType={hit.card_type}
              colors={colors}
              t={t}
            />
            {hit.card_type === "prompt" && hit.prompt_kind === "system" ? (
              <span
                className="inline-flex shrink-0 items-center rounded-full border border-theme-card-border/70 bg-theme-control/55 px-2 py-0.5 text-caption font-medium text-on-surface-variant"
                data-search-prompt-kind-badge="system"
              >
                {t("conversation.turn.systemBadge")}
              </span>
            ) : null}
            <SearchHitMetaChip
              accentColor={appMeta?.accentColor}
              label={t("conversation.search.appChip", { app: appName })}
            />
            <span className="pointer-events-auto">
              <ShortIdChip
                id={hit.session.id}
                idKind="session"
                size="sm"
                stopPropagation
                t={t}
              />
            </span>
            {relativeTime ? (
              <span className="text-code-xs text-on-surface-muted">
                {relativeTime}
              </span>
            ) : null}
          </div>

          {/* Action cue */}
          <span
            className={clsx(
              "flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-caption font-medium transition-opacity",
              active
                ? "bg-primary/20 text-primary opacity-100"
                : "text-outline opacity-0 group-hover:opacity-100",
            )}
          >
            <span>打开</span>
            <CornerDownLeft className="size-3" />
          </span>
        </div>

        {/* Line 2: Session Title */}
        <TruncatedText
          as="h3"
          className={clsx(
            "pointer-events-none relative z-10 text-body-sm font-semibold transition-colors",
            active
              ? "text-primary"
              : "text-on-surface group-hover:text-primary",
          )}
          lines={2}
          tooltip={hit.session.title}
        >
          {highlightMatch(hit.session.title, query)}
        </TruncatedText>

        {/* Line 3: Prompt title or contextual path if available */}
        {hit.prompt_title ? (
          <div className="pointer-events-none relative z-10 flex items-center gap-1.5 rounded-lg bg-theme-control/40 px-2 py-1 text-code-xs text-on-surface-variant">
            <MessageSquare className="size-3.5 shrink-0 text-primary/70" />
            <TruncatedText lines={1} tooltip={hit.prompt_title}>
              {highlightMatch(hit.prompt_title, query)}
            </TruncatedText>
          </div>
        ) : null}

        {/* Line 4: Snippet content with match highlighting */}
        <div className="pointer-events-none relative z-10 rounded-xl border border-theme-control-border/40 bg-theme-control/30 px-3 py-2 text-body-sm leading-relaxed text-on-surface-variant">
          <TruncatedText
            className="font-mono text-[12.5px] leading-relaxed break-words"
            lines={3}
            tooltip={
              hit.highlight_segments && hit.highlight_segments.length > 0
                ? hit.highlight_segments.map((segment) => segment.text).join("")
                : hit.snippet
            }
          >
            {renderHitSnippet(hit, query)}
          </TruncatedText>
        </div>

        {/* Line 5: Project folder path */}
        {showProjectPath && hit.session.project_path ? (
          <div className="pointer-events-none relative z-10 flex items-center gap-1.5 text-code-xs text-on-surface-muted">
            <Folder className="size-3 shrink-0 text-outline" />
            <TruncatedText className="font-mono">
              {abbreviateHomePath(hit.session.project_path)}
            </TruncatedText>
          </div>
        ) : null}
      </div>
    );
  },
);
