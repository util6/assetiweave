/**
 * 「AI 业务绑定」读模型的 Tauri 调用（Issue 407）。
 *
 * 只读：写绑定走既有的 `save_app_settings`，这样写操作与 `settings` 状态域修订仍然同事务。
 */
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./appUpdater";
import type { AiBusinessBindingsView } from "../store/settings/aiBindings";

export async function listAiBusinessBindings(): Promise<AiBusinessBindingsView> {
  if (!isTauriRuntime()) {
    return { slots: [] };
  }
  return invoke<AiBusinessBindingsView>("list_ai_business_bindings");
}
