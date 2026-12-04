import {
  ConversationSearchDialog,
  type ConversationSearchAppChipMeta,
} from "../../components/conversations/ConversationSearchDialog";
import type { ConversationSearchContextValue } from "../../app/backgroundTasks/ConversationSearchProvider";
import type { ConversationSearchResultState } from "../../hooks/conversations/useConversationsController";
import type {
  ConversationRecordKind,
  ConversationSearchHit,
} from "../../types";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import type { Translator } from "../../i18n/I18nProvider";

/**
 * 会话详情页的内容搜索弹窗：把「有全局搜索 Provider / 无 Provider 本地兜底」
 * 两套取值收敛到一处，页面只负责注入有效值与处理器。
 */
export function ConversationContentSearchDialog({
  adapterId,
  appMetaById,
  commitDelayMs,
  commitImmediatelyWhen,
  contentCardColors,
  currentRecordKind,
  globalSearch,
  includePrompts,
  loadMoreFallback,
  loading,
  loadingMore,
  onAdapterChange,
  onApplyFilters,
  onCardKindToggle,
  onClose,
  onOpenHit,
  onPromptToggle,
  onQueryChange,
  onSearchEdited,
  onSemanticRoleToggle,
  onShowAllCardTypes,
  open,
  preferredActiveHitKey,
  query,
  result,
  selectedCardKinds,
  selectedSemanticRoles,
  t,
}: {
  adapterId: string | null;
  appMetaById?: ReadonlyMap<string, ConversationSearchAppChipMeta>;
  commitDelayMs?: number;
  commitImmediatelyWhen?: (value: string) => boolean;
  contentCardColors: ConversationContentCardColorSettings;
  currentRecordKind: ConversationRecordKind;
  globalSearch: ConversationSearchContextValue | null;
  includePrompts: boolean;
  loadMoreFallback?: () => void;
  loading: boolean;
  loadingMore?: boolean;
  onAdapterChange?: (adapterId: string | null) => void;
  onApplyFilters?: (filters: {
    adapterId: string | null;
    cardKinds: string[];
    includePrompts: boolean;
    semanticRoles: string[];
  }) => void;
  onCardKindToggle?: (kind: string) => void;
  onClose: () => void;
  onOpenHit: (hit: ConversationSearchHit) => void;
  onPromptToggle?: () => void;
  onQueryChange: (query: string) => void;
  /**
   * 用户编辑搜索词或提交新搜索时回调（每次按键都会触发）：用于清空一次性的
   * 「恢复上次命中高亮」状态，保证重新打开的弹窗不会继续沿用旧命中。
   */
  onSearchEdited?: () => void;
  onSemanticRoleToggle?: (role: string) => void;
  onShowAllCardTypes?: () => void;
  open: boolean;
  preferredActiveHitKey?: string | null;
  query: string;
  result: ConversationSearchResultState | null;
  selectedCardKinds: string[];
  selectedSemanticRoles: string[];
  t: Translator;
}) {
  return (
    <ConversationSearchDialog
      activeTask={globalSearch?.activeTask ?? null}
      adapterId={adapterId}
      appMetaById={appMetaById}
      commitDelayMs={commitDelayMs}
      commitImmediatelyWhen={commitImmediatelyWhen}
      contentCardColors={contentCardColors}
      includePrompts={includePrompts}
      loading={loading}
      loadingMore={loadingMore}
      onAdapterChange={onAdapterChange}
      onApplyFilters={onApplyFilters}
      onCancelActiveTask={
        globalSearch ? () => void globalSearch.cancelActiveSearch() : undefined
      }
      onCardKindToggle={onCardKindToggle}
      onClose={onClose}
      onConfirmConflictReplace={
        globalSearch
          ? () => void globalSearch.confirmConflictReplace()
          : undefined
      }
      onDismissConflictKeepWaiting={globalSearch?.dismissConflictKeepWaiting}
      onLoadMore={
        globalSearch ? () => void globalSearch.loadMore() : loadMoreFallback
      }
      onOpenHit={onOpenHit}
      onQueryChange={(next) => {
        onSearchEdited?.();
        onQueryChange(next);
      }}
      onPromptToggle={onPromptToggle}
      onSemanticRoleToggle={onSemanticRoleToggle}
      onShowAllCardTypes={onShowAllCardTypes}
      onSubmitSearch={
        globalSearch
          ? (nextQuery, filters) => {
              onSearchEdited?.();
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
      open={open}
      pendingConflict={globalSearch?.pendingConflict ?? null}
      preferredActiveHitKey={preferredActiveHitKey}
      query={query}
      result={result}
      selectedCardKinds={selectedCardKinds}
      selectedSemanticRoles={selectedSemanticRoles}
      t={t}
    />
  );
}
