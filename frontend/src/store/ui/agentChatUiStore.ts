import { create } from "zustand";
import {
  SUPPORTED_AGENTS,
  loadStoredTeams,
} from "../../services/agentTeamService";
import { loadStoredAccounts } from "../../services/agentAccountService";
import type { AgentSessionItemView } from "../../types/agentSession";
import type {
  TeamDefinition,
  TeamLaneSession,
  TeamViewMode,
} from "../../types/agentWorkspace";

function createInitialSingleState() {
  const defaultAgent = SUPPORTED_AGENTS[0];
  const accounts = loadStoredAccounts();
  const matchingAccount = accounts.find(
    (item) => item.provider === defaultAgent.provider,
  );
  return {
    selectedAgentId: defaultAgent.id,
    selectedModel: defaultAgent.defaultModel,
    selectedAccountId: matchingAccount?.id ?? "",
    items: [] as AgentSessionItemView[],
    draft: "",
    isExecuting: false,
  };
}

function createInitialTeamState() {
  const teams = loadStoredTeams();
  const currentTeam = teams[0];
  return {
    teams,
    currentTeamId: currentTeam?.id ?? "",
    activeMemberId:
      currentTeam?.leaderMemberId ?? currentTeam?.members[0]?.memberId ?? "",
    viewMode: "parallel" as TeamViewMode,
    laneSessions: {} as Record<string, TeamLaneSession>,
  };
}

type SingleChatUpdater =
  | AgentSessionItemView[]
  | ((prev: AgentSessionItemView[]) => AgentSessionItemView[]);

type LaneSessionsUpdater =
  | Record<string, TeamLaneSession>
  | ((
      prev: Record<string, TeamLaneSession>,
    ) => Record<string, TeamLaneSession>);

export interface AgentChatUiState {
  // Single chat slice
  selectedAgentId: string;
  selectedModel: string;
  selectedAccountId: string;
  items: AgentSessionItemView[];
  draft: string;
  isExecuting: boolean;
  setSelectedAgentId: (agentId: string) => void;
  setSelectedModel: (model: string) => void;
  setSelectedAccountId: (accountId: string) => void;
  setItems: (updater: SingleChatUpdater) => void;
  setDraft: (draft: string) => void;
  setIsExecuting: (isExecuting: boolean) => void;

  // Team workspace slice
  teams: TeamDefinition[];
  currentTeamId: string;
  activeMemberId: string;
  viewMode: TeamViewMode;
  laneSessions: Record<string, TeamLaneSession>;
  setTeams: (teams: TeamDefinition[]) => void;
  setCurrentTeamId: (teamId: string) => void;
  setActiveMemberId: (memberId: string) => void;
  setViewMode: (mode: TeamViewMode) => void;
  setLaneSessions: (updater: LaneSessionsUpdater) => void;

  reset: () => void;
}

const activeSingleCancelRef: { current: (() => void) | null } = {
  current: null,
};
const activeTeamCancels: Record<string, () => void> = {};

export function setSingleChatCancel(cancel: (() => void) | null): void {
  activeSingleCancelRef.current = cancel;
}

export function stopSingleChatStream(): void {
  if (activeSingleCancelRef.current) {
    activeSingleCancelRef.current();
    activeSingleCancelRef.current = null;
  }
}

export function setTeamLaneCancel(
  memberId: string,
  cancel: (() => void) | null,
): void {
  if (cancel) {
    activeTeamCancels[memberId] = cancel;
  } else {
    delete activeTeamCancels[memberId];
  }
}

export function stopTeamLaneStream(memberId: string): void {
  const cancel = activeTeamCancels[memberId];
  if (cancel) {
    cancel();
    delete activeTeamCancels[memberId];
  }
}

function stopAllStreams(): void {
  stopSingleChatStream();
  for (const memberId of Object.keys(activeTeamCancels)) {
    stopTeamLaneStream(memberId);
  }
}

export const useAgentChatUiStore = create<AgentChatUiState>()((set) => ({
  ...createInitialSingleState(),
  ...createInitialTeamState(),
  setSelectedAgentId: (selectedAgentId) => set({ selectedAgentId }),
  setSelectedModel: (selectedModel) => set({ selectedModel }),
  setSelectedAccountId: (selectedAccountId) => set({ selectedAccountId }),
  setItems: (updater) =>
    set((state) => ({
      items: typeof updater === "function" ? updater(state.items) : updater,
    })),
  setDraft: (draft) => set({ draft }),
  setIsExecuting: (isExecuting) => set({ isExecuting }),
  setTeams: (teams) => set({ teams }),
  setCurrentTeamId: (currentTeamId) => set({ currentTeamId }),
  setActiveMemberId: (activeMemberId) => set({ activeMemberId }),
  setViewMode: (viewMode) => set({ viewMode }),
  setLaneSessions: (updater) =>
    set((state) => ({
      laneSessions:
        typeof updater === "function" ? updater(state.laneSessions) : updater,
    })),
  reset: () => {
    stopAllStreams();
    set({
      ...createInitialSingleState(),
      ...createInitialTeamState(),
    });
  },
}));
