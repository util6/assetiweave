import { ArrowLeft, Download, LayoutList } from "lucide-react";

import { ConversationContentFilterPopover } from "../../components/conversations/ConversationContentFilterPopover";
import { ConversationToolbarContentChips } from "../../components/conversations/ConversationToolbarContentChips";
import { ToolbarActionButton } from "../../components/common/DataToolbar";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import type { ConversationCardDefaultVisibility } from "../../store/settings/contentCardPreferences";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";

function noopResetVisibility() {
  // 未注入重置回调时保持当前显式覆写不变；页面会注入控制器重置动作。
}

/**
 * 会话详情页顶栏工具栏：主返回按钮（文案随返回来源动态）+ 次级「会话列表」逃生口
 * + 内容类型 Top-N 紧凑胶囊 + 筛选触发入口 + 导出。纯展示组件，状态与回跳逻辑由页面注入。
 */
export function ConversationDetailToolbar({
  backLabel,
  backText,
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
  onOpenContentCardSettings?: () => void;
  /** 清空当前窗口显式覆写，回归全局默认显示配置。 */
  onResetContentVisibility?: () => void;
  onReturnToBrowser: () => void;
  showBrowserShortcut: boolean;
  t: Translator;
}) {
  return (
    <div className="sticky top-[calc(var(--app-toolbar-top)+var(--app-notification-offset,0px))] z-10 -mx-[var(--app-page-x)] bg-theme-toolbar/78 shadow-[0_12px_28px_rgb(var(--theme-panel-shadow)/0.18)] backdrop-blur-xl">
      <section
        aria-label={t("conversation.content.filterAria")}
        className="conversation-section-header flex min-w-0 flex-nowrap items-center gap-3 overflow-x-auto px-[var(--app-page-x)] py-3"
      >
        <ToolbarActionButton
          icon={<ArrowLeft size={16} />}
          label={backLabel}
          onClick={onBack}
          text={backText}
        />
        {showBrowserShortcut ? (
          <ToolbarActionButton
            icon={<LayoutList size={16} />}
            label={t("conversation.session.openBrowser")}
            onClick={onReturnToBrowser}
            text={t("conversation.session.openBrowser")}
          />
        ) : null}
        <ConversationToolbarContentChips
          contentCardColors={contentCardColors}
          contentCardOrder={contentCardOrder}
          contentCardToolbarLimit={contentCardToolbarLimit}
          contentTypeCounts={contentTypeCounts}
          filterTrigger={
            <ConversationContentFilterPopover
              colors={contentCardColors}
              contentCardOrder={contentCardOrder}
              contentCardToolbarLimit={contentCardToolbarLimit}
              contentTypeCounts={contentTypeCounts}
              defaultVisibility={contentCardDefaultVisibility}
              onChange={onContentVisibilityChange}
              onOpenCardSettings={onOpenContentCardSettings}
              onReset={onResetContentVisibility ?? noopResetVisibility}
              t={t}
              visibility={contentVisibility}
            />
          }
          onChange={onContentVisibilityChange}
          t={t}
          visibility={contentVisibility}
        />
        <div className="ml-auto flex shrink-0 items-center gap-2">
          <ToolbarActionButton
            icon={<Download size={16} />}
            label={t("conversation.session.exportMarkdown")}
            onClick={onExport}
            text={t("toolbar.export")}
          />
        </div>
      </section>
    </div>
  );
}
