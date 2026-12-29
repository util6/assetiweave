import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { ConversationSearchCardType } from "../../types";
import type {
  ActiveJumpHighlight,
  TurnJumpErrorReason,
  TurnJumpRequest,
  TurnJumpTransaction,
} from "./types";

export const TURN_JUMP_HIGHLIGHT_DURATION_MS = 3500;

interface TurnJumpStoreState {
  activeTx: TurnJumpTransaction | null;
  highlight: ActiveJumpHighlight | null;
  consumedNonces: ReadonlySet<string>;
  nextTxId: number;
  requestJump: (request: TurnJumpRequest) => TurnJumpTransaction;
  markLoadingSession: (txId: number) => void;
  settleJump: (
    txId: number,
    resolved: {
      sessionId: string;
      turnId: string;
      blockId: string;
      cardType: ConversationSearchCardType | null;
    },
  ) => void;
  failJump: (txId: number, reason: TurnJumpErrorReason) => void;
  cancelJump: () => void;
  clearHighlight: () => void;
  isNonceConsumed: (nonce: string) => boolean;
  reset: () => void;
}

let highlightTimer: ReturnType<typeof setTimeout> | null = null;
let nonceSequence = 0;

function clearHighlightTimer(): void {
  if (highlightTimer !== null) {
    clearTimeout(highlightTimer);
    highlightTimer = null;
  }
}

function generateNonce(txId: number): string {
  nonceSequence += 1;
  return `tj-${txId}-${nonceSequence.toString(36)}`;
}

export const useTurnJumpStore: UseBoundStore<StoreApi<TurnJumpStoreState>> =
  create<TurnJumpStoreState>()((set, get) => ({
    activeTx: null,
    highlight: null,
    consumedNonces: new Set<string>(),
    nextTxId: 1,

    requestJump: (request) => {
      clearHighlightTimer();
      const txId = get().nextTxId;
      const nonce = request.nonce ?? generateNonce(txId);
      const tx: TurnJumpTransaction = {
        txId,
        nonce,
        request,
        status: "pending",
        resolvedSessionId: null,
        resolvedTurnId: null,
        resolvedBlockId: null,
        resolvedCardType: null,
        errorReason: null,
      };
      set({
        activeTx: tx,
        highlight: null,
        nextTxId: txId + 1,
      });
      return tx;
    },

    markLoadingSession: (txId) => {
      set((state) => {
        if (!state.activeTx || state.activeTx.txId !== txId) return state;
        if (state.activeTx.status !== "pending") return state;
        return {
          activeTx: { ...state.activeTx, status: "loading_session" },
        };
      });
    },

    settleJump: (txId, resolved) => {
      const current = get().activeTx;
      if (!current || current.txId !== txId) return;
      if (
        current.status !== "pending" &&
        current.status !== "loading_session"
      ) {
        return;
      }

      clearHighlightTimer();
      const consumedNonces = new Set(get().consumedNonces);
      consumedNonces.add(current.nonce);

      const highlight: ActiveJumpHighlight = {
        txId,
        sessionId: resolved.sessionId,
        turnId: resolved.turnId,
        blockId: resolved.blockId,
      };

      set({
        activeTx: {
          ...current,
          status: "settled",
          resolvedSessionId: resolved.sessionId,
          resolvedTurnId: resolved.turnId,
          resolvedBlockId: resolved.blockId,
          resolvedCardType: resolved.cardType,
          errorReason: null,
        },
        highlight,
        consumedNonces,
      });

      highlightTimer = setTimeout(() => {
        highlightTimer = null;
        set((state) =>
          state.highlight?.txId === txId ? { highlight: null } : state,
        );
      }, TURN_JUMP_HIGHLIGHT_DURATION_MS);
    },

    failJump: (txId, reason) => {
      const current = get().activeTx;
      if (!current || current.txId !== txId) return;
      if (
        current.status !== "pending" &&
        current.status !== "loading_session"
      ) {
        return;
      }
      clearHighlightTimer();
      const consumedNonces = new Set(get().consumedNonces);
      consumedNonces.add(current.nonce);
      set({
        activeTx: {
          ...current,
          status: "failed",
          errorReason: reason,
        },
        highlight: null,
        consumedNonces,
      });
    },

    cancelJump: () => {
      const current = get().activeTx;
      if (
        !current ||
        (current.status !== "pending" && current.status !== "loading_session")
      ) {
        return;
      }
      clearHighlightTimer();
      set({
        activeTx: { ...current, status: "cancelled" },
      });
    },

    clearHighlight: () => {
      clearHighlightTimer();
      set((state) => (state.highlight === null ? state : { highlight: null }));
    },

    isNonceConsumed: (nonce) => get().consumedNonces.has(nonce),

    reset: () => {
      clearHighlightTimer();
      set({
        activeTx: null,
        highlight: null,
        consumedNonces: new Set<string>(),
        nextTxId: 1,
      });
    },
  }));
