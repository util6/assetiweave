import { useEffect, useRef } from "react";
import type { QueryClient } from "@tanstack/react-query";
import { conversationKeys } from "../query/conversationQueries";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationReturnOriginOptions } from "../../hooks/conversations/useConversationsController";
import type { ConversationNavigationTarget } from "../../router/navigationTargets";
import type {
  ConversationRecordKind,
  ConversationSessionDetail,
  ConversationTurnDetail,
} from "../../types";
import {
  fromLegacyNavigationTarget,
  matchesSessionIdentifier,
  resolveTurnJumpTarget,
} from "./locator";
import { useTurnJumpStore } from "./turnJumpStore";
import type { ActiveJumpHighlight, TurnJumpTransaction } from "./types";

export interface UseTurnJumpExecutorOptions {
  currentRecordKind: ConversationRecordKind;
  legacyNavigationTarget?: ConversationNavigationTarget | null;
  notifyError: (message: string) => void;
  onClearSidebarFiltersForTurn?: (turnDetail: ConversationTurnDetail) => void;
  onExpandRailTurn?: (turnId: string) => void;
  onLegacyNavigationTargetConsumed?: (nonce: string) => void;
  openJumpSession: (
    sessionId: string,
    options?: ConversationReturnOriginOptions,
  ) => void;
  queryClient: QueryClient;
  resolveVisibilityKey: (
    cardType: string,
    semanticRole?: string | null,
  ) => string;
  selectTurn: (turnId: string) => void;
  selectedSessionId: string | null;
  sessionDetail: ConversationSessionDetail | null;
  sessionDetailError: unknown;
  syncResolvedSessionId: (canonicalSessionId: string) => void;
  t: Translator;
  updateContentVisibility: (type: string, checked: boolean) => void;
}

export interface UseTurnJumpExecutorResult {
  activeHighlight: ActiveJumpHighlight | null;
  hasInFlightTurnJump: boolean;
  settledTx: TurnJumpTransaction | null;
}

/**
 * `ConversationsPage` 内唯一的 Turn 跳转事务执行器：
 * - 完全绕过前端分页目录 `sessions`，直接以目标标识打开并拉取会话详情；
 * - 通过递增 `txId` 保证快速连续跳转时旧事务绝不覆盖新目标；
 * - 结算时清除挡住目标轮次/卡片的筛选条件（用户决策 Q1=B），不误弹 `blockMissing`。
 */
export function useTurnJumpExecutor({
  currentRecordKind,
  legacyNavigationTarget,
  notifyError,
  onClearSidebarFiltersForTurn,
  onExpandRailTurn,
  onLegacyNavigationTargetConsumed,
  openJumpSession,
  queryClient,
  resolveVisibilityKey,
  selectTurn,
  selectedSessionId,
  sessionDetail,
  sessionDetailError,
  syncResolvedSessionId,
  t,
  updateContentVisibility,
}: UseTurnJumpExecutorOptions): UseTurnJumpExecutorResult {
  const activeTx = useTurnJumpStore((state) => state.activeTx);
  const highlight = useTurnJumpStore((state) => state.highlight);
  const notifiedLegacyNoncesRef = useRef<Set<string>>(new Set());

  // 兼容直接向 ConversationsPage 传入 `navigationTarget` prop 的既有调用方与测试。
  useEffect(() => {
    if (!legacyNavigationTarget) return;
    if (legacyNavigationTarget.recordKind !== currentRecordKind) return;
    const store = useTurnJumpStore.getState();
    const { nonce } = legacyNavigationTarget;
    if (store.isNonceConsumed(nonce)) return;
    if (store.activeTx?.nonce === nonce) return;
    store.requestJump(fromLegacyNavigationTarget(legacyNavigationTarget));
  }, [currentRecordKind, legacyNavigationTarget]);

  // 仅当对应 legacy nonce 进入终态时回调恰好一次。
  useEffect(() => {
    if (!legacyNavigationTarget || !activeTx) return;
    if (activeTx.nonce !== legacyNavigationTarget.nonce) return;
    if (activeTx.status !== "settled" && activeTx.status !== "failed") return;
    if (notifiedLegacyNoncesRef.current.has(activeTx.nonce)) return;
    notifiedLegacyNoncesRef.current.add(activeTx.nonce);
    onLegacyNavigationTargetConsumed?.(activeTx.nonce);
  }, [activeTx, legacyNavigationTarget, onLegacyNavigationTargetConsumed]);

  // Phase 1：pending -> loading_session（不依赖分页目录 `sessions`）。
  useEffect(() => {
    if (!activeTx || activeTx.status !== "pending") return;
    if (activeTx.request.recordKind !== currentRecordKind) return;

    const store = useTurnJumpStore.getState();
    const alreadyMatchesDetail = Boolean(
      sessionDetail &&
      matchesSessionIdentifier(
        { id: sessionDetail.session.id, short_id: sessionDetail.short_id },
        activeTx.request.sessionId,
      ),
    );

    if (alreadyMatchesDetail) {
      // 同会话跳不同轮次或命中已缓存父会话：复用当前会话详情，零额外 IPC。
      // 无条件调用 openJumpSession 确保处于 detail 视图（无 returnOrigin 时不改动返回栈）。
      openJumpSession(sessionDetail!.session.id, {
        returnOrigin: activeTx.request.returnOrigin,
        returnOriginMode: activeTx.request.returnOriginMode,
      });
      store.markLoadingSession(activeTx.txId);
      return;
    }

    openJumpSession(activeTx.request.sessionId, {
      returnOrigin: activeTx.request.returnOrigin,
      returnOriginMode: activeTx.request.returnOriginMode,
    });
    store.markLoadingSession(activeTx.txId);
  }, [activeTx, currentRecordKind, openJumpSession, sessionDetail]);

  // Phase 2a：会话加载失败 -> failed。
  useEffect(() => {
    if (!activeTx || activeTx.status !== "loading_session") return;
    if (activeTx.request.recordKind !== currentRecordKind) return;
    if (!sessionDetailError) return;
    if (
      selectedSessionId !== activeTx.request.sessionId &&
      !matchesSessionIdentifier(
        { id: selectedSessionId ?? "" },
        activeTx.request.sessionId,
      )
    ) {
      return;
    }
    notifyError(t("conversation.navigation.sessionMissing"));
    useTurnJumpStore.getState().failJump(activeTx.txId, "session_missing");
  }, [
    activeTx,
    currentRecordKind,
    notifyError,
    selectedSessionId,
    sessionDetailError,
    t,
  ]);

  // Phase 2b：会话详情就绪 -> 规范化短 ID -> 解析目标 -> 清除冲突筛选 -> 结算并触发高亮。
  useEffect(() => {
    if (!activeTx || activeTx.status !== "loading_session") return;
    if (activeTx.request.recordKind !== currentRecordKind) return;
    if (!sessionDetail) return;
    if (
      !matchesSessionIdentifier(
        { id: sessionDetail.session.id, short_id: sessionDetail.short_id },
        activeTx.request.sessionId,
      )
    ) {
      return;
    }

    const canonicalSessionId = sessionDetail.session.id;
    if (selectedSessionId !== canonicalSessionId) {
      // 先写规范 ID 的缓存，再切换选中 ID，确保短 ID 规范化零额外请求。
      queryClient.setQueryData(
        conversationKeys.detail(currentRecordKind, canonicalSessionId),
        sessionDetail,
      );
      syncResolvedSessionId(canonicalSessionId);
    }

    const resolved = resolveTurnJumpTarget(sessionDetail, activeTx.request);
    if (!resolved) {
      notifyError(t("conversation.navigation.turnMissing"));
      useTurnJumpStore.getState().failJump(activeTx.txId, "turn_missing");
      return;
    }

    const targetTurn = sessionDetail.turns.find(
      (item) => item.turn.id === resolved.turnId,
    );
    if (targetTurn) {
      onClearSidebarFiltersForTurn?.(targetTurn);
    }

    if (resolved.cardType && resolved.cardType !== "prompt") {
      updateContentVisibility(
        resolveVisibilityKey(resolved.cardType, resolved.semanticRole),
        true,
      );
    }

    selectTurn(resolved.turnId);
    if (activeTx.request.source === "subagent-return") {
      onExpandRailTurn?.(resolved.turnId);
    }

    useTurnJumpStore.getState().settleJump(activeTx.txId, {
      sessionId: canonicalSessionId,
      turnId: resolved.turnId,
      blockId: resolved.blockId,
      cardType: resolved.cardType,
    });
  }, [
    activeTx,
    currentRecordKind,
    notifyError,
    onClearSidebarFiltersForTurn,
    onExpandRailTurn,
    queryClient,
    resolveVisibilityKey,
    selectTurn,
    selectedSessionId,
    sessionDetail,
    syncResolvedSessionId,
    t,
    updateContentVisibility,
  ]);

  const hasInFlightTurnJump = Boolean(
    activeTx &&
    activeTx.request.recordKind === currentRecordKind &&
    (activeTx.status === "pending" || activeTx.status === "loading_session"),
  );
  const settledTx =
    activeTx &&
    activeTx.request.recordKind === currentRecordKind &&
    activeTx.status === "settled"
      ? activeTx
      : null;

  return {
    activeHighlight: highlight,
    hasInFlightTurnJump,
    settledTx,
  };
}
