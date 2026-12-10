import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./appUpdater";
import type { ConversationTranslationProvider } from "../store/settings/settingsSchema";
import { DEFAULT_PROMPT_OPTIMIZATION_PROMPT_TEMPLATE } from "../store/settings/settingsSchema";
import type { AiSlotAvailability } from "./cardTranslation";

/**
 * 提示词优化请求。
 *
 * Issue 407 之后运行时实例与模型来自 `prompt.optimization` 绑定，不再随请求下发，
 * 也不再借用卡片翻译的设置。
 */
export interface PromptOptimizationRequest {
  promptTemplate?: string;
  provider: ConversationTranslationProvider;
  text: string;
}

export interface PromptOptimizationResult {
  optimized_text: string;
}

interface PromptOptimizationCommandParams {
  prompt: string;
  provider: ConversationTranslationProvider;
}

export function buildPromptOptimizationPrompt({
  promptTemplate,
  text,
}: Pick<PromptOptimizationRequest, "promptTemplate" | "text">) {
  const template =
    promptTemplate?.trim() || DEFAULT_PROMPT_OPTIMIZATION_PROMPT_TEMPLATE;
  const rendered = template.split("{content}").join(text);
  return rendered.includes(text)
    ? rendered
    : `${rendered}\n\n<content>\n${text}\n</content>`;
}

export async function optimizePromptContent(
  request: PromptOptimizationRequest,
): Promise<PromptOptimizationResult> {
  if (!isTauriRuntime()) {
    throw new Error("prompt optimization requires the desktop app runtime");
  }

  return invoke<PromptOptimizationResult>("optimize_prompt", {
    params: {
      prompt: buildPromptOptimizationPrompt(request),
      provider: request.provider,
    } satisfies PromptOptimizationCommandParams,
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
