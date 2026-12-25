import type { TranslationKey } from "../../i18n/messages";
import type { ConversationReturnOrigin } from "../../store/ui/conversationUiStore";
import {
  parentBreadcrumbFor,
  type ParentSessionBreadcrumb,
} from "../../components/conversations/conversationSubagents";

/**
 * 栈顶返回来源决定主返回按钮的语义文案：
 * - 记忆来源区分近期记忆 / 深度回忆；
 * - 搜索命中恢复「返回搜索结果」；
 * - 父会话下钻恢复「返回父会话」；
 * - 浏览 / 空栈完全兼容既有的「返回 APP / Session」。
 */
export function backLabelKeyForOrigin(
  origin: ConversationReturnOrigin | null,
): TranslationKey {
  if (!origin) return "conversation.session.backToBrowser";
  switch (origin.kind) {
    case "memory":
      return origin.subNavId === "recall"
        ? "conversation.session.backToMemoryRecall"
        : "conversation.session.backToMemoryRecent";
    case "skill-invocations":
      return "conversation.session.backToSkillInvocations";
    case "search-dialog":
      return "conversation.session.backToSearch";
    case "parent-session":
      return "conversation.session.backToParent";
    case "browser":
    default:
      return "conversation.session.backToBrowser";
  }
}

/** 栈顶存在且不是 browser 时，才提供「会话列表」次级逃生口。 */
export function shouldShowBrowserShortcut(
  origin: ConversationReturnOrigin | null,
): boolean {
  return origin !== null && origin.kind !== "browser";
}

/**
 * 把栈顶 `parent-session` 来源还原成页面内容区面包屑回跳所需的形状。
 * 非父会话来源返回 null。
 */
export function parentBreadcrumbFromOrigin(
  origin: ConversationReturnOrigin | null,
): ParentSessionBreadcrumb | null {
  if (!origin || origin.kind !== "parent-session") return null;
  return parentBreadcrumbFor({
    agentRole: origin.agentRole,
    parentSessionId: origin.parentSessionId,
    parentTurnIndex: origin.parentTurnIndex,
  });
}

export interface BackShortcutEvent {
  altKey: boolean;
  ctrlKey: boolean;
  key: string;
  metaKey: boolean;
}

/**
 * 桌面端返回快捷键：`Alt+ArrowLeft` 或 `⌘+[`（与 Spec 完全一致，不接受 Ctrl 变体）。
 */
export function isBackShortcut(event: BackShortcutEvent): boolean {
  if (event.altKey && event.key === "ArrowLeft") return true;
  if (event.metaKey && event.key === "[") return true;
  return false;
}
