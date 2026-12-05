import { useConversationUiStore } from "./conversationUiStore";
import { useMemoryUiStore } from "./memoryUiStore";
import { useUsageUiStore } from "./usageUiStore";

/**
 * 切换/新建租户时统一清空跨路由保活的工作区 UI 状态。
 * Query 作用域（`tenantId` + `epoch`）随之递增，二者必须同步重置，
 * 否则上一租户的选中项会残留在新租户的空白列表上。
 */
export function resetWorkspaceUiStores(): void {
  useConversationUiStore.getState().reset();
  useMemoryUiStore.getState().reset();
  useUsageUiStore.getState().reset();
}
