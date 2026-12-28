import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./appUpdater";
import {
  normalizeTaskView,
  type TaskView,
} from "../types/taskCenter";
import type { ConversationRecordKind } from "../types";
import type { ConversationTranslationTargetLanguage } from "../store/settings/settingsSchema";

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
  persisted?: boolean;
  translated_text: string;
}

export type TranslationPhase =
  | "queued"
  | "initializing"
  | "prompting"
  | "cleaning_up"
  | "cancelling";

/**
 * 卡片翻译请求（ADR-0031 T05）。
 *
 * 模板分层、Markdown 代码块冻结与占位符保护全部在服务端 `translation.card`
 * 能力内执行；`persist: true` 时由服务端单事务原子写入 `*_translations` 并
 * 推进 `StateDomain::Conversations`。
 */
export interface ConversationCardTranslationRequest {
  customInstructions?: string | null;
  partId?: string | null;
  persist?: boolean;
  recordKind?: ConversationRecordKind | null;
  targetLanguage?: ConversationTranslationTargetLanguage | null;
  text: string;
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

function offlineSlotAvailability(reason: string): AiSlotAvailability {
  return {
    available: false,
    agent_id: null,
    installed: false,
    version: null,
    error: reason,
  };
}

function toCommandParams(request: ConversationCardTranslationRequest) {
  return {
    text: request.text,
    targetLanguage: request.targetLanguage ?? null,
    customInstructions: request.customInstructions ?? null,
    partId: request.partId ?? null,
    recordKind: request.recordKind ?? null,
    persist: request.persist ?? false,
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
  return invoke<ConversationTranslationResult>("translate_conversation_card", {
    params: toCommandParams(request),
  });
}

/**
 * 启动静默（`user_visible: false`）的三阶段 ADR-0017 `TaskPipeline` 卡片翻译任务。
 * 统一经 `task-updated` 推送状态，切页卸载不丢译文。
 */
export async function startCardTranslationTask(
  request: ConversationCardTranslationRequest,
): Promise<TaskView> {
  assertDesktopTranslationRuntime();
  const raw = await invoke<unknown>("start_card_translation", {
    params: toCommandParams(request),
  });
  return normalizeTaskView(raw);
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

export function translationPhaseFromTask(
  task: TaskView,
): TranslationPhase | undefined {
  if (task.state === "cancelling") return "cancelling";
  if (task.state === "pending") return "queued";
  if (task.state !== "running") return undefined;

  const runningStage = task.stages.find((stage) => stage.status === "running");
  switch (runningStage?.id) {
    case "translation_prepare":
      return "initializing";
    case "translation_dispatch":
      return "prompting";
    case "translation_commit":
      return "cleaning_up";
    default:
      return "prompting";
  }
}

export function extractTranslatedTextFromTask(task: TaskView): string | null {
  if (!task.result || typeof task.result !== "object") {
    return null;
  }
  const value = (task.result as Record<string, unknown>).translated_text;
  return typeof value === "string" ? value : null;
}

function assertDesktopTranslationRuntime() {
  if (!isTauriRuntime()) {
    throw new Error("AI execution tasks require the desktop app runtime");
  }
}
