import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "./appUpdater";
import { LEGACY_DEFAULT_CONVERSATION_TRANSLATION_PROMPT_TEMPLATE } from "../store/settings/legacyPromptTemplates";
import {
  normalizeConversationTranslationTargetLanguage,
  type ConversationTranslationProvider,
  type ConversationTranslationTargetLanguage,
} from "../store/settings/settingsSchema";

/**
 * 一个 AI 业务槽位的可用性（对齐 Rust `ActionAvailability`）。
 *
 * `agent_id` 是**绑定实例** id；绑定需修复时为 `null` —— 不可用的绑定绝不能被报成可用。
 */
export interface AiSlotAvailability {
  available: boolean;
  agent_id: string | null;
  installed: boolean;
  version: string | null;
  error: string | null;
}

export interface ConversationTranslationResult {
  translated_text: string;
}

export type AiExecutionTaskState =
  "queued" | "running" | "succeeded" | "failed" | "cancelled";

const AI_EXECUTION_TASK_UPDATED_EVENT = "ai-execution://task-updated";

export type AiExecutionPhase =
  | "queued"
  | "resolving"
  | "spawning"
  | "initializing"
  | "creating_session"
  | "configuring"
  | "prompting"
  | "cancelling"
  | "closing"
  | "cleaning_up";

export interface AiExecutionErrorView {
  code: string;
  message: string;
  retryable: boolean;
  phase: AiExecutionPhase | null;
}

export interface AiExecutionCleanupReport {
  process_reaped: boolean;
  workspace_removed: boolean;
  failure_count: number;
  session_closed: boolean | null;
  session_deleted: boolean | null;
  session_delete_method: "acp" | "provider_fallback" | null;
}

export interface AiExecutionTaskSnapshot {
  id: string;
  purpose:
    | "translation"
    | "prompt_optimization"
    | "connection_test"
    | "model_discovery";
  agent_id: string;
  state: AiExecutionTaskState;
  phase: AiExecutionPhase;
  created_at: string;
  updated_at: string;
  finished_at: string | null;
  result: { text: string } | null;
  error: AiExecutionErrorView | null;
  cleanup: AiExecutionCleanupReport | null;
}

/**
 * 卡片翻译请求。
 *
 * 运行时实例与模型来自 `translation.card` 绑定（Issue 407），不再随请求下发：请求里带
 * 引擎选择正是旧的跨实例静默回退的入口。
 */
export interface ConversationCardTranslationRequest {
  promptTemplate?: string;
  provider: ConversationTranslationProvider;
  targetLanguage: ConversationTranslationTargetLanguage;
  text: string;
}

export interface ConversationCardTranslationPromptRequest {
  promptTemplate?: string;
  targetLanguage: ConversationTranslationTargetLanguage;
  text: string;
}

export interface ConversationTranslationCommandParams {
  prompt: string;
  provider: ConversationTranslationProvider;
}

export interface ConversationTranslationModelsResult {
  error: string | null;
  models: string[];
}

export interface ConversationPartTranslationUpdateRequest {
  partId: string;
  recordKind: "session" | "web";
  translatedText: string;
}

export function buildConversationCardTranslationPrompt({
  promptTemplate,
  targetLanguage,
  text,
}: ConversationCardTranslationPromptRequest) {
  const normalizedTargetLanguage =
    normalizeConversationTranslationTargetLanguage(targetLanguage);
  const template =
    promptTemplate?.trim() ||
    LEGACY_DEFAULT_CONVERSATION_TRANSLATION_PROMPT_TEMPLATE;
  const rendered = template
    .split("{targetLanguageJson}")
    .join(JSON.stringify(normalizedTargetLanguage))
    .split("{targetLanguage}")
    .join(normalizedTargetLanguage)
    .split("{content}")
    .join(text);

  return rendered.includes(text)
    ? rendered
    : `${rendered}\n\n<content>\n${text}\n</content>`;
}

function offlineSlotAvailability(reason: string): AiSlotAvailability {
  return {
    available: false,
    agent_id: null,
    installed: false,
    version: null,
    error: reason,
  };
}

/** 读取 `translation.card` 槽位当前是否可派发（绑定需修复时 `available` 为 false）。 */
export async function checkConversationTranslationAvailability(): Promise<AiSlotAvailability> {
  if (!isTauriRuntime()) {
    return offlineSlotAvailability(
      "card translation requires the desktop app runtime",
    );
  }
  return invoke<AiSlotAvailability>("check_translation_availability");
}

export async function translateConversationCardContent(
  request: ConversationCardTranslationRequest,
): Promise<ConversationTranslationResult> {
  assertDesktopTranslationRuntime();
  const prompt = buildConversationCardTranslationPrompt(request);
  return invoke<ConversationTranslationResult>("translate_conversation_card", {
    params: {
      prompt,
      provider: request.provider,
    } satisfies ConversationTranslationCommandParams,
  });
}

export async function startConversationCardTranslation(
  request: ConversationCardTranslationRequest,
): Promise<AiExecutionTaskSnapshot> {
  assertDesktopTranslationRuntime();
  const prompt = buildConversationCardTranslationPrompt(request);
  return invoke<AiExecutionTaskSnapshot>(
    "start_conversation_card_translation",
    {
      params: {
        prompt,
        provider: request.provider,
      } satisfies ConversationTranslationCommandParams,
    },
  );
}

export async function getAiExecutionTask(
  taskId: string,
): Promise<AiExecutionTaskSnapshot | null> {
  assertDesktopTranslationRuntime();
  return invoke<AiExecutionTaskSnapshot | null>("get_ai_execution_task", {
    params: { task_id: taskId },
  });
}

export async function listAiExecutionTasks(): Promise<
  AiExecutionTaskSnapshot[]
> {
  assertDesktopTranslationRuntime();
  return invoke<AiExecutionTaskSnapshot[]>("list_ai_execution_tasks");
}

export function subscribeAiExecutionTasks(
  listener: (snapshot: AiExecutionTaskSnapshot) => void,
) {
  if (!isTauriRuntime()) {
    return Promise.resolve(() => undefined);
  }
  return listen<AiExecutionTaskSnapshot>(
    AI_EXECUTION_TASK_UPDATED_EVENT,
    (event) => {
      listener(event.payload);
    },
  );
}

export async function cancelAiExecutionTask(
  taskId: string,
): Promise<AiExecutionTaskSnapshot> {
  assertDesktopTranslationRuntime();
  return invoke<AiExecutionTaskSnapshot>("cancel_ai_execution_task", {
    params: { task_id: taskId },
  });
}

/** 列出 `translation.card` 绑定实例的模型；绑定需修复时返回显式错误而非别的实例。 */
export async function listConversationTranslationModels(): Promise<ConversationTranslationModelsResult> {
  if (!isTauriRuntime()) {
    return {
      error: "translation model listing requires the desktop app runtime",
      models: [],
    };
  }

  return invoke<ConversationTranslationModelsResult>(
    "list_conversation_translation_models",
  );
}

export async function updateConversationPartTranslation(
  request: ConversationPartTranslationUpdateRequest,
): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }

  await invoke<void>("update_conversation_part_translation", {
    params: {
      part_id: request.partId,
      record_kind: request.recordKind,
      translated_text: request.translatedText,
    },
  });
}

function assertDesktopTranslationRuntime() {
  if (!isTauriRuntime()) {
    throw new Error("AI execution tasks require the desktop app runtime");
  }
}
