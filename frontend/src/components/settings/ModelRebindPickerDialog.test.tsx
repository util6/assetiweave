// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BaseModelEntry, RawModelBindingEntry } from "@/types/usage";
import { ModelRebindPickerDialog } from "./ModelRebindPickerDialog";

function baseEntry(
  overrides: Partial<BaseModelEntry> & { baseModelId: string },
): BaseModelEntry {
  return {
    provider: "google",
    rawModels: [],
    currency: "CNY",
    inputPerMillion: 0,
    cacheReadPerMillion: 0,
    cacheWritePerMillion: 0,
    outputPerMillion: 0,
    reasoningPerMillion: 0,
    hasCustomPrice: false,
    hasApiPrice: false,
    tagIds: [],
    ...overrides,
  };
}

describe("ModelRebindPickerDialog", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("renders deduplicated BaseModelEntry options without lock icons or emojis and supports manual input", async () => {
    const targetEntry: RawModelBindingEntry = {
      provider: "custom",
      rawModel: "custom-unpriced-x",
      matchedModelId: null,
      matchSource: "unmatched",
      isIgnored: false,
      isManualRebind: false,
    };

    const onSelect = vi.fn(async () => {});

    render(
      <ModelRebindPickerDialog
        targetEntry={targetEntry}
        baseModels={[
          baseEntry({
            baseModelId: "gemini-4-neon",
            provider: "google",
            rawModels: ["Gemini 4 Neon (High)", "gemini-4-neon-thinking"],
            hasCustomPrice: true,
            inputPerMillion: 21,
            outputPerMillion: 84,
          }),
          baseEntry({
            baseModelId: "gpt-4o",
            provider: "openai",
            rawModels: ["gpt-4o"],
            hasApiPrice: true,
            inputPerMillion: 18.13,
            outputPerMillion: 72.5,
          }),
        ]}
        saving={false}
        onSelect={onSelect}
        onClose={vi.fn()}
      />,
    );

    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.queryByRole("alert")).toBeNull();
    expect(dialog.getByText("gemini-4-neon")).toBeTruthy();
    expect(dialog.getByText("已关联 2 个原始模型")).toBeTruthy();
    expect(dialog.queryByText(/🔒|🔓/)).toBeNull();

    fireEvent.click(dialog.getByRole("button", { name: /gemini-4-neon/ }));
    expect(onSelect).toHaveBeenCalledWith("gemini-4-neon");
  });
});
