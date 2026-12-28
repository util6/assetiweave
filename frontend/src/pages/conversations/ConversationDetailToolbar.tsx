import { ArrowLeft, Download, LayoutList } from "lucide-react";
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";

import { ConversationContentFilterPopover } from "../../components/conversations/ConversationContentFilterPopover";
import { ConversationToolbarContentChips } from "../../components/conversations/ConversationToolbarContentChips";
import { solveConversationDetailToolbarLayout } from "../../components/conversations/conversationDetailToolbarLayout";
import { useConversationContentToolbarOptions } from "../../components/conversations/useConversationContentToolbarOptions";
import {
  DataToolbar,
  ToolbarActionButton,
  estimateTextWidthPx,
  useToolbarContainerWidth,
} from "../../components/common/DataToolbar";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import type { ConversationCardDefaultVisibility } from "../../store/settings/contentCardPreferences";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";

function estimateButtonWidth(text: string): number {
  return Math.max(84, estimateTextWidthPx(text) + 46);
}

function estimateChipWidth(label: string, count: number): number {
  const labelWidth = Math.min(128, estimateTextWidthPx(label));
  const countWidth = Math.max(16, String(count).length * 7 + 8);
  return labelWidth + countWidth + 46;
}

/**
 * 会话详情页顶栏工具栏：主返回按钮（文案随返回来源动态）+ 次级「会话列表」逃生口
 * + 筛选触发入口 + 内容类型动态 Top-N 紧凑胶囊 + 导出。纯展示组件，状态与回跳逻辑由页面注入。
 */
export function ConversationDetailToolbar({
  backLabel,
  backText,
  containerWidthOverride,
  contentCardColors,
  contentCardDefaultVisibility,
  contentCardOrder,
  contentCardToolbarLimit,
  contentTypeCounts,
  contentVisibility,
  onBack,
  onContentVisibilityChange,
  onExport,
  onOpenContentCardSettings,
  onResetContentVisibility,
  onReturnToBrowser,
  showBrowserShortcut,
  t,
}: {
  /** 已翻译的语义化返回文案，用于 aria-label / tooltip。 */
  backLabel: string;
  /** 可见的短返回文案。 */
  backText: string;
  containerWidthOverride?: number | null;
  contentCardColors: ConversationContentCardColorSettings;
  contentCardDefaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  contentCardOrder: readonly string[];
  contentCardToolbarLimit: number;
  /** 当前作用域（选中轮次或整会话）各聚合内容类型的卡片计数。 */
  contentTypeCounts: Readonly<Record<string, number>>;
  /** 有效可见性：全局默认 + 当前窗口显式覆写。 */
  contentVisibility: ConversationContentVisibility;
  onBack: () => void;
  onContentVisibilityChange: (
    type: ConversationContentType,
    checked: boolean,
  ) => void;
  onExport: () => void;
  /** 打开全局设置的内容卡片管理面板（conversations.sessions）。 */
  onOpenContentCardSettings: () => void;
  /** 清空当前窗口显式覆写，回归全局默认显示配置。 */
  onResetContentVisibility: () => void;
  onReturnToBrowser: () => void;
  showBrowserShortcut: boolean;
  t: Translator;
}) {
  const widthHostRef = useRef<HTMLDivElement | null>(null);
  const backRef = useRef<HTMLSpanElement | null>(null);
  const browserRef = useRef<HTMLSpanElement | null>(null);
  const exportRef = useRef<HTMLSpanElement | null>(null);
  const filterTriggerRef = useRef<HTMLSpanElement | null>(null);
  const measuredChipWidthsRef = useRef<Map<string, number>>(new Map());
  const measuredControlsRef = useRef<{
    back?: number;
    browserFull?: number;
    exportFull?: number;
    filterTrigger?: number;
  }>({});
  const [measureVersion, setMeasureVersion] = useState(0);

  const containerWidth = useToolbarContainerWidth(
    widthHostRef,
    containerWidthOverride,
  );
  const { hasOptions, options } = useConversationContentToolbarOptions({
    contentCardOrder,
    contentTypeCounts,
    t,
  });

  const handleMeasureChipWidth = useCallback((key: string, width: number) => {
    const previous = measuredChipWidthsRef.current.get(key);
    if (previous === undefined || Math.abs(previous - width) > 2) {
      measuredChipWidthsRef.current.set(key, width);
      setMeasureVersion((version) => version + 1);
    }
  }, []);

  const browserText = t("conversation.session.openBrowser");
  const exportText = t("toolbar.export");

  const plan = useMemo(() => {
    const chipWidths = options.map(
      (option) =>
        measuredChipWidthsRef.current.get(option.key) ??
        estimateChipWidth(option.label, option.count),
    );
    return solveConversationDetailToolbarLayout({
      containerWidth,
      userChipLimit: contentCardToolbarLimit,
      backWidth:
        measuredControlsRef.current.back ?? estimateButtonWidth(backText),
      browserShortcutVisible: showBrowserShortcut,
      browserShortcutFullWidth:
        measuredControlsRef.current.browserFull ??
        estimateButtonWidth(browserText),
      exportFullWidth:
        measuredControlsRef.current.exportFull ??
        estimateButtonWidth(exportText),
      hasFilterOptions: hasOptions,
      filterTriggerWidth: measuredControlsRef.current.filterTrigger ?? 92,
      chipWidths,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    backText,
    browserText,
    containerWidth,
    contentCardToolbarLimit,
    exportText,
    hasOptions,
    measureVersion,
    options,
    showBrowserShortcut,
  ]);

  useLayoutEffect(() => {
    if (containerWidth === null || containerWidth <= 0) return;
    let changed = false;

    const record = (
      key: keyof typeof measuredControlsRef.current,
      node: HTMLElement | null,
      onlyWhenExpanded = true,
    ) => {
      if (!node || !onlyWhenExpanded) return;
      const width = Math.round(node.getBoundingClientRect().width);
      if (width <= 0) return;
      const prev = measuredControlsRef.current[key];
      if (prev === undefined || Math.abs(prev - width) > 2) {
        measuredControlsRef.current[key] = width;
        changed = true;
      }
    };

    record("back", backRef.current);
    record("browserFull", browserRef.current, !plan.collapseBrowserShortcut);
    record("exportFull", exportRef.current, !plan.collapseExport);
    record("filterTrigger", filterTriggerRef.current);

    if (changed) {
      setMeasureVersion((version) => version + 1);
    }
  }, [containerWidth, plan.collapseBrowserShortcut, plan.collapseExport]);

  return (
    <div className="w-full min-w-0" ref={widthHostRef}>
      <DataToolbar
        actions={
          <span className="inline-flex shrink-0 items-center" ref={exportRef}>
            <ToolbarActionButton
              collapsed={plan.collapseExport}
              icon={<Download size={16} />}
              label={t("conversation.session.exportMarkdown")}
              onClick={onExport}
              text={exportText}
            />
          </span>
        }
        ariaLabel={t("conversation.content.filterAria")}
        className="conversation-section-header"
        containerWidthOverride={containerWidth}
        leading={
          <>
            <span className="inline-flex shrink-0 items-center" ref={backRef}>
              <ToolbarActionButton
                icon={<ArrowLeft size={16} />}
                label={backLabel}
                onClick={onBack}
                text={backText}
              />
            </span>
            {showBrowserShortcut ? (
              <span
                className="inline-flex shrink-0 items-center"
                ref={browserRef}
              >
                <ToolbarActionButton
                  collapsed={plan.collapseBrowserShortcut}
                  icon={<LayoutList size={16} />}
                  label={browserText}
                  onClick={onReturnToBrowser}
                  text={browserText}
                />
              </span>
            ) : null}
            <ConversationToolbarContentChips
              contentCardColors={contentCardColors}
              contentCardOrder={contentCardOrder}
              contentCardToolbarLimit={plan.effectiveChipLimit}
              contentTypeCounts={contentTypeCounts}
              filterTrigger={
                <span
                  className="inline-flex shrink-0 items-center"
                  ref={filterTriggerRef}
                >
                  <ConversationContentFilterPopover
                    colors={contentCardColors}
                    contentCardOrder={contentCardOrder}
                    contentCardToolbarLimit={plan.effectiveChipLimit}
                    contentTypeCounts={contentTypeCounts}
                    defaultVisibility={contentCardDefaultVisibility}
                    onChange={onContentVisibilityChange}
                    onOpenCardSettings={onOpenContentCardSettings}
                    onReset={onResetContentVisibility}
                    t={t}
                    visibility={contentVisibility}
                  />
                </span>
              }
              noScroll
              onChange={onContentVisibilityChange}
              onMeasureChipWidth={handleMeasureChipWidth}
              t={t}
              visibility={contentVisibility}
            />
          </>
        }
        overflowMode="responsive"
        sticky
        stickyBleed
      />
    </div>
  );
}
