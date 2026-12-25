// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as usageService from "@/services/usage";
import * as modelPricingSourceService from "@/services/modelPricingSource";
import { TooltipProvider } from "@/components/ui/tooltip";
import { NotificationBanner } from "@/components/notifications/NotificationBanner";
import { createAppI18nSync } from "@/i18n/createAppI18n";
import { I18nProvider } from "@/i18n/I18nProvider";
import { useNotificationStore } from "@/store/notifications/notificationStore";
import { appSettingsKey } from "@/store/settings/settingsQueries";
import { defaultSettings } from "@/store/settings/settingsSchema";
import type {
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
} from "@/types/usage";
import type { TaskView } from "@/types/taskCenter";
import { conversationKeys } from "@/app/query/conversationQueries";
import { usageKeys } from "@/app/query/usageQueries";
import { ModelManagementSettingsPanel } from "./ModelManagementSettingsPanel";

const mockTaskCenterState = vi.hoisted(() => ({
  tasks: [] as TaskView[],
}));

vi.mock("@/app/backgroundTasks/TaskCenterProvider", async (importOriginal) => {
  const actual =
    await importOriginal<
      typeof import("@/app/backgroundTasks/TaskCenterProvider")
    >();
  return {
    ...actual,
    useOptionalTaskCenter: () =>
      mockTaskCenterState.tasks.length > 0
        ? {
            tasks: mockTaskCenterState.tasks,
            activeTasks: [],
            terminalTasks: [],
            selectedTask: null,
            cancelTask: vi.fn(),
            retryTask: vi.fn(),
          }
        : null,
  };
});

function buildTags(count: number): ModelTagDefinition[] {
  const tones: ModelTagDefinition["colorTone"][] = [
    "primary",
    "create",
    "update",
    "conflict",
    "remove",
    "neutral",
  ];
  return Array.from({ length: count }, (_, idx) => ({
    id: `tag-${idx + 1}`,
    name: `标签${idx + 1}`,
    colorTone: tones[idx % tones.length],
  }));
}

function buildSampleCatalog(tagCount = 7): ModelPricingCatalog {
  const modelTags = buildTags(tagCount);
  return {
    catalogVersion: "litellm-2026-11-30",
    updatedAt: "2026-11-30T00:00:00Z",
    usdToCnyRate: 7.25,
    activeChannel: "litellm",
    localModels: [],
    modelTags,
    rawModels: [
      {
        provider: "custom",
        rawModel: "custom-new-model-x",
        matchedModelId: null,
        matchSource: "unmatched",
        isIgnored: false,
        isManualRebind: false,
      },
      {
        provider: "google",
        rawModel: "Gemini 4 Neon (High)",
        matchedModelId: "gemini-4-neon",
        matchSource: "auto_matched",
        isIgnored: false,
        isManualRebind: false,
      },
      {
        provider: "google",
        rawModel: "gemini-4-neon-thinking",
        matchedModelId: "gemini-4-neon",
        matchSource: "auto_matched",
        isIgnored: false,
        isManualRebind: false,
      },
      {
        provider: "openai",
        rawModel: "gpt-4o-proxy",
        matchedModelId: "gpt-4o",
        matchSource: "manual_rebind",
        isIgnored: false,
        isManualRebind: true,
      },
      {
        provider: "unknown",
        rawModel: "dirty-ignored-model",
        matchedModelId: null,
        matchSource: "ignored",
        isIgnored: true,
        isManualRebind: false,
      },
    ],
    baseModels: [
      {
        baseModelId: "gemini-4-neon",
        provider: "google",
        rawModels: ["Gemini 4 Neon (High)", "gemini-4-neon-thinking"],
        currency: "CNY",
        inputPerMillion: 0.54,
        cacheReadPerMillion: 0.14,
        cacheWritePerMillion: 0.54,
        outputPerMillion: 2.18,
        reasoningPerMillion: 2.18,
        hasCustomPrice: true,
        hasApiPrice: true,
        customCurrency: "CNY",
        customInputPerMillion: 0.54,
        customCacheReadPerMillion: 0.14,
        customCacheWritePerMillion: 0.54,
        customReasoningPerMillion: 2.18,
        customOutputPerMillion: 2.18,
        apiRawCurrency: "USD",
        apiRawInputPerMillion: 0.075,
        apiRawCacheReadPerMillion: 0.01875,
        apiRawCacheWritePerMillion: 0.075,
        apiRawReasoningPerMillion: 0.3,
        apiRawOutputPerMillion: 0.3,
        tagIds: ["tag-1", "tag-2", "tag-3", "tag-4", "tag-5"],
      },
      {
        baseModelId: "gpt-4o",
        provider: "openai",
        rawModels: ["gpt-4o-proxy"],
        currency: "CNY",
        inputPerMillion: 18.125,
        cacheReadPerMillion: 9.0625,
        cacheWritePerMillion: 18.125,
        outputPerMillion: 72.5,
        reasoningPerMillion: 72.5,
        hasCustomPrice: false,
        hasApiPrice: true,
        apiRawCurrency: "USD",
        apiRawInputPerMillion: 2.5,
        apiRawCacheReadPerMillion: 1.25,
        apiRawCacheWritePerMillion: 3.125,
        apiRawReasoningPerMillion: 10.0,
        apiRawOutputPerMillion: 10.0,
        tagIds: [],
      },
      {
        baseModelId: "orphan-locked-base",
        provider: "deepseek",
        rawModels: [],
        currency: "CNY",
        inputPerMillion: 0,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: 0,
        reasoningPerMillion: 0,
        hasCustomPrice: true,
        hasApiPrice: false,
        customCurrency: "CNY",
        customInputPerMillion: 0,
        customCacheReadPerMillion: 0,
        customCacheWritePerMillion: 0,
        customReasoningPerMillion: 0,
        customOutputPerMillion: 0,
        tagIds: ["tag-1"],
      },
    ],
  };
}

function buildSampleStatus(catalog: ModelPricingCatalog): ModelPricingStatus {
  return {
    localModelsCount: catalog.localModels.length,
    rawModelsCount: catalog.rawModels?.length ?? 0,
    baseModelsCount: catalog.baseModels?.length ?? 0,
    exchangeRate: catalog.usdToCnyRate,
    activeChannel: catalog.activeChannel,
    catalogVersion: catalog.catalogVersion,
    lastUpdatedAt: catalog.updatedAt,
  };
}

function createTestQueryClient() {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: Infinity,
      },
    },
  });
  client.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: defaultSettings,
  });
  return client;
}

function renderPanel(
  view: "bindings" | "pricing" | "tags",
  onUnmatchedCountChange = vi.fn(),
) {
  const queryClient = createTestQueryClient();
  const i18n = createAppI18nSync("zh");
  const buildTree = (currentView: "bindings" | "pricing" | "tags") => (
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <TooltipProvider>
          <div data-testid="panel-root">
            <ModelManagementSettingsPanel
              view={currentView}
              onUnmatchedCountChange={onUnmatchedCountChange}
            />
          </div>
          <NotificationBanner />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>
  );
  const result = render(buildTree(view));
  return {
    ...result,
    queryClient,
    onUnmatchedCountChange,
    rerenderPanel: (nextView: "bindings" | "pricing" | "tags") =>
      result.rerender(buildTree(nextView)),
  };
}

describe("ModelManagementSettingsPanel", () => {
  let sampleCatalog: ModelPricingCatalog;

  beforeEach(() => {
    useNotificationStore.getState().clear();
    mockTaskCenterState.tasks = [];
    sampleCatalog = buildSampleCatalog(7);
    vi.spyOn(usageService, "getModelPricingCatalog").mockImplementation(
      async () => sampleCatalog,
    );
    vi.spyOn(usageService, "getModelPricingStatus").mockImplementation(
      async () => buildSampleStatus(sampleCatalog),
    );
    vi.spyOn(
      modelPricingSourceService,
      "getModelPricingCatalogSource",
    ).mockResolvedValue({
      source: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
      origin: "default",
      defaultSource: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
    });
    vi.spyOn(usageService, "getModelPricingSyncTask").mockResolvedValue(null);
  });

  afterEach(() => {
    mockTaskCenterState.tasks = [];
    cleanup();
    useNotificationStore.getState().clear();
    vi.restoreAllMocks();
  });

  it("renders raw model bindings cleanly without orphan bases and allows ignoring any non-ignored row", async () => {
    const ignoreSpy = vi
      .spyOn(usageService, "setModelPricingIgnored")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const rebindSpy = vi
      .spyOn(usageService, "rebindModelPricingAlias")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));

    const { queryClient } = renderPanel("bindings");
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    expect(await screen.findByText("原始模型与底座匹配")).toBeTruthy();
    expect(screen.getByText("Gemini 4 Neon (High)")).toBeTruthy();
    // Orphan base must not appear in bindings view
    expect(screen.queryByText("orphan-locked-base")).toBeNull();
    // Match source stays pure ("自动匹配") even though gemini-4-neon is priceLocked
    expect(screen.getAllByText("自动匹配").length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText(/🔒|🔓/)).toBeNull();

    // Auto-matched row has "忽略" button
    const autoRow = screen
      .getByText("Gemini 4 Neon (High)")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(within(autoRow).getByRole("button", { name: "忽略" }));
    await waitFor(() => {
      expect(ignoreSpy).toHaveBeenCalledWith(
        "Gemini 4 Neon (High)",
        "google",
        true,
      );
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: conversationKeys.root(),
    });
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: usageKeys.root(),
    });
    expect(invalidateSpy).not.toHaveBeenCalledWith({
      queryKey: ["tenant"],
    });

    // Open rebind picker on unmatched row
    const unmatchedRow = screen
      .getByText("custom-new-model-x")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(within(unmatchedRow).getByRole("button", { name: "改绑" }));
    const dialog = within(screen.getByRole("dialog"));
    fireEvent.click(dialog.getByRole("button", { name: /gemini-4-neon/ }));
    await waitFor(() => {
      expect(rebindSpy).toHaveBeenCalledWith(
        "custom-new-model-x",
        "gemini-4-neon",
      );
    });
  });

  it("renders deduplicated base pricing view without unmatched banner, supports inline edit, API fill, currency toggle, clear custom, and uses zero emojis", async () => {
    const saveSpy = vi
      .spyOn(usageService, "saveModelPriceEntry")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const clearSpy = vi
      .spyOn(usageService, "clearModelCustomPrice")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const fillMissingSpy = vi
      .spyOn(usageService, "fillMissingCustomPricesFromApi")
      .mockResolvedValue({
        filledCount: 1,
        status: buildSampleStatus(sampleCatalog),
      });
    const onUnmatchedCountChange = vi.fn();

    const { container, rerenderPanel } = renderPanel(
      "pricing",
      onUnmatchedCountChange,
    );

    expect(await screen.findByText("规范底座价格台账")).toBeTruthy();
    expect(screen.getByText("2 个原始模型")).toBeTruthy();
    expect(screen.getByText("独立底座")).toBeTruthy();
    expect(screen.getByText("自定义价")).toBeTruthy();
    expect(screen.getByText("自定义免费")).toBeTruthy();
    expect(screen.getByText("API 参考价")).toBeTruthy();
    expect(container.textContent).not.toMatch(/🔒|🔓|【|】/);

    // No unmatched guidance banner in pricing or tags views; unmatched count is reported upward
    expect(screen.queryByRole("button", { name: "前往模型匹配" })).toBeNull();
    expect(screen.queryByText(/尚未匹配到底座/)).toBeNull();
    expect(onUnmatchedCountChange).toHaveBeenCalledWith(1);

    // Row "从 API 价填入" loads exact USD currency + all 5 original rates; saving untouched preserves them
    const gptRow = screen
      .getByText("gpt-4o")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(
      within(gptRow).getByRole("button", { name: "从 API 价填入" }),
    );
    expect(
      (
        within(gptRow).getByRole("button", { name: "USD" }) as HTMLButtonElement
      ).getAttribute("aria-pressed"),
    ).toBe("true");
    fireEvent.click(within(gptRow).getByRole("button", { name: "保存" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          rawModel: "",
          matchedModelId: "gpt-4o",
          currency: "USD",
          inputPerMillion: 2.5,
          cacheReadPerMillion: 1.25,
          cacheWritePerMillion: 3.125,
          reasoningPerMillion: 10.0,
          outputPerMillion: 10.0,
          hasCustomPrice: true,
        }),
      );
    });

    // Inline edit toggling currency re-derives all 5 same-currency rates
    saveSpy.mockClear();
    const editBtn = within(gptRow).getByRole("button", { name: "编辑" });
    await waitFor(() => {
      expect((editBtn as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(editBtn);
    fireEvent.click(within(gptRow).getByRole("button", { name: "CNY" }));
    fireEvent.change(within(gptRow).getByLabelText("gpt-4o 输入单价"), {
      target: { value: "20" },
    });
    fireEvent.change(within(gptRow).getByLabelText("gpt-4o 输出单价"), {
      target: { value: "40" },
    });
    fireEvent.click(within(gptRow).getByRole("button", { name: "保存" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          rawModel: "",
          matchedModelId: "gpt-4o",
          currency: "CNY",
          inputPerMillion: 20,
          // cache_write derived from API ratio 3.125 / 2.5 = 1.25 -> 20 * 1.25 = 25
          cacheWritePerMillion: 25,
          reasoningPerMillion: 40,
          outputPerMillion: 40,
        }),
      );
    });
    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(notificationRegion.textContent).toContain("gpt-4o");
    expect(
      screen.getByTestId("panel-root").querySelector('[role="status"]'),
    ).toBeNull();

    // Clear custom price
    const neonRow = screen
      .getByText("gemini-4-neon")
      .closest("tr") as HTMLTableRowElement;
    const clearBtn = within(neonRow).getByRole("button", {
      name: "清空自定义",
    });
    await waitFor(() => {
      expect((clearBtn as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(clearBtn);
    await waitFor(() => {
      expect(clearSpy).toHaveBeenCalledWith("gemini-4-neon");
    });
    expect(
      screen.getByRole("region", { name: "通知消息" }).textContent,
    ).toContain("gemini-4-neon");

    // Batch fill missing custom prices from API
    const fillMissingBtn = screen.getByRole("button", {
      name: "未自定义项从 API 价填入",
    });
    await waitFor(() => {
      expect((fillMissingBtn as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(fillMissingBtn);
    await waitFor(() => {
      expect(fillMissingSpy).toHaveBeenCalledTimes(1);
    });

    // Verify tags view also renders zero unmatched guidance banner
    rerenderPanel("tags");
    expect(await screen.findByText("模型标签管理")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "前往模型匹配" })).toBeNull();
    expect(screen.queryByText(/尚未匹配到底座/)).toBeNull();
  });

  it("caps tag manager bar at 5 and table cells at 3 with dictionary & base detail dialogs", async () => {
    const setTagsSpy = vi
      .spyOn(usageService, "setModelTags")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const reorderSpy = vi
      .spyOn(usageService, "reorderModelTags")
      .mockResolvedValue(sampleCatalog.modelTags ?? []);

    renderPanel("tags");

    expect(await screen.findByText("模型标签管理")).toBeTruthy();
    // Bar caps preview at 5 tags (rendered via ModelTagBadge) and shows +2 overflow trigger
    expect(containerQueryBadgeCount(document.body)).toBeGreaterThanOrEqual(5);
    expect(screen.getByText("+2 更多，查看全部")).toBeTruthy();
    expect(screen.queryByText("标签6")).toBeNull();

    // Open dictionary detail dialog, filter, close, and verify reopening resets searchQuery
    fireEvent.click(screen.getByRole("button", { name: "管理全部 (7)…" }));
    let dictDialog = within(screen.getByRole("dialog"));
    expect(dictDialog.getByText("全部模型标签与优先级排序")).toBeTruthy();
    expect(dictDialog.getByText("标签7")).toBeTruthy();

    fireEvent.change(dictDialog.getByPlaceholderText("搜索标签名称..."), {
      target: { value: "标签7" },
    });
    expect(dictDialog.queryByText("标签1")).toBeNull();

    fireEvent.click(dictDialog.getByRole("button", { name: "完成" }));
    fireEvent.click(screen.getByRole("button", { name: "管理全部 (7)…" }));
    dictDialog = within(screen.getByRole("dialog"));
    expect(
      (dictDialog.getByPlaceholderText("搜索标签名称...") as HTMLInputElement)
        .value,
    ).toBe("");
    expect(dictDialog.getByText("标签1")).toBeTruthy();

    // Reorder tag 2 up
    fireEvent.click(dictDialog.getByRole("button", { name: "上移标签 标签2" }));
    await waitFor(() => {
      expect(reorderSpy).toHaveBeenCalled();
    });
    fireEvent.click(dictDialog.getByRole("button", { name: "完成" }));

    // Table cell caps visible tags at 3 and displays +2 badge for gemini-4-neon (which has 5 tags)
    const neonRow = screen
      .getByText("gemini-4-neon")
      .closest("tr") as HTMLTableRowElement;
    expect(within(neonRow).getByText("+2")).toBeTruthy();

    // Open base tag detail dialog, search, close, and confirm reopen resets searchQuery
    fireEvent.click(
      within(neonRow).getByRole("button", { name: "设置 gemini-4-neon 标签" }),
    );
    let detailDialog = within(screen.getByRole("dialog"));
    expect(
      detailDialog.getByText("已绑定标签（按词典优先级排序）"),
    ).toBeTruthy();
    expect(detailDialog.getByText("标签7")).toBeTruthy();

    fireEvent.change(detailDialog.getByPlaceholderText("在全部标签中筛选..."), {
      target: { value: "标签6" },
    });
    expect(detailDialog.queryByText("标签7")).toBeNull();
    fireEvent.click(detailDialog.getByRole("button", { name: "完成" }));

    fireEvent.click(
      within(neonRow).getByRole("button", { name: "设置 gemini-4-neon 标签" }),
    );
    detailDialog = within(screen.getByRole("dialog"));
    expect(
      (
        detailDialog.getByPlaceholderText(
          "在全部标签中筛选...",
        ) as HTMLInputElement
      ).value,
    ).toBe("");

    // Toggle tag-6 on gemini-4-neon
    fireEvent.click(detailDialog.getByRole("button", { name: /标签6/ }));
    await waitFor(() => {
      expect(setTagsSpy).toHaveBeenCalledWith("gemini-4-neon", [
        "tag-1",
        "tag-2",
        "tag-3",
        "tag-4",
        "tag-5",
        "tag-6",
      ]);
    });
  });

  it("supports PillTabs filtering, keyword search, and >15 pagination across all three views", async () => {
    sampleCatalog = {
      ...buildSampleCatalog(2),
      rawModels: Array.from({ length: 17 }, (_, idx) => ({
        provider: idx === 16 ? "anthropic" : "openai",
        rawModel: `raw-model-${String(idx + 1).padStart(2, "0")}`,
        matchedModelId:
          idx === 0 ? null : `base-model-${String(idx + 1).padStart(2, "0")}`,
        matchSource:
          idx === 0
            ? "unmatched"
            : idx === 1
              ? "manual_rebind"
              : "auto_matched",
        isIgnored: false,
        isManualRebind: idx === 1,
      })),
      baseModels: Array.from({ length: 17 }, (_, idx) => ({
        baseModelId: `base-model-${String(idx + 1).padStart(2, "0")}`,
        provider: idx === 16 ? "anthropic" : "openai",
        rawModels: [`raw-model-${String(idx + 1).padStart(2, "0")}`],
        currency: "CNY",
        inputPerMillion: idx === 0 ? 0 : 2.5,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: idx === 0 ? 0 : 10,
        reasoningPerMillion: 0,
        hasCustomPrice: idx === 1,
        hasApiPrice: idx !== 0,
        tagIds: idx === 0 ? ["tag-1"] : [],
      })),
    };

    const { rerenderPanel } = renderPanel("bindings");
    expect(await screen.findByText("共 17 条记录 · 第 1 / 2 页")).toBeTruthy();
    expect(screen.getByText("raw-model-01")).toBeTruthy();
    expect(screen.queryByText("raw-model-16")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(screen.getByText("共 17 条记录 · 第 2 / 2 页")).toBeTruthy();
    expect(screen.getByText("raw-model-16")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /手动改绑/ }));
    expect(screen.getByText("raw-model-02")).toBeTruthy();
    expect(screen.queryByText("raw-model-01")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /全部/ }));
    fireEvent.change(
      screen.getByPlaceholderText("搜索原始模型、匹配底座或厂商..."),
      { target: { value: "raw-model-17" } },
    );
    expect(screen.getByText("raw-model-17")).toBeTruthy();
    expect(screen.queryByText("raw-model-01")).toBeNull();

    // Base pricing view: filter + search + >15 pagination
    rerenderPanel("pricing");
    expect(
      await screen.findByText("共 17 个规范底座 · 第 1 / 2 页"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(screen.getByText("base-model-17")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /未定价/ }));
    expect(screen.getByText("base-model-01")).toBeTruthy();
    expect(screen.queryByText("base-model-02")).toBeNull();

    // Base tags view: filter + search + >15 pagination
    rerenderPanel("tags");
    expect(
      await screen.findByText("共 17 个规范底座 · 第 1 / 2 页"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(screen.getByText("base-model-17")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /已打标/ }));
    expect(screen.getByText("base-model-01")).toBeTruthy();
    expect(screen.queryByText("base-model-02")).toBeNull();
  });

  it("tracks Task Center pricing sync progress and reloads catalog on degraded completion", async () => {
    const runningTask: TaskView = {
      id: "task-pricing-1",
      kind: "modelpricingsync",
      category: "conversation/pricing_sync",
      title: "在线同步模型价格",
      state: "running",
      stages: [
        {
          id: "fetch",
          name: "拉取远端参考价格",
          status: "succeeded",
          metrics: [],
          failures: [],
        },
        {
          id: "persist",
          name: "写入本地参考价",
          status: "running",
          metrics: [],
          failures: [],
        },
      ],
      metrics: [],
      failures: [],
      capabilities: { cancellable: true, retryable: false, clearable: true },
      revision: 1,
    };

    mockTaskCenterState.tasks = [runningTask];
    const catalogSpy = vi.spyOn(usageService, "getModelPricingCatalog");

    const { rerenderPanel } = renderPanel("pricing");
    expect(await screen.findByText("正在拉取最新单价...")).toBeTruthy();
    expect(screen.getByText("1/2 阶段 · 写入本地参考价")).toBeTruthy();

    mockTaskCenterState.tasks = [
      {
        ...runningTask,
        state: "succeeded",
        outcome: "success",
        result: {
          channelUsed: "bundled",
          modelsCount: 42,
          exchangeRate: 7.25,
          catalogVersion: "bundled",
          updatedAt: "2026-11-30T00:00:00Z",
          downgraded: true,
          warning: "远端超时，已回退内置目录",
        },
        revision: 2,
      },
    ];

    rerenderPanel("pricing");

    await waitFor(() => {
      expect(catalogSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
    });
    expect(screen.queryByText("正在拉取最新单价...")).toBeNull();
    // Terminal background task feedback belongs solely to TaskNotificationBubble (no local notice or duplicate top-right toast)
    expect(screen.queryByText(/价格同步完成/)).toBeNull();
    expect(useNotificationStore.getState().notifications).toHaveLength(0);
  });

  it("submits pricing sync silently and broadcasts only submission failures to NotificationBanner", async () => {
    const updateSpy = vi
      .spyOn(usageService, "updateModelPricingCatalog")
      .mockResolvedValueOnce({
        id: "task-sync-bg",
        state: "running",
      });

    renderPanel("pricing");
    const syncButton = await screen.findByRole("button", {
      name: "在线同步最新价格",
    });
    fireEvent.click(syncButton);

    await waitFor(() => expect(updateSpy).toHaveBeenCalledWith(true));
    expect(useNotificationStore.getState().notifications).toHaveLength(0);
    expect(screen.queryByText(/已提交/)).toBeNull();

    // Submission failure when idle broadcasts to NotificationBanner
    cleanup();
    useNotificationStore.getState().clear();
    updateSpy.mockRejectedValueOnce(new Error("pricing sync submit failed"));
    renderPanel("pricing");
    fireEvent.click(
      await screen.findByRole("button", { name: "在线同步最新价格" }),
    );

    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(region.textContent).toContain("pricing sync submit failed");
  });

  it("broadcasts exchange rate validation, success, and errors without inline PricingPanelNotice", async () => {
    const rateSpy = vi
      .spyOn(usageService, "setModelPricingExchangeRate")
      .mockResolvedValueOnce({
        ...buildSampleStatus(sampleCatalog),
        exchangeRate: 7.35,
      })
      .mockRejectedValueOnce(new Error("rate save failed"));

    renderPanel("pricing");
    const input = await screen.findByLabelText("美元对人民币参考汇率");
    const saveBtn = screen.getByRole("button", { name: "保存汇率" });

    // Invalid rate
    fireEvent.change(input, { target: { value: "-2" } });
    fireEvent.click(saveBtn);
    expect(
      (await screen.findByRole("region", { name: "通知消息" })).textContent,
    ).toContain("请输入有效的正数汇率");
    expect(
      screen.getByTestId("panel-root").querySelector('[role="status"]'),
    ).toBeNull();
    expect(
      screen.getByTestId("panel-root").querySelector('[role="alert"]'),
    ).toBeNull();

    // Valid save
    fireEvent.change(input, { target: { value: "7.35" } });
    fireEvent.click(saveBtn);
    await waitFor(() => expect(rateSpy).toHaveBeenCalledWith(7.35));
    expect(
      screen.getByRole("region", { name: "通知消息" }).textContent,
    ).toContain("参考汇率已更新");
    expect(
      screen.getByTestId("panel-root").querySelector('[role="status"]'),
    ).toBeNull();

    // Rejection
    fireEvent.change(input, { target: { value: "7.45" } });
    fireEvent.click(saveBtn);
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("rate save failed"),
          ),
      ).toBe(true),
    );
    expect(
      screen.getByTestId("panel-root").querySelector('[role="alert"]'),
    ).toBeNull();
  });

  it("broadcasts errors from bindings, pricing, and tag dialogs to NotificationBanner and uses legal tokens in tag editor validation", async () => {
    vi.spyOn(usageService, "setModelPricingIgnored").mockRejectedValueOnce(
      new Error("ignore failed"),
    );
    vi.spyOn(usageService, "rebindModelPricingAlias").mockRejectedValueOnce(
      new Error("rebind failed"),
    );
    vi.spyOn(usageService, "saveModelPriceEntry").mockRejectedValueOnce(
      new Error("price save failed"),
    );
    vi.spyOn(usageService, "setModelTags").mockRejectedValueOnce(
      new Error("set tags failed"),
    );
    vi.spyOn(usageService, "reorderModelTags").mockRejectedValueOnce(
      new Error("reorder tags failed"),
    );
    vi.spyOn(usageService, "upsertModelTag").mockRejectedValueOnce(
      new Error("upsert tag failed"),
    );

    const { rerenderPanel } = renderPanel("bindings");
    expect(await screen.findByText("原始模型与底座匹配")).toBeTruthy();

    const autoRow = screen
      .getByText("Gemini 4 Neon (High)")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(within(autoRow).getByRole("button", { name: "忽略" }));
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) => n.tone === "error" && n.message?.includes("ignore failed"),
          ),
      ).toBe(true),
    );
    expect(
      screen.getByTestId("panel-root").querySelector('[role="alert"]'),
    ).toBeNull();

    // Rebind dialog error goes to NotificationBanner, not inline dialog alert
    const unmatchedRow = screen
      .getByText("custom-new-model-x")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(within(unmatchedRow).getByRole("button", { name: "改绑" }));
    const pickerDialog = screen.getByRole("dialog");
    fireEvent.click(
      within(pickerDialog).getByRole("button", { name: /gemini-4-neon/ }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) => n.tone === "error" && n.message?.includes("rebind failed"),
          ),
      ).toBe(true),
    );
    expect(within(pickerDialog).queryByRole("alert")).toBeNull();
    fireEvent.click(within(pickerDialog).getByRole("button", { name: "取消" }));

    // Pricing invalid + error
    rerenderPanel("pricing");
    const gptRow = (await screen.findByText("gpt-4o")).closest(
      "tr",
    ) as HTMLTableRowElement;
    fireEvent.click(within(gptRow).getByRole("button", { name: "编辑" }));
    fireEvent.change(within(gptRow).getByLabelText("gpt-4o 输入单价"), {
      target: { value: "22" },
    });
    fireEvent.click(within(gptRow).getByRole("button", { name: "保存" }));
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("price save failed"),
          ),
      ).toBe(true),
    );
    expect(
      screen.getByTestId("panel-root").querySelector('[role="alert"]'),
    ).toBeNull();

    // Tags view: dictionary reorder error + base detail toggle error + tag editor validation tokens
    rerenderPanel("tags");
    fireEvent.click(
      await screen.findByRole("button", { name: "管理全部 (7)…" }),
    );
    const dictDialog = screen.getByRole("dialog");
    fireEvent.click(
      within(dictDialog).getByRole("button", { name: "上移标签 标签2" }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("reorder tags failed"),
          ),
      ).toBe(true),
    );
    expect(within(dictDialog).queryByRole("alert")).toBeNull();
    fireEvent.click(within(dictDialog).getByRole("button", { name: "完成" }));

    const neonRow = screen
      .getByText("gemini-4-neon")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(
      within(neonRow).getByRole("button", { name: "设置 gemini-4-neon 标签" }),
    );
    const detailDialog = screen.getByRole("dialog");
    fireEvent.click(
      within(detailDialog).getByRole("button", { name: /标签6/ }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) => n.tone === "error" && n.message?.includes("set tags failed"),
          ),
      ).toBe(true),
    );
    expect(within(detailDialog).queryByRole("alert")).toBeNull();
    fireEvent.click(within(detailDialog).getByRole("button", { name: "完成" }));

    // Open New Tag editor from manager bar -> check validation color token & submit error
    fireEvent.click(screen.getByRole("button", { name: "新建标签" }));
    const editorDialog = screen.getByRole("dialog");
    const tagInput = within(editorDialog).getByLabelText("标签名称");
    fireEvent.change(tagInput, { target: { value: "x".repeat(33) } });
    fireEvent.keyDown(tagInput, { key: "Enter" });
    const validationAlert = within(editorDialog).getByRole("alert");
    expect(validationAlert.className).toContain("text-status-remove");
    expect(validationAlert.className).not.toContain("destructive");
    expect(within(editorDialog).getByText("33 / 32").className).toContain(
      "text-status-remove",
    );
    expect(within(editorDialog).getByText("33 / 32").className).not.toContain(
      "destructive",
    );

    fireEvent.change(tagInput, { target: { value: "新标签" } });
    fireEvent.click(
      within(editorDialog).getByRole("button", { name: "保存标签" }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("upsert tag failed"),
          ),
      ).toBe(true),
    );
    expect(within(editorDialog).queryByRole("alert")).toBeNull();
  });

  it("displays, saves, and resets the configurable pricing catalog source and respects env override", async () => {
    const customUrl = "https://models.dev/api.json";
    const setSourceSpy = vi
      .spyOn(modelPricingSourceService, "setModelPricingCatalogSource")
      .mockResolvedValue({
        source: customUrl,
        origin: "database",
        defaultSource: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
      });
    const resetSourceSpy = vi
      .spyOn(modelPricingSourceService, "resetModelPricingCatalogSource")
      .mockResolvedValue({
        source: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
        origin: "default",
        defaultSource: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
      });
    const syncSpy = vi
      .spyOn(usageService, "updateModelPricingCatalog")
      .mockResolvedValue({ id: "task-pricing-src", state: "succeeded" });

    renderPanel("pricing");

    const sourceInput = (await screen.findByLabelText(
      "模型价格目录源地址",
    )) as HTMLInputElement;
    expect(sourceInput.value).toBe(
      modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
    );
    expect(screen.getByText("默认")).toBeTruthy();

    const resetBtn = screen.getByRole("button", { name: "恢复默认" });
    expect((resetBtn as HTMLButtonElement).disabled).toBe(true);

    fireEvent.change(sourceInput, { target: { value: customUrl } });
    fireEvent.click(screen.getByRole("button", { name: "保存源地址" }));

    await waitFor(() => {
      expect(setSourceSpy).toHaveBeenCalledWith(customUrl);
      expect(syncSpy).toHaveBeenCalledWith(true);
    });
    expect(await screen.findByText("自定义配置")).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "恢复默认" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "恢复默认" }));
    await waitFor(() => {
      expect(resetSourceSpy).toHaveBeenCalledTimes(1);
    });

    cleanup();
    vi.spyOn(
      modelPricingSourceService,
      "getModelPricingCatalogSource",
    ).mockResolvedValue({
      source: "http://127.0.0.1:9999/prices.json",
      origin: "env",
      defaultSource: modelPricingSourceService.DEFAULT_MODEL_PRICING_SOURCE,
    });

    renderPanel("pricing");
    const envInput = (await screen.findByLabelText(
      "模型价格目录源地址",
    )) as HTMLInputElement;
    expect(envInput.disabled).toBe(true);
    expect(screen.getByText("环境变量")).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "保存源地址" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "恢复默认" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });
});

function containerQueryBadgeCount(root: HTMLElement): number {
  return root.querySelectorAll("[data-model-tag-badge]").length;
}
