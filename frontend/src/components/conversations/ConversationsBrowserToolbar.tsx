import { Layers3, PackageCheck, RefreshCw, Settings } from "lucide-react";
import { useMemo } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSessionSortBy } from "../../store/ui/conversationUiStore";
import type { AccountView } from "../../types/accounts";
import {
  ResponsiveDataToolbar,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
} from "../common/DataToolbar";
import { useConversationBrowserFilterItems } from "./ConversationBrowserFilterControls";
import { ConversationSearchTrigger } from "./conversationSearchHelpers";
import { WebAccountToolbarControl } from "./webAccounts/WebAccountToolbarControl";

export interface ConversationsBrowserToolbarProps {
  clearModelTagFilters: () => void;
  clearSkillFilters: () => void;
  compact: boolean;
  contentQuery: string;
  contentSearchResultCount: number | null;
  contentSearchSearching: boolean;
  contentSearchSearchingQuery?: string;
  currentRecordKind: string;
  isShortIdQuery: (value: string) => boolean;
  onManageModelTags: () => void;
  onOpenContentSearch: () => void;
  onOpenScriptMarket: () => void;
  onOpenSettings: () => void;
  onOpenSkillInvocations?: () => void;
  onQueryChange: (value: string) => void;
  onRebuildSearchIndex: () => void;
  onSync: () => void;
  pruneModelTagFilters: (validIds: readonly string[]) => void;
  pruneSkillFilters: (validIds: readonly string[]) => void;
  query: string;
  searchCommitDelayMs: number;
  searchIndexRunning: boolean;
  selectedModelTagIds: readonly string[];
  selectedSkillIds: readonly string[];
  sessionSearchLoading: boolean;
  sessionSortBy: ConversationSessionSortBy;
  sessionSortDirection: "asc" | "desc";
  setSessionSortBy: (value: ConversationSessionSortBy) => void;
  setSessionSortDirection: (value: "asc" | "desc") => void;
  syncRunning: boolean;
  t: Translator;
  toggleModelTagFilter: (tagId: string) => void;
  toggleSkillFilter: (skillId: string) => void;
  webAccountWorkspace: {
    accounts: AccountView[];
    accountsLoading: boolean;
    openManage: () => void;
    selectAccount: (account: AccountView | null) => void;
    selectedSourceId: string | null;
    syncAccount: (account: AccountView) => void;
    syncAll: () => void;
    syncRunning: boolean;
  };
  webRecordMode: boolean;
}

export function ConversationsBrowserToolbar({
  clearModelTagFilters,
  clearSkillFilters,
  compact,
  contentQuery,
  contentSearchResultCount,
  contentSearchSearching,
  contentSearchSearchingQuery,
  currentRecordKind,
  isShortIdQuery,
  onManageModelTags,
  onOpenContentSearch,
  onOpenScriptMarket,
  onOpenSettings,
  onOpenSkillInvocations,
  onQueryChange,
  onRebuildSearchIndex,
  onSync,
  pruneModelTagFilters,
  pruneSkillFilters,
  query,
  searchCommitDelayMs,
  searchIndexRunning,
  selectedModelTagIds,
  selectedSkillIds,
  sessionSearchLoading,
  sessionSortBy,
  sessionSortDirection,
  setSessionSortBy,
  setSessionSortDirection,
  syncRunning,
  t,
  toggleModelTagFilter,
  toggleSkillFilter,
  webAccountWorkspace,
  webRecordMode,
}: ConversationsBrowserToolbarProps) {
  const filterItems = useConversationBrowserFilterItems({
    clearModelTagFilters,
    clearSkillFilters,
    onManageModelTags,
    onOpenSkillInvocations,
    pruneModelTagFilters,
    pruneSkillFilters,
    selectedModelTagIds,
    selectedSkillIds,
    sessionSortBy,
    sessionSortDirection,
    setSessionSortBy,
    setSessionSortDirection,
    showSkillFilter: !webRecordMode,
    t,
    toggleModelTagFilter,
    toggleSkillFilter,
  });

  const controls = useMemo<ResponsiveToolbarControlItem[]>(() => {
    const items: ResponsiveToolbarControlItem[] = [];
    if (webRecordMode) {
      items.push({
        id: "web-account",
        estimatedWidth: 210,
        overflowPriority: 5,
        render: () => (
          <WebAccountToolbarControl
            accounts={webAccountWorkspace.accounts}
            loading={webAccountWorkspace.accountsLoading}
            onManageAccounts={webAccountWorkspace.openManage}
            onSelectAccount={webAccountWorkspace.selectAccount}
            onSyncAccount={webAccountWorkspace.syncAccount}
            onSyncAll={webAccountWorkspace.syncAll}
            selectedSourceId={webAccountWorkspace.selectedSourceId}
            syncRunning={webAccountWorkspace.syncRunning}
            t={t}
          />
        ),
      });
    }
    items.push({
      id: "content-search",
      activeCount: contentQuery.trim().length > 0 ? 1 : 0,
      estimatedWidth: 168,
      overflowPriority: 15,
      render: () => (
        <ConversationSearchTrigger
          activeQuery={contentQuery}
          onClick={onOpenContentSearch}
          placeholder={t("conversation.search.contentPlaceholder")}
          resultCount={contentSearchResultCount}
          resultCountLabel={
            contentSearchResultCount !== null
              ? t("conversation.search.triggerResults", {
                  count: contentSearchResultCount,
                })
              : undefined
          }
          searching={contentSearchSearching}
          searchingLabel={t("conversation.search.triggerSearching")}
          searchingQuery={contentSearchSearchingQuery}
          shortcut="⌘K"
        />
      ),
    });
    items.push(...filterItems);
    return items;
  }, [
    contentQuery,
    contentSearchResultCount,
    contentSearchSearching,
    contentSearchSearchingQuery,
    filterItems,
    onOpenContentSearch,
    t,
    webAccountWorkspace,
    webRecordMode,
  ]);

  const actions = useMemo<ResponsiveToolbarActionItem[]>(
    () => [
      {
        id: "rebuild-index",
        disabled: searchIndexRunning,
        icon: <Layers3 size={17} />,
        label: searchIndexRunning
          ? t("conversation.searchIndex.building")
          : t("conversation.searchIndex.rebuild"),
        onClick: onRebuildSearchIndex,
        role: "direct",
        text: searchIndexRunning
          ? t("conversation.searchIndex.building")
          : t("conversation.searchIndex.rebuild"),
      },
      {
        id: "script-market",
        disabled: syncRunning,
        icon: <PackageCheck size={17} />,
        label: t("conversation.scriptMarket.inlineTitle"),
        onClick: onOpenScriptMarket,
        role: "dialog",
        text: t("conversation.scriptMarket.inlineTitle"),
      },
      {
        id: "settings",
        icon: <Settings size={16} />,
        label: t("toolbar.settings"),
        onClick: onOpenSettings,
        role: "dialog",
      },
      {
        id: "sync",
        disabled: webAccountWorkspace.syncRunning,
        icon: <RefreshCw size={17} />,
        label: webAccountWorkspace.syncRunning
          ? t("conversation.toolbar.syncing")
          : t("conversation.toolbar.sync"),
        onClick: onSync,
        primary: true,
        role: "primary",
        text: webAccountWorkspace.syncRunning
          ? t("conversation.toolbar.syncing")
          : t("conversation.toolbar.sync"),
      },
    ],
    [
      onOpenScriptMarket,
      onOpenSettings,
      onRebuildSearchIndex,
      onSync,
      searchIndexRunning,
      syncRunning,
      t,
      webAccountWorkspace.syncRunning,
    ],
  );

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel={t("conversation.toolbar.aria")}
      compact={compact}
      controls={controls}
      overflowLabels={{
        actionsSection: t("toolbar.overflow.actionsSection"),
        controlsSection: t("toolbar.overflow.controlsSection"),
        more: t("toolbar.overflow.more"),
        moreWithActiveFilters: (count) =>
          t("toolbar.overflow.moreWithActiveFilters", { count }),
      }}
      search={{
        commitDelayMs: searchCommitDelayMs,
        commitImmediatelyWhen: isShortIdQuery,
        labels: {
          activeTooltip: (label, activeQuery) =>
            t("toolbar.search.activeTooltip", { label, query: activeQuery }),
          clear: t("toolbar.search.clear"),
          popoverHint: t("toolbar.search.popoverHint"),
        },
        onChange: onQueryChange,
        placeholder: t("conversation.toolbar.searchPlaceholder"),
        resetSignal: currentRecordKind,
        searching: sessionSearchLoading,
        submitLabel: t("conversation.toolbar.searchSubmit"),
        value: query,
      }}
      sticky
      stickyBleed
    />
  );
}
