// @vitest-environment jsdom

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
import { TooltipProvider } from "@/components/ui/tooltip";
import type {
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
} from "@/types/usage";
import type { TaskView } from "@/types/taskCenter";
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
        reasoningPerMillion: 0,
        priceLocked: true,
        tagIds: ["tag-1", "tag-2", "tag-3", "tag-4", "tag-5"],
      },
      {
        baseModelId: "gpt-4o",
        provider: "openai",
        rawModels: ["gpt-4o-proxy"],
        currency: "CNY",
        inputPerMillion: 18.13,
        cacheReadPerMillion: 9.06,
        cacheWritePerMillion: 18.13,
        outputPerMillion: 72.5,
        reasoningPerMillion: 0,
        priceLocked: false,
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
        priceLocked: true,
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

function renderPanel(
  view: "bindings" | "pricing" | "tags",
  onOpenPanel = vi.fn(),
) {
  return render(
    <TooltipProvider>
      <ModelManagementSettingsPanel view={view} onOpenPanel={onOpenPanel} />
    </TooltipProvider>,
  );
}

describe("ModelManagementSettingsPanel", () => {
  let sampleCatalog: ModelPricingCatalog;

  beforeEach(() => {
    mockTaskCenterState.tasks = [];
    sampleCatalog = buildSampleCatalog(7);
    vi.spyOn(usageService, "getModelPricingCatalog").mockImplementation(
      async () => sampleCatalog,
    );
    vi.spyOn(usageService, "getModelPricingStatus").mockImplementation(
      async () => buildSampleStatus(sampleCatalog),
    );
    vi.spyOn(usageService, "getModelPricingSyncTask").mockResolvedValue(null);
  });

  afterEach(() => {
    mockTaskCenterState.tasks = [];
    cleanup();
    vi.restoreAllMocks();
  });

  it("renders raw model bindings cleanly without orphan bases and allows ignoring any non-ignored row", async () => {
    const ignoreSpy = vi
      .spyOn(usageService, "setModelPricingIgnored")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const rebindSpy = vi
      .spyOn(usageService, "rebindModelPricingAlias")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));

    renderPanel("bindings");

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

  it("renders deduplicated base pricing view, guidance banner, inline edit with rawModel='', and zero emojis", async () => {
    const saveSpy = vi
      .spyOn(usageService, "saveModelPriceEntry")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const unlockSpy = vi
      .spyOn(usageService, "setModelPricingLock")
      .mockResolvedValue(buildSampleStatus(sampleCatalog));
    const onOpenPanel = vi.fn();

    const { container } = renderPanel("pricing", onOpenPanel);

    expect(await screen.findByText("规范底座价格台账")).toBeTruthy();
    expect(screen.getByText("2 个原始模型")).toBeTruthy();
    expect(screen.getByText("独立底座")).toBeTruthy();
    expect(screen.getByText("自定义锁定")).toBeTruthy();
    expect(screen.getByText("免费锁定")).toBeTruthy();
    expect(container.textContent).not.toMatch(/🔒|🔓|【|】/);

    // Guidance banner jumps to models.bindings
    fireEvent.click(screen.getByRole("button", { name: "前往模型匹配" }));
    expect(onOpenPanel).toHaveBeenCalledWith("models.bindings");

    // Inline edit saves directly by matchedModelId with rawModel: ""
    const gptRow = screen
      .getByText("gpt-4o")
      .closest("tr") as HTMLTableRowElement;
    fireEvent.click(within(gptRow).getByRole("button", { name: "编辑" }));
    fireEvent.change(within(gptRow).getByLabelText("gpt-4o 输入单价"), {
      target: { value: "20.5" },
    });
    fireEvent.click(within(gptRow).getByRole("button", { name: "保存" }));
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          rawModel: "",
          matchedModelId: "gpt-4o",
          inputPerMillion: 20.5,
        }),
      );
    });

    // Unlock locked base (wait until save cycle finishes re-enabling row buttons)
    const neonRow = screen
      .getByText("gemini-4-neon")
      .closest("tr") as HTMLTableRowElement;
    const unlockBtn = within(neonRow).getByRole("button", { name: "解锁" });
    await waitFor(() => {
      expect((unlockBtn as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(unlockBtn);
    await waitFor(() => {
      expect(unlockSpy).toHaveBeenCalledWith("gemini-4-neon", false);
    });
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
      (
        dictDialog.getByPlaceholderText(
          "搜索标签名称...",
        ) as HTMLInputElement
      ).value,
    ).toBe("");
    expect(dictDialog.getByText("标签1")).toBeTruthy();

    // Reorder tag 2 up
    fireEvent.click(
      dictDialog.getByRole("button", { name: "上移标签 标签2" }),
    );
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
    expect(detailDialog.getByText("已绑定标签（按词典优先级排序）")).toBeTruthy();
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
        matchedModelId: idx === 0 ? null : `base-model-${String(idx + 1).padStart(2, "0")}`,
        matchSource: idx === 0 ? "unmatched" : idx === 1 ? "manual_rebind" : "auto_matched",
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
        priceLocked: idx === 1,
        tagIds: idx === 0 ? ["tag-1"] : [],
      })),
    };

    const { rerender } = renderPanel("bindings");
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
    rerender(
      <TooltipProvider>
        <ModelManagementSettingsPanel view="pricing" />
      </TooltipProvider>,
    );
    expect(await screen.findByText("共 17 个规范底座 · 第 1 / 2 页")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(screen.getByText("base-model-17")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /未定价/ }));
    expect(screen.getByText("base-model-01")).toBeTruthy();
    expect(screen.queryByText("base-model-02")).toBeNull();

    // Base tags view: filter + search + >15 pagination
    rerender(
      <TooltipProvider>
        <ModelManagementSettingsPanel view="tags" />
      </TooltipProvider>,
    );
    expect(await screen.findByText("共 17 个规范底座 · 第 1 / 2 页")).toBeTruthy();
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

    const { rerender } = renderPanel("pricing");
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

    rerender(
      <TooltipProvider>
        <ModelManagementSettingsPanel view="pricing" />
      </TooltipProvider>,
    );

    expect(
      await screen.findByText(
        /价格同步完成：渠道「bundled」，更新 42 款模型参考价.*远端超时/,
      ),
    ).toBeTruthy();
    await waitFor(() => {
      expect(catalogSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
    });
  });
});

function containerQueryBadgeCount(root: HTMLElement): number {
  return root.querySelectorAll("[data-model-tag-badge]").length;
}
