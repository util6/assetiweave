import { create, type StoreApi, type UseBoundStore } from "zustand";

export type PromptSortMode = "updated" | "copy-count" | "created" | "title";

export interface PromptsUiState {
  query: string;
  selectedNoteId: string | null;
  sortMode: PromptSortMode;
  sortDirection: "asc" | "desc";
  selectedTagGroups: string[];

  setQuery(query: string): void;
  setSelectedNoteId(noteId: string | null): void;
  setSortMode(sortMode: PromptSortMode): void;
  setSortDirection(direction: "asc" | "desc"): void;
  setSelectedTagGroups(
    next: string[] | ((current: string[]) => string[]),
  ): void;
  reset(): void;
}

function createInitialPromptsUiState() {
  return {
    query: "",
    selectedNoteId: null as string | null,
    sortMode: "updated" as PromptSortMode,
    sortDirection: "desc" as "asc" | "desc",
    selectedTagGroups: [] as string[],
  };
}

export const usePromptsUiStore: UseBoundStore<StoreApi<PromptsUiState>> =
  create<PromptsUiState>()((set) => ({
    ...createInitialPromptsUiState(),
    setQuery: (query) => set({ query }),
    setSelectedNoteId: (selectedNoteId) => set({ selectedNoteId }),
    setSortMode: (sortMode) => set({ sortMode }),
    setSortDirection: (sortDirection) => set({ sortDirection }),
    setSelectedTagGroups: (next) =>
      set((state) => ({
        selectedTagGroups:
          typeof next === "function" ? next(state.selectedTagGroups) : next,
      })),
    reset: () => set(createInitialPromptsUiState()),
  }));
