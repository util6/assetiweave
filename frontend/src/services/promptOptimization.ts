import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./appUpdater";
import type { AiSlotAvailability } from "./cardTranslation";

/**
 * 提示词优化请求（ADR-0031 T04）。
 *
 * 系统引导模板、Markdown 代码块冻结与占位符保护全部在服务端 `prompt.optimization`
 * 能力内执行；用户补充说明通过 `customInstructions` 独立隔离传递。
 */
export interface PromptOptimizationRequest {
  context?: string | null;
  customInstructions?: string | null;
  text: string;
}

export interface PromptOptimizationResult {
  optimized_text: string;
}

export async function optimizePromptContent(
  request: PromptOptimizationRequest,
): Promise<PromptOptimizationResult> {
  if (!isTauriRuntime()) {
    throw new Error("prompt optimization requires the desktop app runtime");
  }

  return invoke<PromptOptimizationResult>("optimize_prompt", {
    params: {
      text: request.text,
      customInstructions: request.customInstructions ?? null,
      context: request.context ?? null,
    },
  });
}

/** 读取 `prompt.optimization` 槽位当前是否可派发（绑定需修复时 `available` 为 false）。 */
export async function checkPromptOptimizationAvailability(): Promise<AiSlotAvailability> {
  if (!isTauriRuntime()) {
    return {
      available: false,
      agent_id: null,
      installed: false,
      version: null,
      error: "prompt optimization requires the desktop app runtime",
    };
  }
  return invoke<AiSlotAvailability>("check_prompt_optimization_availability");
}
