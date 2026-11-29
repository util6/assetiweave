// @vitest-environment jsdom

import {
  fireEvent,
  render,
  screen,
  cleanup,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConversationPricingSettingsPanel } from "./ConversationPricingSettingsPanel";
import * as usageService from "@/services/usage";

const taskCenterMock = vi.hoisted(() => ({
  current: null as null | { tasks: unknown[] },
}));

vi.mock("@/app/backgroundTasks/TaskCenterProvider", () => ({
  useOptionalTaskCenter: () => taskCenterMock.current,
}));

const registerSpy = vi.hoisted(() => vi.fn(() => () => {}));
vi.mock("@/app/backgroundTasks/taskInvalidationRegistry", () => ({
  taskInvalidationRegistry: { register: registerSpy },
}));

function stage(id: string, name: string, status: string) {
  return {
    id,
    name,
    status,
    metrics: [],
    failures: [],
  };
}

function pricingSyncTask(overrides: Record<string, unknown> = {}) {
  return {
    id: "task-pricing-1",
    kind: "modelpricingsync",
    category: "conversation/pricing_sync",
    title: "模型价格同步",
    state: "running",
    outcome: null,
    stages: [
      stage("fetch_pricing", "获取最新价格与外汇汇率", "succeeded"),
      stage("persist_catalog", "写入本地价格库持久化缓存", "running"),
    ],
    metrics: [],
    failures: [],
    capabilities: {
      cancellable: true,
      retryable: false,
      clearable: true,
    },
    revision: 1,
    ...overrides,
  };
}

describe("ConversationPricingSettingsPanel", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    taskCenterMock.current = null;
    registerSpy.mockClear();
  });

  const mockStatus = {
    localModelsCount: 5,
    exchangeRate: 7.25,
    activeChannel: "litellm",
    catalogVersion: "v1",
    lastUpdatedAt: new Date().toISOString(),
  };

  const mockCatalog = {
    catalogVersion: "bundled",
    updatedAt: new Date().toISOString(),
    usdToCnyRate: 7.25,
    activeChannel: "litellm",
    localModels: [
      {
        provider: "custom",
        modelPatterns: ["custom-unpriced-x"],
        rawModel: "custom-unpriced-x",
        matchedModelId: null,
        matchSource: "unmatched",
        priceLocked: false,
        isIgnored: false,
        isManualRebind: false,
        currency: "CNY",
        inputPerMillion: 0,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: 0,
        reasoningPerMillion: 0,
      },
      {
        provider: "openai",
        modelPatterns: ["gpt-4o"],
        rawModel: "gpt-4o",
        matchedModelId: "gpt-4o",
        matchSource: "auto_matched",
        priceLocked: false,
        isIgnored: false,
        isManualRebind: false,
        currency: "CNY",
        inputPerMillion: 18.13,
        cacheReadPerMillion: 9.06,
        cacheWritePerMillion: 18.13,
        outputPerMillion: 72.5,
        reasoningPerMillion: 0,
        rawCurrency: "USD",
        rawInputPerMillion: 2.5,
        rawOutputPerMillion: 10.0,
      },
      {
        provider: "anthropic",
        modelPatterns: ["Claude 3.7 Sonnet (High)"],
        rawModel: "Claude 3.7 Sonnet (High)",
        matchedModelId: "claude-3-7-sonnet*",
        matchSource: "manual_rebind",
        priceLocked: true,
        isIgnored: false,
        isManualRebind: true,
        currency: "CNY",
        inputPerMillion: 21.75,
        cacheReadPerMillion: 2.18,
        cacheWritePerMillion: 27.19,
        outputPerMillion: 108.75,
        reasoningPerMillion: 108.75,
        rawCurrency: "USD",
        rawInputPerMillion: 3.0,
        rawOutputPerMillion: 15.0,
      },
      {
        provider: "qwen",
        modelPatterns: ["qwen-2.5-free"],
        rawModel: "qwen-2.5-free",
        matchedModelId: "qwen-2.5-free",
        matchSource: "user_override",
        priceLocked: true,
        isIgnored: false,
        isManualRebind: false,
        currency: "CNY",
        inputPerMillion: 0,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: 0,
        reasoningPerMillion: 0,
      },
      {
        provider: "unknown",
        modelPatterns: ['ERROR: {"broken":true}'],
        rawModel: 'ERROR: {"broken":true}',
        matchedModelId: null,
        matchSource: "ignored",
        priceLocked: true,
        isIgnored: true,
        isManualRebind: false,
        currency: "CNY",
        inputPerMillion: 0,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: 0,
        reasoningPerMillion: 0,
      },
    ],
  };

  it("renders exchange rate and local models view by default with dual columns and consistent counts", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );

    render(<ConversationPricingSettingsPanel />);

    expect(await screen.findByText("参考汇率与在线同步")).toBeDefined();
    expect(screen.getByText("本地已用: 5 款")).toBeDefined();
    expect(screen.queryByText(/全网库/)).toBeNull();
    expect(screen.queryByRole("button", { name: /全网参考库/ })).toBeNull();
    expect(screen.getByText("渠道: litellm")).toBeDefined();

    // Two distinct columns
    expect(screen.getByText("原始模型名")).toBeDefined();
    expect(screen.getByText("匹配模型")).toBeDefined();

    // Status & lock badges
    expect(screen.getByText("未定价")).toBeDefined();
    expect(screen.getAllByText("已定价（免费）").length).toBe(2);
    expect(screen.getAllByText("已忽略").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("🔒 已锁定").length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText("🔓 未锁定").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("Claude 3.7 Sonnet (High)")).toBeDefined();
    expect(screen.getByText("claude-3-7-sonnet*")).toBeDefined();
  });

  it("handles modifying exchange rate and saving", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const setRateSpy = vi
      .spyOn(usageService, "setModelPricingExchangeRate")
      .mockResolvedValue({
        ...mockStatus,
        exchangeRate: 7.35,
      });

    render(<ConversationPricingSettingsPanel />);

    await screen.findByText("参考汇率与在线同步");

    const input = screen.getByDisplayValue("7.25");
    fireEvent.change(input, { target: { value: "7.35" } });

    const saveBtn = screen.getByRole("button", { name: /保存汇率$/ });
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(setRateSpy).toHaveBeenCalledWith(7.35);
    });
  });

  it("triggers online pricing synchronization", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const syncSpy = vi
      .spyOn(usageService, "updateModelPricingCatalog")
      .mockResolvedValue({
        id: "task-sync-1",
        state: "running",
      });

    render(<ConversationPricingSettingsPanel />);

    await screen.findByText("参考汇率与在线同步");

    const syncBtn = screen.getByRole("button", { name: /在线同步最新价格/ });
    fireEvent.click(syncBtn);

    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith(true);
    });
  });

  it("searches and filters models", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );

    render(<ConversationPricingSettingsPanel />);

    await screen.findByText("Claude 3.7 Sonnet (High)");

    const searchInput = screen.getByPlaceholderText("搜索模型或厂商...");
    fireEvent.change(searchInput, { target: { value: "claude" } });

    expect(screen.queryByText("custom-unpriced-x")).toBeNull();
    expect(screen.getByText("Claude 3.7 Sonnet (High)")).toBeDefined();
  });

  it("supports editing a model price and saving it", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const saveEntrySpy = vi
      .spyOn(usageService, "saveModelPriceEntry")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);

    await screen.findByText("custom-unpriced-x");

    const editBtns = screen.getAllByRole("button", { name: /编辑/ });
    fireEvent.click(editBtns[0]);

    const saveModelBtn = screen.getByRole("button", { name: "保存" });
    expect(saveModelBtn).toBeDefined();

    fireEvent.click(saveModelBtn);

    await waitFor(() => {
      expect(saveEntrySpy).toHaveBeenCalledTimes(1);
    });
  });

  it("supports searchable local base-model picker rebinding and unbinding", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const rebindSpy = vi
      .spyOn(usageService, "rebindModelPricingAlias")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("custom-unpriced-x");

    // Open picker for first row (custom-unpriced-x): lists local used models only
    fireEvent.click(screen.getAllByRole("button", { name: /改绑/ })[0]);

    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.queryByRole("button", { name: /全网参考库/ })).toBeNull();

    const localSearch = await dialog.findByPlaceholderText(
      "搜索本地已用模型名、匹配底座或厂商...",
    );
    expect(
      dialog.getByRole("button", { name: /qwen-2\.5-free/ }),
    ).toBeDefined();
    expect(
      dialog.getByRole("button", { name: /Claude 3\.7 Sonnet \(High\)/ }),
    ).toBeDefined();
    expect(dialog.queryByRole("button", { name: /ERROR:/ })).toBeNull();

    fireEvent.change(localSearch, { target: { value: "qwen" } });
    fireEvent.click(
      await dialog.findByRole("button", { name: /qwen-2\.5-free/ }),
    );

    await waitFor(() => {
      expect(rebindSpy).toHaveBeenCalledWith(
        "custom-unpriced-x",
        "qwen-2.5-free",
      );
    });

    // Unbind manual rebind row (Claude 3.7 Sonnet (High))
    fireEvent.click(screen.getByRole("button", { name: /恢复自动/ }));

    await waitFor(() => {
      expect(rebindSpy).toHaveBeenCalledWith("Claude 3.7 Sonnet (High)", null);
    });
  });

  it("binds a manually typed base id when no local candidate matches", async () => {
    const onlyUnmatchedLocalCatalog = {
      ...mockCatalog,
      localModels: [mockCatalog.localModels[0]],
    };
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 1,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      onlyUnmatchedLocalCatalog,
    );
    const rebindSpy = vi
      .spyOn(usageService, "rebindModelPricingAlias")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("custom-unpriced-x");

    fireEvent.click(screen.getByRole("button", { name: /改绑/ }));
    const dialog = within(await screen.findByRole("dialog"));

    expect(dialog.queryByRole("button", { name: /deepseek-chat/ })).toBeNull();

    const manualInput = await dialog.findByPlaceholderText("例如 gpt-4.1");
    fireEvent.change(manualInput, { target: { value: "  gpt-4.1  " } });
    fireEvent.click(dialog.getByRole("button", { name: /^绑定$/ }));

    await waitFor(() => {
      expect(rebindSpy).toHaveBeenCalledWith("custom-unpriced-x", "gpt-4.1");
    });
  });

  it("supports unlocking locked prices and ignoring/restoring raw models", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const unlockSpy = vi
      .spyOn(usageService, "setModelPricingLock")
      .mockResolvedValue(mockStatus);
    const ignoreSpy = vi
      .spyOn(usageService, "setModelPricingIgnored")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("custom-unpriced-x");

    // Unlock locked price row
    const unlockBtns = screen.getAllByRole("button", { name: /解锁/ });
    fireEvent.click(unlockBtns[0]);

    await waitFor(() => {
      expect(unlockSpy).toHaveBeenCalledWith("claude-3-7-sonnet*", false);
    });

    // Ignore unmatched row
    const ignoreBtn = screen.getByRole("button", { name: /忽略该原始模型/ });
    fireEvent.click(ignoreBtn);

    await waitFor(() => {
      expect(ignoreSpy).toHaveBeenCalledWith(
        "custom-unpriced-x",
        "custom",
        true,
      );
    });

    // Restore ignored row
    const restoreBtn = screen.getByRole("button", { name: /恢复该原始模型/ });
    fireEvent.click(restoreBtn);

    await waitFor(() => {
      expect(ignoreSpy).toHaveBeenCalledWith(
        'ERROR: {"broken":true}',
        "unknown",
        false,
      );
    });
  });

  it("preserves backend sorting order and paginates local models at 15 per page", async () => {
    const manyLocal = Array.from({ length: 18 }, (_, i) => ({
      provider: i === 0 ? "zzz" : "openai",
      modelPatterns: [i === 0 ? "unpriced-top" : `model-${i}`],
      rawModel: i === 0 ? "unpriced-top" : `model-${i}`,
      matchedModelId: i === 0 ? null : `model-${i}`,
      matchSource: i === 0 ? "unmatched" : "auto_matched",
      priceLocked: false,
      isIgnored: false,
      isManualRebind: false,
      currency: "CNY",
      inputPerMillion: i === 0 ? 0 : 10,
      cacheReadPerMillion: 0,
      cacheWritePerMillion: 0,
      outputPerMillion: i === 0 ? 0 : 20,
      reasoningPerMillion: 0,
    }));

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 18,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue({
      ...mockCatalog,
      localModels: manyLocal,
    });

    render(<ConversationPricingSettingsPanel />);

    // Row 0 (unpriced-top) appears on page 1, model-15 appears on page 2
    expect(await screen.findByText("unpriced-top")).toBeDefined();
    expect(screen.getByText("1 / 2")).toBeDefined();
    expect(screen.queryByText("model-15")).toBeNull();

    // Go to page 2
    const nextBtn = screen.getByRole("button", { name: "下一页" });
    fireEvent.click(nextBtn);

    expect(
      (await screen.findAllByText("model-15")).length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText("unpriced-top")).toBeNull();
  });

  it("restores a running pricing sync task from the task center without starting a new one", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    const syncSpy = vi.spyOn(usageService, "updateModelPricingCatalog");
    taskCenterMock.current = { tasks: [pricingSyncTask()] };

    render(<ConversationPricingSettingsPanel />);

    await screen.findByText("参考汇率与在线同步");
    expect(screen.getByText(/1\/2 阶段/)).toBeDefined();
    expect(screen.getByText(/写入本地价格库持久化缓存/)).toBeDefined();
    expect(syncSpy).not.toHaveBeenCalled();

    expect(registerSpy).toHaveBeenCalledWith(
      "conversation/pricing_sync",
      expect.any(Function),
    );
  });

  it("reloads catalog and status when the pricing sync task succeeds", async () => {
    const statusSpy = vi
      .spyOn(usageService, "getModelPricingStatus")
      .mockResolvedValue(mockStatus);
    const catalogSpy = vi
      .spyOn(usageService, "getModelPricingCatalog")
      .mockResolvedValue(mockCatalog);
    taskCenterMock.current = { tasks: [pricingSyncTask()] };

    const { rerender } = render(<ConversationPricingSettingsPanel />);
    await screen.findByText(/1\/2 阶段/);
    expect(statusSpy).toHaveBeenCalledTimes(1);

    taskCenterMock.current = {
      tasks: [
        pricingSyncTask({
          state: "succeeded",
          result: {
            channelUsed: "litellm",
            modelsCount: 42,
            exchangeRate: 7.31,
            catalogVersion: "v2",
            updatedAt: new Date().toISOString(),
            downgraded: false,
            warning: null,
          },
        }),
      ],
    };
    rerender(<ConversationPricingSettingsPanel />);

    await waitFor(() => {
      expect(statusSpy).toHaveBeenCalledTimes(2);
      expect(catalogSpy).toHaveBeenCalledTimes(2);
    });
    expect(screen.getByText(/渠道 litellm/)).toBeDefined();
    expect(screen.getByText(/更新 42 款模型/)).toBeDefined();
  });

  it("shows a degraded banner when the sync falls back to cached pricing", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    taskCenterMock.current = { tasks: [pricingSyncTask()] };

    const { rerender } = render(<ConversationPricingSettingsPanel />);
    await screen.findByText(/1\/2 阶段/);

    taskCenterMock.current = {
      tasks: [
        pricingSyncTask({
          state: "succeeded",
          result: {
            channelUsed: "cache",
            modelsCount: 7,
            exchangeRate: 7.25,
            catalogVersion: "v1",
            updatedAt: new Date().toISOString(),
            downgraded: true,
            warning: "远端价格渠道均不可达，已回落到本地缓存",
          },
        }),
      ],
    };
    rerender(<ConversationPricingSettingsPanel />);

    await screen.findByText(/远端价格渠道均不可达/);
    expect(screen.getByText(/渠道 cache/)).toBeDefined();
  });

  it("renders every raw model of the same base as its own row with source badges", async () => {
    const sameBaseCatalog = {
      ...mockCatalog,
      localModels: [
        {
          provider: "google",
          modelPatterns: ["Gemini 4 Neon (High)"],
          rawModel: "Gemini 4 Neon (High)",
          matchedModelId: "gemini-4-neon",
          matchSource: "user_override",
          priceLocked: true,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
        {
          provider: "google",
          modelPatterns: ["gemini-4-neon-high"],
          rawModel: "gemini-4-neon-high",
          matchedModelId: "gemini-4-neon",
          matchSource: "auto_matched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
      ],
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 2,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      sameBaseCatalog,
    );

    render(<ConversationPricingSettingsPanel />);

    expect(await screen.findByText("Gemini 4 Neon (High)")).toBeDefined();
    expect(screen.getByText("gemini-4-neon-high")).toBeDefined();
    expect(screen.getAllByText("gemini-4-neon").length).toBeGreaterThanOrEqual(
      2,
    );
    expect(screen.getByText("自定义锁定")).toBeDefined();
    expect(screen.getByText("自动匹配")).toBeDefined();
  });

  it("matches search on the canonical base id for every raw variant", async () => {
    const sameBaseCatalog = {
      ...mockCatalog,
      localModels: [
        {
          provider: "google",
          modelPatterns: ["Gemini 4 Neon (High)"],
          rawModel: "Gemini 4 Neon (High)",
          matchedModelId: "gemini-4-neon",
          matchSource: "auto_matched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
        {
          provider: "google",
          modelPatterns: ["gemini-4-neon-high"],
          rawModel: "gemini-4-neon-high",
          matchedModelId: "gemini-4-neon",
          matchSource: "auto_matched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
      ],
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 2,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      sameBaseCatalog,
    );

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("Gemini 4 Neon (High)");

    fireEvent.change(screen.getByPlaceholderText("搜索模型或厂商..."), {
      target: { value: "gemini-4-neon" },
    });

    expect(screen.getByText("Gemini 4 Neon (High)")).toBeDefined();
    expect(screen.getByText("gemini-4-neon-high")).toBeDefined();
  });

  it("saves the edited raw model and reflects the refreshed base-wide price on every row", async () => {
    const initialCatalog = {
      ...mockCatalog,
      localModels: [
        {
          provider: "google",
          modelPatterns: ["Gemini 4 Neon (High)"],
          rawModel: "Gemini 4 Neon (High)",
          matchedModelId: "gemini-4-neon",
          matchSource: "auto_matched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
        {
          provider: "google",
          modelPatterns: ["gemini-4-neon-high"],
          rawModel: "gemini-4-neon-high",
          matchedModelId: "gemini-4-neon",
          matchSource: "auto_matched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
      ],
    };
    const refreshedCatalog = {
      ...initialCatalog,
      localModels: initialCatalog.localModels.map((m) => ({
        ...m,
        priceLocked: true,
        matchSource: "user_override",
        inputPerMillion: 99,
        outputPerMillion: 88,
      })),
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 2,
    });
    vi.spyOn(usageService, "getModelPricingCatalog")
      .mockResolvedValueOnce(initialCatalog)
      .mockResolvedValue(refreshedCatalog);
    const saveEntrySpy = vi
      .spyOn(usageService, "saveModelPriceEntry")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);

    const displayRow = (
      await screen.findByText("Gemini 4 Neon (High)")
    ).closest("tr");
    expect(displayRow).not.toBeNull();

    fireEvent.click(
      within(displayRow as HTMLElement).getByRole("button", { name: /编辑/ }),
    );

    const spinbuttons = within(displayRow as HTMLElement).getAllByRole(
      "spinbutton",
    );
    fireEvent.change(spinbuttons[0], { target: { value: "99" } });
    fireEvent.change(spinbuttons[1], { target: { value: "88" } });
    fireEvent.change(spinbuttons[2], { target: { value: "0" } });

    fireEvent.click(
      within(displayRow as HTMLElement).getByRole("button", { name: "保存" }),
    );

    await waitFor(() => {
      expect(saveEntrySpy).toHaveBeenCalledTimes(1);
    });
    expect(saveEntrySpy.mock.calls[0][0]).toMatchObject({
      rawModel: "Gemini 4 Neon (High)",
      matchedModelId: "gemini-4-neon",
      inputPerMillion: 99,
      outputPerMillion: 88,
    });

    // 后端刷新后同一底座的两条原始写法都应展示同一新价。
    await waitFor(() => {
      expect(screen.getAllByText("¥99.00")).toHaveLength(2);
      expect(screen.getAllByText("¥88.00")).toHaveLength(2);
    });
  });

  it("restores a manual rebind for the current raw model only", async () => {
    const catalog = {
      ...mockCatalog,
      localModels: [
        {
          provider: "google",
          modelPatterns: ["Gemini 4 Neon (Low)"],
          rawModel: "Gemini 4 Neon (Low)",
          matchedModelId: "gemini-4-neon",
          matchSource: "manual_rebind",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: true,
          currency: "CNY",
          inputPerMillion: 21,
          cacheReadPerMillion: 2,
          cacheWritePerMillion: 3,
          outputPerMillion: 84,
          reasoningPerMillion: 84,
        },
      ],
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 1,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(catalog);
    const rebindSpy = vi
      .spyOn(usageService, "rebindModelPricingAlias")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("Gemini 4 Neon (Low)");

    fireEvent.click(screen.getByRole("button", { name: /恢复自动/ }));

    await waitFor(() => {
      expect(rebindSpy).toHaveBeenCalledWith("Gemini 4 Neon (Low)", null);
    });
  });

  it("ignores and then restores the current raw model entry", async () => {
    const catalog = {
      ...mockCatalog,
      localModels: [
        {
          provider: "custom",
          modelPatterns: ["custom-unpriced-x"],
          rawModel: "custom-unpriced-x",
          matchedModelId: null,
          matchSource: "unmatched",
          priceLocked: false,
          isIgnored: false,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 0,
          cacheReadPerMillion: 0,
          cacheWritePerMillion: 0,
          outputPerMillion: 0,
          reasoningPerMillion: 0,
        },
        {
          provider: "unknown",
          modelPatterns: ['ERROR: {"broken":true}'],
          rawModel: 'ERROR: {"broken":true}',
          matchedModelId: null,
          matchSource: "ignored",
          priceLocked: true,
          isIgnored: true,
          isManualRebind: false,
          currency: "CNY",
          inputPerMillion: 0,
          cacheReadPerMillion: 0,
          cacheWritePerMillion: 0,
          outputPerMillion: 0,
          reasoningPerMillion: 0,
        },
      ],
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 2,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(catalog);
    const ignoreSpy = vi
      .spyOn(usageService, "setModelPricingIgnored")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);
    await screen.findByText("custom-unpriced-x");

    fireEvent.click(screen.getByRole("button", { name: /忽略该原始模型/ }));
    await waitFor(() => {
      expect(ignoreSpy).toHaveBeenCalledWith(
        "custom-unpriced-x",
        "custom",
        true,
      );
    });

    fireEvent.click(screen.getByRole("button", { name: /恢复该原始模型/ }));
    await waitFor(() => {
      expect(ignoreSpy).toHaveBeenLastCalledWith(
        'ERROR: {"broken":true}',
        "unknown",
        false,
      );
    });
  });

  it("shows the task error summary when the pricing sync fails", async () => {
    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue(
      mockStatus,
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      mockCatalog,
    );
    taskCenterMock.current = { tasks: [pricingSyncTask()] };

    const { rerender } = render(<ConversationPricingSettingsPanel />);
    await screen.findByText(/1\/2 阶段/);

    taskCenterMock.current = {
      tasks: [
        pricingSyncTask({
          state: "failed",
          errorSummary: "网络同步模型价格失败：连接超时",
        }),
      ],
    };
    rerender(<ConversationPricingSettingsPanel />);

    await screen.findByText("网络同步模型价格失败：连接超时");
  });

  it("supports creating, reordering, deleting model tags and tagging canonical base models", async () => {
    const taggedCatalog = {
      ...mockCatalog,
      modelTags: [
        { id: "tag_plan", name: "规划", colorTone: "primary" as const },
        { id: "tag_exec", name: "执行", colorTone: "neutral" as const },
      ],
      localModels: [
        ...mockCatalog.localModels.slice(0, 2).map((m) =>
          m.rawModel === "gpt-4o"
            ? { ...m, tagIds: ["tag_plan"] }
            : m,
        ),
        mockCatalog.localModels[4], // ignored row
      ],
    };

    vi.spyOn(usageService, "getModelPricingStatus").mockResolvedValue({
      ...mockStatus,
      localModelsCount: 3,
    });
    vi.spyOn(usageService, "getModelPricingCatalog").mockResolvedValue(
      taggedCatalog,
    );
    const upsertTagSpy = vi
      .spyOn(usageService, "upsertModelTag")
      .mockResolvedValue([
        ...taggedCatalog.modelTags,
        { id: "tag_fast", name: "极速", colorTone: "create" },
      ]);
    const reorderTagSpy = vi
      .spyOn(usageService, "reorderModelTags")
      .mockResolvedValue([
        taggedCatalog.modelTags[1],
        taggedCatalog.modelTags[0],
      ]);
    const deleteTagSpy = vi
      .spyOn(usageService, "deleteModelTag")
      .mockResolvedValue([taggedCatalog.modelTags[1]]);
    const setModelTagsSpy = vi
      .spyOn(usageService, "setModelTags")
      .mockResolvedValue(mockStatus);

    render(<ConversationPricingSettingsPanel />);

    expect(await screen.findByText("模型标签管理")).toBeDefined();
    expect(screen.getAllByText("规划").length).toBeGreaterThanOrEqual(2);

    // 未匹配/已忽略行禁止打标提示
    expect(screen.getByText("需先改绑底座")).toBeDefined();

    // 1. 搜索框可按标签名筛选模型
    const searchInput = screen.getByPlaceholderText("搜索模型或厂商...");
    fireEvent.change(searchInput, { target: { value: "规划" } });
    expect(screen.getAllByText("gpt-4o").length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText("custom-unpriced-x")).toBeNull();
    fireEvent.change(searchInput, { target: { value: "" } });

    // 2. 新建标签弹窗
    fireEvent.click(screen.getByRole("button", { name: /新建标签/ }));
    const editorDialog = within(await screen.findByRole("dialog"));
    fireEvent.change(editorDialog.getByLabelText("标签名称"), {
      target: { value: "极速" },
    });
    fireEvent.click(editorDialog.getByRole("button", { name: "新增" }));
    fireEvent.click(editorDialog.getByRole("button", { name: /保存标签/ }));

    await waitFor(() => {
      expect(upsertTagSpy).toHaveBeenCalledWith({
        id: null,
        name: "极速",
        colorTone: "create",
      });
    });

    // 3. 重排标签优先级（后移第一枚标签）
    fireEvent.click(screen.getByRole("button", { name: "后移标签 规划" }));
    await waitFor(() => {
      expect(reorderTagSpy).toHaveBeenCalledWith(["tag_exec", "tag_plan"]);
    });

    // 4. 在表格「标签」列为底座打标
    fireEvent.click(screen.getByRole("button", { name: "设置 gpt-4o 标签" }));
    const tagPopover = within(
      await screen.findByRole("dialog", { name: "gpt-4o 标签选择器" }),
    );
    expect(tagPopover.getByText(/标签按底座模型保存（gpt-4o）/)).toBeDefined();
    fireEvent.click(tagPopover.getByRole("checkbox", { name: "执行" }));

    await waitFor(() => {
      expect(setModelTagsSpy).toHaveBeenCalledWith("gpt-4o", [
        "tag_plan",
        "tag_exec",
      ]);
    });
    fireEvent.keyDown(document, { key: "Escape" });

    // 5. 删除标签（走 ConfirmDialog 确认）
    fireEvent.click(screen.getByRole("button", { name: "删除标签 规划" }));
    const confirmDialog = within(await screen.findByRole("dialog"));
    expect(
      confirmDialog.getByText(/移除后将同步从已关联底座模型中解绑/),
    ).toBeDefined();
    fireEvent.click(confirmDialog.getByRole("button", { name: "确认删除" }));

    await waitFor(() => {
      expect(deleteTagSpy).toHaveBeenCalledWith("tag_plan");
    });
  });
});
