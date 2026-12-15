import {
  Code2,
  FileCode,
  Loader2,
  MessageSquare,
  RotateCcw,
  SearchX,
  Sparkles,
  Terminal,
} from "lucide-react";
import { type RefObject, memo, useEffect, useMemo, useRef } from "react";

import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSearchHit } from "../../types";
import type { ConversationSearchResultState } from "../../hooks/conversations/useConversationsController";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import { Button } from "../ui/button";
import {
  type ConversationSearchAppChipMeta,
  type ConversationSearchFilterChip,
  buildConversationSearchFilterChips,
  conversationSearchHitGroupKey,
  countHitsByKind,
  filterVisibleConversationSearchHits,
  getHitKey,
} from "./conversationSearchHelpers";
import {
  isAnswerConversationCardKind,
  useConversationCardKindRegistry,
} from "./ConversationCardKindRegistry";
import { ConversationSearchFilterBar } from "./ConversationSearchFilterBar";
import { ConversationSearchCardItem } from "./ConversationSearchCardItem";

export interface ConversationContentSearchResultsProps {
  activeHitKey?: string | null;
  adapterId?: string | null;
  appMetaById?: ReadonlyMap<string, ConversationSearchAppChipMeta>;
  contentCardColors: ConversationContentCardColorSettings;
  /** Global card order; sorts every filter chip after the fixed Prompt slot. */
  contentCardOrder?: readonly string[] | null;
  hasPendingFilterChanges?: boolean;
  includePrompts: boolean;
  itemRefs?: RefObject<Map<string, HTMLElement>>;
  loading: boolean;
  loadingMore?: boolean;
  onAdapterChange?: (adapterId: string | null) => void;
  onApplyFilters?: () => void;
  onCardKindToggle: (kind: string) => void;
  onLoadMore?: () => void;
  onOpenHit: (hit: ConversationSearchHit) => void;
  onPromptToggle: () => void;
  onSelectHit?: (hit: ConversationSearchHit) => void;
  onSemanticRoleToggle: (role: string) => void;
  onShowAllCardTypes: () => void;
  pendingChangeCount?: number;
  result: ConversationSearchResultState | null;
  scrollRole?: "primary" | "local";
  selectedCardKinds: string[];
  selectedSemanticRoles: string[];
  t: Translator;
}

export const ConversationContentSearchResults = memo(
  function ConversationContentSearchResults({
    activeHitKey,
    adapterId,
    appMetaById,
    contentCardColors,
    contentCardOrder,
    hasPendingFilterChanges = false,
    includePrompts,
    itemRefs,
    loading,
    loadingMore = false,
    onAdapterChange,
    onApplyFilters,
    onCardKindToggle,
    onLoadMore,
    onOpenHit,
    onPromptToggle,
    onSelectHit,
    onSemanticRoleToggle,
    onShowAllCardTypes,
    pendingChangeCount = 0,
    result,
    scrollRole = "local",
    selectedCardKinds,
    selectedSemanticRoles,
    t,
  }: ConversationContentSearchResultsProps) {
    const { definitions, groups } = useConversationCardKindRegistry();
    const hits: ConversationSearchHit[] = result?.hits ?? [];
    const loadMoreSentinelRef = useRef<HTMLDivElement | null>(null);

    // Available adapter IDs extracted from appMetaById and hits
    const availableAdapters = useMemo(() => {
      const ids = new Set<string>();
      if (appMetaById) {
        for (const id of appMetaById.keys()) {
          ids.add(id);
        }
      }
      for (const h of hits) {
        if (h.session.adapter_id) ids.add(h.session.adapter_id);
      }
      return [...ids].sort();
    }, [appMetaById, hits]);

    // Aggregate chips replace the old "raw card kinds + semantic roles" dual track:
    // one pill per shared semantic key, one per host-scoped key, plus the two
    // fixed skeletons (`Prompt` / `Answer`). `answer` never becomes a process chip.
    const availableCardKinds: string[] = (result?.cardKinds ?? []).filter(
      (kind: string) =>
        !isAnswerConversationCardKind(
          kind,
          definitions.get(kind)?.semantic_role,
        ),
    );

    const showProjectPath = result?.recordKind !== "web";
    const allCardTypesSelected =
      includePrompts &&
      selectedCardKinds.length === 0 &&
      selectedSemanticRoles.length === 0 &&
      !adapterId;

    const visibleHits = filterVisibleConversationSearchHits(hits, {
      adapterId,
      definitions,
      includePrompts,
      selectedCardKinds,
      selectedSemanticRoles,
    });

    const query = result?.query ?? "";
    const displayedTotalCount = result?.totalCount ?? visibleHits.length;
    const { promptHitCount, countByKind } = countHitsByKind(hits, definitions);
    const filterChips = buildConversationSearchFilterChips({
      availableCardKinds,
      contentCardOrder,
      countByKind,
      definitions,
      groups,
      includePrompts,
      promptHitCount,
      selectedCardKinds,
      selectedSemanticRoles,
      t,
    });
    const hasMore = (result?.totalCount ?? 0) > hits.length;

    // Auto load more when scrolling to bottom sentinel
    useEffect(() => {
      if (!hasMore || loadingMore || !onLoadMore) return;
      if (
        typeof window === "undefined" ||
        typeof window.IntersectionObserver === "undefined"
      ) {
        return;
      }
      const sentinel = loadMoreSentinelRef.current;
      if (!sentinel) return;

      const observer = new IntersectionObserver(
        (entries) => {
          if (entries[0]?.isIntersecting) {
            onLoadMore();
          }
        },
        { rootMargin: "200px" },
      );
      observer.observe(sentinel);
      return () => observer.disconnect();
    }, [hasMore, loadingMore, onLoadMore]);

    // Group visible hits by aggregate key; each hit keeps its own `node_type`
    // so the row still renders through the renderer its declaration owns.
    const groupedCardTypes: string[] = [
      ...new Set(
        visibleHits
          .filter((hit) => hit.card_type !== "prompt")
          .map((hit) => conversationSearchHitGroupKey(hit, definitions)),
      ),
    ].sort((left, right) => left.localeCompare(right));

    const groupedHits = [
      ...(includePrompts
        ? [
            {
              cardType: "prompt",
              hits: visibleHits.filter((hit) => hit.card_type === "prompt"),
            },
          ]
        : []),
      ...groupedCardTypes.map((cardType) => ({
        cardType,
        hits: visibleHits.filter(
          (hit) =>
            hit.card_type !== "prompt" &&
            conversationSearchHitGroupKey(hit, definitions) === cardType,
        ),
      })),
    ].filter((group) => group.hits.length > 0);

    /**
     * Chips write to the channel their aggregate belongs to: shared keys go to
     * `semantic_roles`, host-scoped keys and the `Answer` skeleton go to
     * `card_kinds`, and `Prompt` flips the fixed skeleton flag.
     */
    function handleChipToggle(chip: ConversationSearchFilterChip) {
      switch (chip.kind) {
        case "prompt":
          onPromptToggle();
          return;
        case "answer":
          // `Answer` 是固定骨架节点类型，仍走 card_kinds 通道精确命中；
          // 只有跨宿主共有的过程卡片走 semantic_roles 聚合匹配。
          onCardKindToggle(chip.key);
          return;
        case "shared":
          onSemanticRoleToggle(chip.key);
          return;
        default:
          for (const memberId of chip.memberIds) onCardKindToggle(memberId);
      }
    }

    function toggleQuickHintProcessKey(key: string) {
      const group = groups.find((candidate) => candidate.groupKey === key);
      if (group?.kind === "scoped") {
        for (const memberId of group.memberIds) onCardKindToggle(memberId);
        return;
      }
      onSemanticRoleToggle(key);
    }

    return (
      <section
        aria-live="polite"
        className="conversation-search-results flex min-h-0 flex-1 flex-col overflow-hidden"
      >
        {/* Top Filter and Header Bar */}
        <ConversationSearchFilterBar
          adapterId={adapterId}
          allCardTypesSelected={allCardTypesSelected}
          appMetaById={appMetaById}
          availableAdapters={availableAdapters}
          chips={filterChips}
          contentCardColors={contentCardColors}
          displayedTotalCount={displayedTotalCount}
          hasPendingFilterChanges={hasPendingFilterChanges}
          includePrompts={includePrompts}
          loading={loading}
          onAdapterChange={onAdapterChange}
          onApplyFilters={onApplyFilters}
          onChipToggle={handleChipToggle}
          onPromptToggle={onPromptToggle}
          onResetFilters={onShowAllCardTypes}
          pendingChangeCount={pendingChangeCount}
          query={query}
          resultHitsCount={hits.length}
          selectedCardKinds={selectedCardKinds}
          selectedSemanticRoles={selectedSemanticRoles}
          t={t}
        />

        {/* Progress indicator */}
        {loading ? (
          <div
            aria-label={t("conversation.search.loading")}
            className="h-1 overflow-hidden bg-theme-control"
            role="progressbar"
          >
            <div className="h-full w-full animate-pulse bg-status-update" />
          </div>
        ) : null}

        {/* Scrollable Result Cards Area */}
        <RenderSafeScrollSurface
          aria-label={t("conversation.search.resultsTitle")}
          className="min-h-0 flex-1 px-5 py-4"
          scrollRole={scrollRole}
          tabIndex={0}
        >
          {/* Welcome state when no search executed yet */}
          {!result && !loading ? (
            <div className="flex flex-col items-center justify-center py-12 text-center">
              <div className="grid size-14 place-items-center rounded-2xl border border-primary/25 bg-primary/10 text-primary shadow-sm">
                <Sparkles className="size-7" />
              </div>
              <p className="mt-4 text-body-base font-semibold text-on-surface">
                {t("conversation.search.dialogDescription")}
              </p>
              <p className="mt-1 text-code-xs text-on-surface-muted max-w-sm">
                {t("conversation.search.quickHintsDesc")}
              </p>

              <div className="mt-6 grid w-full max-w-xl grid-cols-2 gap-3 text-left">
                {[
                  {
                    desc: t("conversation.search.quickHints.prompt.desc"),
                    icon: MessageSquare,
                    key: "prompt",
                    label: t("conversation.search.quickHints.prompt.label"),
                    onClick: onPromptToggle,
                  },
                  {
                    desc: t("conversation.search.quickHints.code.desc"),
                    icon: Code2,
                    key: "code",
                    label: t("conversation.search.quickHints.code.label"),
                    onClick: () => toggleQuickHintProcessKey("code"),
                  },
                  {
                    desc: t("conversation.search.quickHints.command.desc"),
                    icon: Terminal,
                    key: "command",
                    label: t("conversation.search.quickHints.command.label"),
                    onClick: () => toggleQuickHintProcessKey("command"),
                  },
                  {
                    desc: t("conversation.search.quickHints.answer.desc"),
                    icon: FileCode,
                    key: "answer",
                    label: t("conversation.search.quickHints.answer.label"),
                    onClick: () => onCardKindToggle("answer"),
                  },
                ].map((cat) => {
                  const Icon = cat.icon;
                  return (
                    <Button
                      className="flex h-auto flex-col items-stretch justify-center gap-1 rounded-2xl border border-theme-card-border/60 bg-theme-card/40 p-3.5 text-left font-normal whitespace-normal transition-[transform,background-color,border-color] duration-150 hover:-translate-y-px hover:border-primary/40 hover:bg-theme-control-hover hover:text-on-surface"
                      key={cat.key}
                      onClick={cat.onClick}
                      type="button"
                      variant="ghost"
                    >
                      <div className="flex items-center gap-2 text-body-sm font-semibold text-on-surface">
                        <Icon className="size-4 text-primary" />
                        <span>{cat.label}</span>
                      </div>
                      <span className="text-code-xs font-normal text-on-surface-muted">
                        {cat.desc}
                      </span>
                    </Button>
                  );
                })}
              </div>
            </div>
          ) : visibleHits.length === 0 ? (
            /* Empty hits state */
            <div className="flex min-h-[300px] flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-theme-control-border/70 p-8 text-center">
              <SearchX className="size-10 text-outline/60" />
              <div>
                <p className="text-body-base font-semibold text-on-surface">
                  {loading
                    ? t("conversation.search.loading")
                    : t("conversation.search.empty")}
                </p>
                <p className="mt-1 text-code-xs text-on-surface-muted max-w-sm">
                  {t("conversation.search.dialogDescription")}
                </p>
              </div>
              {!allCardTypesSelected ? (
                <Button
                  className="mt-2 inline-flex h-auto items-center gap-1.5 rounded-xl border border-theme-control-border bg-theme-control px-4 py-2 text-code-sm font-medium text-primary shadow-sm transition-colors hover:bg-theme-control-hover hover:text-primary"
                  onClick={onShowAllCardTypes}
                  type="button"
                  variant="ghost"
                >
                  <RotateCcw className="size-3.5" />
                  <span>{t("conversation.search.resetFilters")}</span>
                </Button>
              ) : null}
            </div>
          ) : (
            /* Hit cards grouped by card type */
            <div className="space-y-6">
              {groupedHits.map((group) => (
                <section
                  className="space-y-3"
                  data-search-hit-group={group.cardType}
                  key={group.cardType}
                >
                  <div className="grid grid-cols-1 gap-3">
                    {group.hits.map((hit: ConversationSearchHit) => {
                      const hitKey = getHitKey(hit);
                      const isActive = activeHitKey === hitKey;

                      return (
                        <div
                          className="min-w-0"
                          data-search-hit={hit.card_type}
                          key={hitKey}
                        >
                          <ConversationSearchCardItem
                            active={isActive}
                            appMetaById={appMetaById}
                            colors={contentCardColors}
                            hit={hit}
                            onClick={onOpenHit}
                            onMouseEnter={onSelectHit}
                            query={query}
                            refCallback={(el) => {
                              if (itemRefs?.current) {
                                if (el) itemRefs.current.set(hitKey, el);
                                else itemRefs.current.delete(hitKey);
                              }
                            }}
                            showProjectPath={showProjectPath}
                            t={t}
                          />
                        </div>
                      );
                    })}
                  </div>
                </section>
              ))}

              {/* Pagination / Load More Footer Area */}
              <div className="flex flex-col items-center justify-center gap-2 border-t border-theme-card-border/40 pt-5 pb-6">
                <span className="font-mono text-code-xs text-on-surface-muted">
                  已展示 {visibleHits.length} / 共 {displayedTotalCount} 个结果
                </span>

                {hasMore ? (
                  <div className="flex flex-col items-center gap-2">
                    <Button
                      className="inline-flex h-9 items-center gap-2 rounded-xl border border-primary/40 bg-primary/10 px-5 text-caption font-semibold text-primary transition-[transform,background-color] hover:-translate-y-px hover:bg-primary/20 hover:text-primary active:translate-y-0 disabled:opacity-50"
                      disabled={loadingMore}
                      onClick={() => onLoadMore?.()}
                      type="button"
                      variant="ghost"
                    >
                      {loadingMore ? (
                        <>
                          <Loader2 className="size-4 animate-spin" />
                          <span>正在加载更多...</span>
                        </>
                      ) : (
                        <span>加载更多搜索结果</span>
                      )}
                    </Button>
                    <div className="h-1" ref={loadMoreSentinelRef} />
                  </div>
                ) : (
                  <span className="text-code-xs text-outline">
                    — 已加载全部搜索结果 —
                  </span>
                )}
              </div>
            </div>
          )}
        </RenderSafeScrollSurface>
      </section>
    );
  },
);
