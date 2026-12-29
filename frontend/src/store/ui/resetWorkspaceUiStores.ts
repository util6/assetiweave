import { useTurnJumpStore } from "../../app/turnJump";
import { useAgentChatUiStore } from "./agentChatUiStore";
import { useAiProvidersUiStore } from "./aiProvidersUiStore";
import { useAppUiStore } from "./appUiStore";
import { useConversationUiStore } from "./conversationUiStore";
import { useMemoryUiStore } from "./memoryUiStore";
import { usePromptsUiStore } from "./promptsUiStore";
import { useSkillsUiStore } from "./skillsUiStore";
import { useUsageUiStore } from "./usageUiStore";

/** 重置全部工作区 UI 状态（供测试隔离使用）。 */
export function resetWorkspaceUiStores(): void {
  useAgentChatUiStore.getState().reset();
  useAiProvidersUiStore.getState().reset();
  useAppUiStore.getState().reset();
  useConversationUiStore.getState().reset();
  useMemoryUiStore.getState().reset();
  usePromptsUiStore.getState().reset();
  useSkillsUiStore.getState().reset();
  useTurnJumpStore.getState().reset();
  useUsageUiStore.getState().reset();
}
