import { create, type StoreApi, type UseBoundStore } from "zustand";
import {
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentVisibility,
  type ConversationRecordKind,
} from "../../types";
import type { SkillInvocationOverviewFilter } from "../../types/skillInvocations";

export type ConversationSessionView = "browser" | "detail";
export type ConversationSessionSortBy =
  "updated" | "started" | "title" | "turn-count";

export type MemoryOriginSubNavId = "recent" | "recall";

/**
 * 进入会话详情页时的「返回来源」。以栈的形式保存，
 * 天然支持「记忆 / 搜索 → 父会话 → 子代理会话」这类多层逐级回退。
 */
export type ConversationReturnOrigin =
  | { kind: "browser" }
  | {
      kind: "search-dialog";
      recordKind: ConversationRecordKind;
      activeHitKey?: string | null;
    }
  | { kind: "memory"; subNavId: MemoryOriginSubNavId }
  | {
      kind: "skill-invocations";
      skillId?: string | null;
      rawPathKey?: string | null;
    }
  | {
      kind: "parent-session";
      parentSessionId: string;
      parentTurnIndex?: number | null;
      agentRole?: string;
    };

export interface SelectedSkillInvocationTarget {
  skillId?: string | null;
  rawPathKey?: string | null;
}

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
  selectedModelTagIds: string[];
  selectedSkillIds: string[];
  contentVisibility: ConversationContentVisibility;
  selectedWebSourceId: string | null;
  browserScrollTop: number;
  returnStack: ConversationReturnOrigin[];
}

export interface ConversationUiState {
  slices: Record<ConversationRecordKind, ConversationRecordUiSlice>;
  selectedSkillInvocationTarget: SelectedSkillInvocationTarget | null;
  skillInvocationsQuery: string;
  skillInvocationsSessionQuery: string;
  skillInvocationsFilter: SkillInvocationOverviewFilter;
  skillInvocationsListScrollTop: number;
  skillInvocationsSessionsScrollTop: number;
  setSelectedSkillInvocationTarget: (
    target: SelectedSkillInvocationTarget | null,
  ) => void;
  setSkillInvocationsQuery: (query: string) => void;
  setSkillInvocationsSessionQuery: (query: string) => void;
  setSkillInvocationsFilter: (filter: SkillInvocationOverviewFilter) => void;
  setSkillInvocationsListScrollTop: (top: number) => void;
  setSkillInvocationsSessionsScrollTop: (top: number) => void;
  updateSlice: (
    recordKind: ConversationRecordKind,
    updater: (slice: ConversationRecordUiSlice) => ConversationRecordUiSlice,
  ) => void;
  setBrowserScrollTop: (
    recordKind: ConversationRecordKind,
    top: number,
  ) => void;
  setReturnStack: (
    recordKind: ConversationRecordKind,
    stack: ConversationReturnOrigin[],
  ) => void;
  pushReturnOrigin: (
    recordKind: ConversationRecordKind,
    origin: ConversationReturnOrigin,
  ) => void;
  popReturnOrigin: (
    recordKind: ConversationRecordKind,
  ) => ConversationReturnOrigin | null;
  clearCrossPageReturnOrigins: () => void;
  reset: () => void;
}

export function createConversationRecordUiSlice(): ConversationRecordUiSlice {
  return {
    browserScrollTop: 0,
    contentVisibility: { ...DEFAULT_CONVERSATION_CONTENT_VISIBILITY },
    detachedSessionId: null,
    query: "",
    returnStack: [],
    selectedAppId: null,
    selectedModelTagIds: [],
    selectedProjectKey: null,
    selectedQuestionId: null,
    selectedSessionId: null,
    selectedSkillIds: [],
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
> = create<ConversationUiState>()((set, get) => ({
  slices: createInitialSlices(),
  selectedSkillInvocationTarget: null,
  skillInvocationsQuery: "",
  skillInvocationsSessionQuery: "",
  skillInvocationsFilter: "all",
  skillInvocationsListScrollTop: 0,
  skillInvocationsSessionsScrollTop: 0,
  setSelectedSkillInvocationTarget: (target) =>
    set({ selectedSkillInvocationTarget: target }),
  setSkillInvocationsQuery: (skillInvocationsQuery) =>
    set({ skillInvocationsQuery }),
  setSkillInvocationsSessionQuery: (skillInvocationsSessionQuery) =>
    set({ skillInvocationsSessionQuery }),
  setSkillInvocationsFilter: (skillInvocationsFilter) =>
    set({ skillInvocationsFilter }),
  setSkillInvocationsListScrollTop: (top) =>
    set((state) =>
      state.skillInvocationsListScrollTop === top
        ? state
        : { skillInvocationsListScrollTop: top },
    ),
  setSkillInvocationsSessionsScrollTop: (top) =>
    set((state) =>
      state.skillInvocationsSessionsScrollTop === top
        ? state
        : { skillInvocationsSessionsScrollTop: top },
    ),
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
  setReturnStack: (recordKind, stack) =>
    set((state) => ({
      slices: {
        ...state.slices,
        [recordKind]: { ...state.slices[recordKind], returnStack: stack },
      },
    })),
  /**
   * 返回栈唯一的「压栈」实现（对应 Spec 2.3 的父会话下钻）。
   *
   * 压入新来源；**若此时栈为空，先补底 `{kind:"browser"}` 再压入**，
   * 保证逐级回退最终总能落到会话列表，而不是停在空栈上无路可退。
   */
  pushReturnOrigin: (recordKind, origin) =>
    set((state) => {
      const current = state.slices[recordKind];
      const returnStack =
        current.returnStack.length === 0
          ? [{ kind: "browser" } as const, origin]
          : [...current.returnStack, origin];
      return {
        slices: {
          ...state.slices,
          [recordKind]: { ...current, returnStack },
        },
      };
    }),
  popReturnOrigin: (recordKind) => {
    const stack = get().slices[recordKind].returnStack;
    if (stack.length === 0) return null;
    const popped = stack[stack.length - 1];
    set((state) => ({
      slices: {
        ...state.slices,
        [recordKind]: {
          ...state.slices[recordKind],
          returnStack: state.slices[recordKind].returnStack.slice(0, -1),
        },
      },
    }));
    return popped;
  },
  clearCrossPageReturnOrigins: () =>
    set((state) => {
      const isCrossPage = (origin: ConversationReturnOrigin) =>
        origin.kind === "memory" || origin.kind === "skill-invocations";
      const nextSlices = { ...state.slices };
      let changed = false;
      for (const recordKind of ["session", "web"] as const) {
        const current = nextSlices[recordKind];
        const filtered = current.returnStack.filter(
          (origin) => !isCrossPage(origin),
        );
        if (filtered.length !== current.returnStack.length) {
          nextSlices[recordKind] = { ...current, returnStack: filtered };
          changed = true;
        }
      }
      return changed ? { slices: nextSlices } : state;
    }),
  reset: () =>
    set({
      slices: createInitialSlices(),
      selectedSkillInvocationTarget: null,
      skillInvocationsQuery: "",
      skillInvocationsSessionQuery: "",
      skillInvocationsFilter: "all",
      skillInvocationsListScrollTop: 0,
      skillInvocationsSessionsScrollTop: 0,
    }),
}));
