import { listen } from "@tauri-apps/api/event";
import type { StateInvalidatedEvent } from "../types/stateInvalidation";
import { isTauriRuntime } from "./runtime";

/** 唯一跨进程失效事件名，与 `desktop/src/state_invalidation/payload.rs` 对齐。 */
export const STATE_INVALIDATED_EVENT = "state-invalidated";

/**
 * 订阅宿主聚合后的状态失效事件。非 Tauri 运行时（浏览器预览 / Vitest）返回
 * 空卸载函数，调用方无需分支判断。
 */
export function subscribeStateInvalidated(
  callback: (event: StateInvalidatedEvent) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) {
    return Promise.resolve(() => undefined);
  }
  return listen<StateInvalidatedEvent>(STATE_INVALIDATED_EVENT, (event) => {
    callback(event.payload);
  });
}
