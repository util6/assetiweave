import { ArrowLeft, Download, LayoutList } from "lucide-react";

import { ConversationContentFilter } from "../../components/conversations/ConversationToolbarControls";
import { ToolbarActionButton } from "../../components/common/DataToolbar";
import type { TranslationKey } from "../../i18n/messages";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";

/**
 * 会话详情页顶栏工具栏：主返回按钮（文案随返回来源动态）+ 次级「会话列表」逃生口
 * + 内容类型筛选 + 导出。纯展示组件，所有状态与回跳逻辑由页面注入。
 */
export function ConversationDetailToolbar({
  availableContentTypes,
  backLabelKey,
  backText,
  contentCardColors,
  contentVisibility,
  onBack,
  onContentVisibilityChange,
  onExport,
  onReturnToBrowser,
  showBrowserShortcut,
  t,
}: {
  availableContentTypes: readonly ConversationContentType[];
  backLabelKey: TranslationKey;
  backText: string;
  contentCardColors: ConversationContentCardColorSettings;
  contentVisibility: ConversationContentVisibility;
  onBack: () => void;
  onContentVisibilityChange: (
    type: ConversationContentType,
    checked: boolean,
  ) => void;
  onExport: () => void;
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
          label={t(backLabelKey)}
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
        <ConversationContentFilter
          availableTypes={availableContentTypes}
          colors={contentCardColors}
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
