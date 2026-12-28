/* @vitest-environment jsdom */

import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TaskView } from "../../types/taskCenter";
import {
  DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE,
  type ResolvedConversationTranslationSettings,
} from "../../store/settings/settingsSchema";

import {
  useConversationContentController,
  type ConversationTranslationTaskController,
} from "./useConversationContentController";
import type { ConversationContentBlock } from "./ConversationContentCards";

const t = ((key: string) => key) as never;
const settings: ResolvedConversationTranslationSettings = {
  customInstructions: null,
  provider: "cli",
  targetLanguage: DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE,
};
const block: ConversationContentBlock = {
  id: "block-1",
  partId: "part-1",
  role: "assistant",
  text: "hello",
  type: "answer",
};

function task(overrides: Partial<TaskView> = {}): TaskView {
  return {
    id: "task-1",
    kind: "aiexecution",
    category: "ai/translation",
    title: "翻译对话卡片",
    state: "running",
    userVisible: false,
    stages: [
      {
        id: "translation_prepare",
        name: "准备翻译片段",
        status: "succeeded",
        metrics: [],
        failures: [],
      },
      {
        id: "translation_dispatch",
        name: "执行翻译",
        status: "running",
        metrics: [],
        failures: [],
      },
      {
        id: "translation_commit",
        name: "写入译文",
        status: "pending",
        metrics: [],
        failures: [],
      },
    ],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: true },
    revision: 1,
    ...overrides,
  };
}

afterEach(() => cleanup());

describe("useConversationContentController", () => {
  it("keeps expanded and translated state across rerenders and isolates a new question scope", async () => {
    const translationAvailabilityChecker = vi.fn(async () => ({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1",
    }));
    const translationSaver = vi.fn(async () => undefined);
    const { result, rerender } = renderHook(
      ({ scopeKey }) =>
        useConversationContentController({
          blocks: [block],
          recordKind: "session",
          scopeKey,
          t,
          translationAvailabilityChecker,
          translationSaver,
          translationSettings: settings,
          translator: async () => ({
            translated_text: "你好",
            persisted: false,
          }),
        }),
      { initialProps: { scopeKey: "question-1" } },
    );

    await waitFor(() =>
      expect(result.current.translationAvailability).toBe("available"),
    );
    act(() => result.current.toggleExpanded(block.id));
    expect(result.current.expandedBlockIds.has(block.id)).toBe(true);
    await act(async () => result.current.translateBlock(block));
    expect(result.current.getTranslatedText(block)).toBe("你好");
    expect(translationSaver).toHaveBeenCalledWith(
      expect.objectContaining({ partId: "part-1", translatedText: "你好" }),
    );
    expect(translationAvailabilityChecker).toHaveBeenCalledTimes(1);

    rerender({ scopeKey: "question-2" });
    expect(result.current.expandedBlockIds.has(block.id)).toBe(false);
    expect(result.current.getTranslatedText(block)).toBeUndefined();
  });

  it("tracks silent TaskPipeline phase and result without frontend write-back", async () => {
    let currentTask = task();
    const translationSaver = vi.fn(async () => undefined);
    const controller: ConversationTranslationTaskController = {
      cancelTask: vi.fn(async () => {
        currentTask = task({ state: "cancelling" });
        return currentTask;
      }),
      startTranslation: vi.fn(async () => currentTask),
      tasks: [],
    };
    const translationAvailabilityChecker = vi.fn(async () => ({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1",
    }));
    const { result, rerender, unmount } = renderHook(() =>
      useConversationContentController({
        blocks: [block],
        recordKind: "session",
        t,
        translationAvailabilityChecker,
        translationSaver,
        translationSettings: settings,
        translationTaskController: controller,
      }),
    );

    await waitFor(() =>
      expect(result.current.translationAvailability).toBe("available"),
    );
    await act(async () => result.current.translateBlock(block));
    expect(controller.startTranslation).toHaveBeenCalledWith(
      expect.objectContaining({
        partId: "part-1",
        persist: true,
        recordKind: "session",
        text: "hello",
      }),
    );
    controller.tasks = [currentTask];
    rerender();
    expect(result.current.isTranslating(block.id)).toBe(true);
    expect(result.current.getTranslationPhase(block.id)).toBe("prompting");

    currentTask = task({
      result: { translated_text: "translated", persisted: true },
      state: "succeeded",
      revision: 2,
    });
    controller.tasks = [currentTask];
    rerender();
    await waitFor(() =>
      expect(result.current.getTranslatedText(block)).toBe("translated"),
    );
    // Server commits atomically inside TaskPipeline; frontend never writes back.
    expect(translationSaver).not.toHaveBeenCalled();
    expect(controller.startTranslation).toHaveBeenCalledTimes(1);
    unmount();
  });

  it("reports task failures through the global callback without retaining a card error", async () => {
    let currentTask = task();
    const onTranslationError = vi.fn();
    const translationAvailabilityChecker = vi.fn(async () => ({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1",
    }));
    const controller: ConversationTranslationTaskController = {
      cancelTask: vi.fn(async () => currentTask),
      startTranslation: vi.fn(async () => currentTask),
      tasks: [],
    };
    const { result, rerender } = renderHook(() =>
      useConversationContentController({
        blocks: [block],
        onTranslationError,
        recordKind: "session",
        t,
        translationAvailabilityChecker,
        translationSettings: settings,
        translationTaskController: controller,
      }),
    );

    await waitFor(() =>
      expect(result.current.translationAvailability).toBe("available"),
    );
    await act(async () => result.current.translateBlock(block));
    currentTask = task({
      errorSummary: "translation failed",
      state: "failed",
      revision: 2,
    });
    controller.tasks = [currentTask];
    rerender();

    await waitFor(() =>
      expect(onTranslationError).toHaveBeenCalledWith(
        "conversation.content.translationFailed",
      ),
    );
  });

  it("clears translating state cleanly when large persisted translation omits inline text", async () => {
    let currentTask = task();
    const onTranslationError = vi.fn();
    const controller: ConversationTranslationTaskController = {
      cancelTask: vi.fn(async () => currentTask),
      startTranslation: vi.fn(async () => currentTask),
      tasks: [],
    };
    const translationAvailabilityChecker = vi.fn(async () => ({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1",
    }));
    const { result, rerender } = renderHook(() =>
      useConversationContentController({
        blocks: [block],
        onTranslationError,
        recordKind: "session",
        t,
        translationAvailabilityChecker,
        translationSettings: settings,
        translationTaskController: controller,
      }),
    );

    await waitFor(() =>
      expect(result.current.translationAvailability).toBe("available"),
    );
    await act(async () => result.current.translateBlock(block));
    currentTask = task({
      result: { translated_text: "", persisted: true },
      state: "succeeded",
      revision: 2,
    });
    controller.tasks = [currentTask];
    rerender();

    await waitFor(() =>
      expect(result.current.isTranslating(block.id)).toBe(false),
    );
    expect(onTranslationError).not.toHaveBeenCalled();
  });
});
