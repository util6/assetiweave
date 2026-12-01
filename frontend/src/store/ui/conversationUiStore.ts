import { create, type StoreApi, type UseBoundStore } from "zustand";
import {
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentVisibility,
  type ConversationRecordKind,
} from "../../types";

export type ConversationSessionView = "browser" | "detail";
export type ConversationSessionSortBy =
  "updated" | "started" | "title" | "turn-count";

/**
 * 按 recordKind 分槽保存的会话页持久 UI 状态。
 * 这些字段此前散落在 `useConversationsController` 的组件本地 useState 里，
 * 路由卸载即丢失；迁移到 Zustand 后，切走再切回能够原样恢复。
 */
export interface ConversationRecordUiSlice {
  selectedAppId: string | null;
  selectedProjectKey: string | null;
  selectedSessionId: string | null;
  detachedSessionId: string | null;
  selectedQuestionId: string | null;
  sessionView: ConversationSessionView;
  query: string;
  sessionSortBy: ConversationSessionSortBy;
  sessionSortDirection: "asc" | "desc";
  contentVisibility: ConversationContentVisibility;
  selectedWebSourceId: string | null;
  browserScrollTop: number;
}

export interface ConversationUiState {
  slices: Record<ConversationRecordKind, ConversationRecordUiSlice>;
  updateSlice: (
    recordKind: ConversationRecordKind,
    updater: (slice: ConversationRecordUiSlice) => ConversationRecordUiSlice,
  ) => void;
  setBrowserScrollTop: (
    recordKind: ConversationRecordKind,
    top: number,
  ) => void;
  reset: () => void;
}

export function createConversationRecordUiSlice(): ConversationRecordUiSlice {
  return {
    browserScrollTop: 0,
    contentVisibility: { ...DEFAULT_CONVERSATION_CONTENT_VISIBILITY },
    detachedSessionId: null,
    query: "",
    selectedAppId: null,
    selectedProjectKey: null,
    selectedQuestionId: null,
    selectedSessionId: null,
    selectedWebSourceId: null,
    sessionSortBy: "updated",
    sessionSortDirection: "desc",
    sessionView: "browser",
  };
}

function createInitialSlices(): Record<
  ConversationRecordKind,
  ConversationRecordUiSlice
> {
  return {
    session: createConversationRecordUiSlice(),
    web: createConversationRecordUiSlice(),
  };
}

export const useConversationUiStore: UseBoundStore<
  StoreApi<ConversationUiState>
> = create<ConversationUiState>()((set) => ({
  slices: createInitialSlices(),
  updateSlice: (recordKind, updater) =>
    set((state) => ({
      slices: {
        ...state.slices,
        [recordKind]: updater(state.slices[recordKind]),
      },
    })),
  setBrowserScrollTop: (recordKind, top) =>
    set((state) => {
      const current = state.slices[recordKind];
      if (current.browserScrollTop === top) return state;
      return {
        slices: {
          ...state.slices,
          [recordKind]: { ...current, browserScrollTop: top },
        },
      };
    }),
  reset: () => set({ slices: createInitialSlices() }),
}));
