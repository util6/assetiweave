import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  checkConversationTranslationAvailability,
  extractTranslatedTextFromTask,
  listConversationTranslationModels,
  startCardTranslationTask,
  translateConversationCardContent,
  translationPhaseFromTask,
} from "./cardTranslation";
import { normalizeTaskView } from "../types/taskCenter";
import { invoke } from "@tauri-apps/api/core";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

describe("cardTranslation", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("reports the slot unavailable outside the Tauri runtime", async () => {
    vi.unstubAllGlobals();

    await expect(checkConversationTranslationAvailability()).resolves.toEqual({
      available: false,
      agent_id: null,
      installed: false,
      version: null,
      error: "card translation requires the desktop app runtime",
    });
    await expect(listConversationTranslationModels()).resolves.toEqual({
      error: "translation model listing requires the desktop app runtime",
      models: [],
    });
  });

  it("checks the translation.card binding availability", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({
      available: true,
      agent_id: "opencode",
      installed: true,
      version: null,
      error: null,
    });

    await expect(checkConversationTranslationAvailability()).resolves.toEqual({
      available: true,
      agent_id: "opencode",
      installed: true,
      version: null,
      error: null,
    });
    expect(invoke).toHaveBeenCalledWith("check_translation_availability");
  });

  it("invokes direct card translation without client-side template splicing or provider selector", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({
      translated_text: "运行测试",
      persisted: false,
    });

    await expect(
      translateConversationCardContent({
        text: "Run tests",
        targetLanguage: "简体中文",
        customInstructions: "Keep concise",
        persist: false,
      }),
    ).resolves.toEqual({ translated_text: "运行测试", persisted: false });

    expect(invoke).toHaveBeenCalledWith("translate_conversation_card", {
      params: {
        text: "Run tests",
        targetLanguage: "简体中文",
        customInstructions: "Keep concise",
        partId: null,
        recordKind: null,
        persist: false,
      },
    });
  });

  it("starts a silent three-stage card translation pipeline task", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({
      id: "task-tr-1",
      kind: "aiexecution",
      title: "翻译对话卡片",
      state: "running",
      userVisible: false,
      stages: [
        {
          id: "translation_prepare",
          name: "准备",
          status: "succeeded",
          metrics: [],
          failures: [],
        },
        {
          id: "translation_dispatch",
          name: "翻译",
          status: "running",
          metrics: [],
          failures: [],
        },
        {
          id: "translation_commit",
          name: "落盘",
          status: "pending",
          metrics: [],
          failures: [],
        },
      ],
      metrics: [],
      failures: [],
      capabilities: { cancellable: true, retryable: false, clearable: true },
      revision: 2,
    });

    const task = await startCardTranslationTask({
      text: "Hello",
      targetLanguage: "简体中文",
      partId: "part-1",
      recordKind: "session",
      persist: true,
    });

    expect(invoke).toHaveBeenCalledWith("start_card_translation", {
      params: {
        text: "Hello",
        targetLanguage: "简体中文",
        customInstructions: null,
        partId: "part-1",
        recordKind: "session",
        persist: true,
      },
    });
    expect(task.userVisible).toBe(false);
    expect(translationPhaseFromTask(task)).toBe("prompting");
    expect(
      extractTranslatedTextFromTask(
        normalizeTaskView({
          ...task,
          state: "succeeded",
          result: { translated_text: "你好", persisted: true },
        }),
      ),
    ).toBe("你好");
  });

  it("lists models of the translation.card binding", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({
      models: ["model-a"],
      error: null,
    });

    await expect(listConversationTranslationModels()).resolves.toEqual({
      models: ["model-a"],
      error: null,
    });
    expect(invoke).toHaveBeenCalledWith("list_conversation_translation_models");
  });
});
