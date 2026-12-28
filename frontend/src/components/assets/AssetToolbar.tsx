import { useMemo, type ReactNode } from "react";
import { useI18n } from "../../i18n/I18nProvider";
import {
  ResponsiveDataToolbar,
  ToolbarViewToggle,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarActionRole,
  type ToolbarViewMode,
  type ToolbarViewOption,
} from "../common/DataToolbar";

export const ASSET_TOOLBAR_SEARCH_COMMIT_DELAY_MS = 700;
export type AssetToolbarViewMode = ToolbarViewMode;
export type AssetViewMode = Extract<AssetToolbarViewMode, "list" | "grid">;

export interface AssetToolbarAction {
  id?: string;
  canCollapseLabel?: boolean;
  canOverflow?: boolean;
  collapsePriority?: number;
  disabled?: boolean;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  overflowPriority?: number;
  primary?: boolean;
  role?: ToolbarActionRole;
  text?: string;
}

export function AssetToolbar<
  Value extends AssetToolbarViewMode = AssetToolbarViewMode,
>({
  actionGroups = [],
  ariaLabel,
  containerWidthOverride,
  filterControls,
  filterItems,
  onQueryChange,
  onViewModeChange,
  query,
  searchCommitDelayMs = ASSET_TOOLBAR_SEARCH_COMMIT_DELAY_MS,
  searchClassName,
  searchPlaceholder,
  searchSubmitLabel,
  sticky = false,
  stickyBleed = false,
  viewAriaLabel,
  viewMode,
  viewOptions = [],
}: {
  actionGroups?: AssetToolbarAction[][];
  ariaLabel: string;
  containerWidthOverride?: number | null;
  filterControls?: ReactNode;
  filterItems?: readonly ResponsiveToolbarControlItem[];
  onQueryChange: (query: string) => void;
  onViewModeChange?: (viewMode: Value) => void;
  query: string;
  searchCommitDelayMs?: number;
  searchClassName?: string;
  searchPlaceholder: string;
  searchSubmitLabel?: string;
  sticky?: boolean;
  stickyBleed?: boolean;
  viewAriaLabel?: string;
  viewMode?: Value;
  viewOptions?: ToolbarViewOption<Value>[];
}) {
  const { t } = useI18n();
  const showViewToggle =
    viewMode !== undefined && onViewModeChange && viewOptions.length > 0;

  const controls = useMemo<ResponsiveToolbarControlItem[]>(() => {
    const items: ResponsiveToolbarControlItem[] = [];
    if (showViewToggle && viewMode !== undefined && onViewModeChange) {
      items.push({
        id: "view-mode",
        estimatedWidth: viewOptions.length * 34 + 8,
        overflowPriority: 5,
        render: () => (
          <ToolbarViewToggle
            ariaLabel={viewAriaLabel ?? ariaLabel}
            onChange={onViewModeChange}
            options={viewOptions}
            value={viewMode}
          />
        ),
      });
    }
    if (filterItems && filterItems.length > 0) {
      items.push(...filterItems);
    } else if (filterControls) {
      items.push({
        id: "filters",
        canOverflow: false,
        render: () => (
          <div className="flex min-w-0 items-center gap-3">
            {filterControls}
          </div>
        ),
      });
    }
    return items;
  }, [
    ariaLabel,
    filterControls,
    filterItems,
    onViewModeChange,
    showViewToggle,
    viewAriaLabel,
    viewMode,
    viewOptions,
  ]);

  const actions = useMemo<ResponsiveToolbarActionItem[]>(() => {
    const items: ResponsiveToolbarActionItem[] = [];
    let flatIndex = 0;
    for (let groupIndex = 0; groupIndex < actionGroups.length; groupIndex++) {
      const group = actionGroups[groupIndex] ?? [];
      for (let actionIndex = 0; actionIndex < group.length; actionIndex++) {
        const action = group[actionIndex]!;
        const isPrimary = Boolean(action.primary || action.role === "primary");
        const role: ToolbarActionRole = isPrimary
          ? "primary"
          : (action.role ?? "direct");
        const hasText = Boolean(action.text);
        const defaultGroupIndex = action.role
          ? role === "primary"
            ? 2
            : role === "dialog"
              ? 1
              : 0
          : groupIndex;
        const defaultCollapsePriority = hasText
          ? role === "dialog"
            ? 60 + flatIndex
            : role === "primary"
              ? 0
              : 70 + flatIndex
          : 0;
        const defaultOverflowPriority =
          role === "dialog"
            ? 45 + flatIndex
            : role === "primary"
              ? 0
              : 55 + flatIndex;
        items.push({
          id: action.id ?? `${groupIndex}-${actionIndex}-${action.label}`,
          canCollapseLabel: action.canCollapseLabel ?? !isPrimary,
          canOverflow: action.canOverflow ?? !isPrimary,
          collapsePriority: action.collapsePriority ?? defaultCollapsePriority,
          disabled: action.disabled,
          groupIndex: defaultGroupIndex,
          icon: action.icon,
          label: action.label,
          onClick: action.onClick,
          overflowPriority: action.overflowPriority ?? defaultOverflowPriority,
          primary: isPrimary,
          role,
          text: action.text,
        });
        flatIndex += 1;
      }
    }
    return items;
  }, [actionGroups]);

  const searchLabels = useMemo(
    () => ({
      activeTooltip: (label: string, activeQuery: string) =>
        t("toolbar.search.activeTooltip", { label, query: activeQuery }),
      clear: t("toolbar.search.clear"),
      popoverHint: t("toolbar.search.popoverHint"),
    }),
    [t],
  );

  const overflowLabels = useMemo(
    () => ({
      actionsSection: t("toolbar.overflow.actionsSection"),
      controlsSection: t("toolbar.overflow.controlsSection"),
      more: t("toolbar.overflow.more"),
      moreWithActiveFilters: (count: number) =>
        t("toolbar.overflow.moreWithActiveFilters", { count }),
    }),
    [t],
  );

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel={ariaLabel}
      containerWidthOverride={containerWidthOverride}
      controls={controls}
      overflowLabels={overflowLabels}
      search={{
        className: searchClassName,
        commitDelayMs: searchCommitDelayMs,
        labels: searchLabels,
        onChange: onQueryChange,
        placeholder: searchPlaceholder,
        submitLabel: searchSubmitLabel,
        value: query,
      }}
      sticky={sticky}
      stickyBleed={stickyBleed}
    />
  );
}
