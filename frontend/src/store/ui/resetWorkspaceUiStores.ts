import { useAgentChatUiStore } from "./agentChatUiStore";
import { useConversationUiStore } from "./conversationUiStore";
import { useMemoryUiStore } from "./memoryUiStore";
import { useUsageUiStore } from "./usageUiStore";

/** 重置全部工作区 UI 状态（供测试隔离使用）。 */
export function resetWorkspaceUiStores(): void {
  useAgentChatUiStore.getState().reset();
  useConversationUiStore.getState().reset();
  useMemoryUiStore.getState().reset();
  useUsageUiStore.getState().reset();
}
