import { useCallback, useEffect } from "react";

import type { ParentSessionBreadcrumb } from "../../components/conversations/conversationSubagents";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationReturnOrigin,
  ConversationSessionView,
  MemoryOriginSubNavId,
} from "../../store/ui/conversationUiStore";
import {
  backLabelKeyForOrigin,
  isBackShortcut,
  parentBreadcrumbFromOrigin,
  shouldShowBrowserShortcut,
} from "./conversationReturnOrigins";

export interface UseConversationReturnNavigationOptions {
  closeSession: () => void;
  effectiveContentSearchDialogOpen: boolean;
  handleReturnToParentSession: (
    breadcrumb: ParentSessionBreadcrumb,
    options?: { popOrigin?: boolean },
  ) => void;
  onReturnToMemory?: (subNavId: MemoryOriginSubNavId) => void;
  onReturnToSkillInvocations?: (target: {
    skillId?: string | null;
    rawPathKey?: string | null;
  }) => void;
  popReturnOrigin: () => ConversationReturnOrigin | null;
  returnStack: ConversationReturnOrigin[];
  sessionView: ConversationSessionView;
  setEffectiveContentSearchDialogOpen: (
    next: boolean | ((current: boolean) => boolean),
  ) => void;
  setPendingParentFocus: (value: null) => void;
  setReopenSearchHitKey: (value: string | null) => void;
  setReturnStack: (stack: ConversationReturnOrigin[]) => void;
  setSubagentNavigation: (value: null) => void;
  t: Translator;
}

/**
 * 会话详情页的「返回来源栈」导航：主返回 / 次级会话列表 / 桌面端返回快捷键，
 * 以及随之派生的返回按钮文案与次级按钮可见性。集中在此以便收敛页面行数与逻辑。
 */
export function useConversationReturnNavigation({
  closeSession,
  effectiveContentSearchDialogOpen,
  handleReturnToParentSession,
  onReturnToMemory,
  onReturnToSkillInvocations,
  popReturnOrigin,
  returnStack,
  sessionView,
  setEffectiveContentSearchDialogOpen,
  setPendingParentFocus,
  setReopenSearchHitKey,
  setReturnStack,
  setSubagentNavigation,
  t,
}: UseConversationReturnNavigationOptions) {
  const handleNavigateBack = useCallback(() => {
    // 出栈即「读栈顶」：唯一来源，且返回值就是本次要消费的来源。
    const origin = popReturnOrigin();
    if (origin?.kind === "parent-session") {
      // 已在此处出栈，委托内容区面包屑同一路径时不再重复弹栈。
      handleReturnToParentSession(parentBreadcrumbFromOrigin(origin)!, {
        popOrigin: false,
      });
      return;
    }
    setSubagentNavigation(null);
    setPendingParentFocus(null);
    // closeSession() 自身会把返回栈清空，这里不再单独出栈。
    closeSession();
    if (origin?.kind === "memory") {
      // 未传入 onReturnToMemory（孤立单测）时安全降级为仅关闭会话。
      onReturnToMemory?.(origin.subNavId);
    } else if (origin?.kind === "skill-invocations") {
      onReturnToSkillInvocations?.({
        skillId: origin.skillId ?? null,
        rawPathKey: origin.rawPathKey ?? null,
      });
    } else if (origin?.kind === "search-dialog") {
      setReopenSearchHitKey(origin.activeHitKey ?? null);
      setEffectiveContentSearchDialogOpen(true);
    }
  }, [
    closeSession,
    handleReturnToParentSession,
    onReturnToMemory,
    onReturnToSkillInvocations,
    popReturnOrigin,
    setEffectiveContentSearchDialogOpen,
    setPendingParentFocus,
    setReopenSearchHitKey,
    setSubagentNavigation,
  ]);

  const handleReturnToBrowser = useCallback(() => {
    setReturnStack([]);
    setSubagentNavigation(null);
    setPendingParentFocus(null);
    closeSession();
  }, [
    closeSession,
    setPendingParentFocus,
    setReturnStack,
    setSubagentNavigation,
  ]);

  useEffect(() => {
    function handleGlobalKeyDown(event: globalThis.KeyboardEvent) {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setEffectiveContentSearchDialogOpen((current) => !current);
        return;
      }
      if (sessionView !== "detail" || effectiveContentSearchDialogOpen) return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.isContentEditable ||
          /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))
      ) {
        return;
      }
      if (isBackShortcut(event)) {
        event.preventDefault();
        handleNavigateBack();
      }
    }
    window.addEventListener("keydown", handleGlobalKeyDown);
    return () => window.removeEventListener("keydown", handleGlobalKeyDown);
  }, [
    effectiveContentSearchDialogOpen,
    handleNavigateBack,
    sessionView,
    setEffectiveContentSearchDialogOpen,
  ]);

  const topReturnOrigin = returnStack[returnStack.length - 1] ?? null;
  const backLabelKey = backLabelKeyForOrigin(topReturnOrigin);
  // 浏览 / 空栈保持与既有文案完全一致，确保「Back to apps / sessions」断言不破。
  const backText =
    topReturnOrigin === null || topReturnOrigin.kind === "browser"
      ? t("conversation.session.back")
      : t(backLabelKey);
  const showBrowserShortcut = shouldShowBrowserShortcut(topReturnOrigin);

  return {
    backLabelKey,
    backText,
    handleNavigateBack,
    handleReturnToBrowser,
    showBrowserShortcut,
  };
}
