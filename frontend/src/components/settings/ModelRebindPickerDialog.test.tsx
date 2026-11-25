// @vitest-environment jsdom

import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ModelPriceEntry } from "@/types/usage";
import { ModelRebindPickerDialog } from "./ModelRebindPickerDialog";

function priceEntry(
  overrides: Partial<ModelPriceEntry> & { rawModel: string },
): ModelPriceEntry {
  return {
    provider: "google",
    modelPatterns: [overrides.rawModel],
    currency: "CNY",
    inputPerMillion: 0,
    cacheReadPerMillion: 0,
    cacheWritePerMillion: 0,
    outputPerMillion: 0,
    reasoningPerMillion: 0,
    matchedModelId: null,
    matchSource: "auto_matched",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    ...overrides,
  };
}

describe("ModelRebindPickerDialog", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("aggregates same-base candidates into a single selectable target", () => {
    const targetEntry = priceEntry({
      provider: "custom",
      rawModel: "custom-unpriced-x",
      matchSource: "unmatched",
    });
    // 同一底座的两条原始写法：展示名变体排在前面，规范名排在后面。
    const displayNameVariant = priceEntry({
      rawModel: "Gemini 4 Neon (High)",
      matchedModelId: "gemini-4-neon",
      priceLocked: true,
      inputPerMillion: 21,
      outputPerMillion: 84,
    });
    const canonicalVariant = priceEntry({
      rawModel: "gemini-4-neon",
      matchedModelId: "gemini-4-neon",
      inputPerMillion: 21,
      outputPerMillion: 84,
    });

    render(
      <ModelRebindPickerDialog
        targetEntry={targetEntry}
        localModels={[displayNameVariant, canonicalVariant]}
        saving={false}
        onSelect={vi.fn(async () => {})}
        onClose={vi.fn()}
      />,
    );

    const dialog = within(screen.getByRole("dialog"));
    expect(
      dialog.getAllByRole("button", { name: /gemini-4-neon/ }),
    ).toHaveLength(1);
    expect(dialog.queryByText("Gemini 4 Neon (High)")).toBeNull();
  });
});
