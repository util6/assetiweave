// @vitest-environment jsdom

import type { ComponentProps } from "react";
import {
  fireEvent,
  render,
  screen,
  cleanup,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UsageHeader } from "./UsageHeader";
import { UsageHeroCard } from "./UsageHeroCard";
import { UsageTrendChart } from "./UsageTrendChart";
import { UsageToolbar } from "./UsageToolbar";
import { DateRangePicker } from "./DateRangePicker";
import {
  UsageBreakdownTables,
  formatInstanceDisplayName,
  findMatchedAppShortcut,
} from "./UsageBreakdownTables";
import { formatChineseTokens } from "../../../types/usage";

type ToolbarProps = ComponentProps<typeof UsageToolbar>;

function buildToolbarProps(
  overrides: Partial<ToolbarProps> = {},
): ToolbarProps {
  return {
    timeRange: "last_7_days",
    onTimeRangeChange: vi.fn(),
    selectedInstance: "all",
    onInstanceChange: vi.fn(),
    sources: [],
    onRefresh: vi.fn(),
    refreshing: false,
    totalRequests: 0,
    modelCount: 0,
    lastRefreshedAt: null,
    ...overrides,
  };
}

describe("Usage Components", () => {
  afterEach(() => {
    cleanup();
  });
  const mockHero = {
    totalTokens: 3330000000,
    totalInputTokens: 3322000000,
    totalOutputTokens: 7900000,
    cacheReadTokens: 3218000000,
    cacheWriteTokens: 0,
    reasoningTokens: 120000,
    requestsCount: 22938,
    costsByCurrency: [{ currency: "CNY", amount: 555.69 }],
    apiCostsByCurrency: [{ currency: "CNY", amount: 888.88 }],
    costCoveredTokens: 3330000000,
    costCoverageRatio: 1.0,
    costCoveredRequests: 22938,
  };

  it("formats Chinese tokens properly", () => {
    expect(formatChineseTokens(3330000000)).toBe("33.30 亿");
    expect(formatChineseTokens(3322000000)).toBe("33.22 亿");
    expect(formatChineseTokens(7900000)).toBe("790.0 万");
    expect(formatChineseTokens(278000000)).toBe("2.78 亿");
    expect(formatChineseTokens(3751000)).toBe("375.1 万");
    expect(formatChineseTokens(52)).toBe("52");
    expect(formatChineseTokens(0)).toBe("0");
  });

  it("renders UsageHeader with title and back button", () => {
    const onBack = vi.fn();
    render(<UsageHeader onBack={onBack} />);
    expect(screen.getByText("会话用量")).toBeDefined();
    const backBtn = screen.getByRole("button", { name: "返回" });
    expect(backBtn).toBeDefined();
    fireEvent.click(backBtn);
    expect(onBack).toHaveBeenCalled();
  });

  it("renders UsageHeroCard with formatted token numbers and dual costs", () => {
    render(<UsageHeroCard hero={mockHero} />);
    expect(screen.getByText("33.30 亿")).toBeDefined();
    expect(screen.getByText("22,938")).toBeDefined();
    expect(screen.getByText("预估费用")).toBeDefined();
    expect(screen.getByText("¥555.69")).toBeDefined();
    expect(screen.getByText("API 费用")).toBeDefined();
    expect(screen.getByText("¥888.88")).toBeDefined();
    expect(screen.queryByText(/已节省/)).toBeNull();
    expect(screen.getByText("33.22 亿")).toBeDefined();
    expect(screen.getByText("32.18 亿")).toBeDefined();
    expect(screen.getByText("790.0 万")).toBeDefined();
  });

  it("renders UsageTrendChart with spline data and metric toggle", () => {
    const { rerender } = render(<UsageTrendChart data={[]} />);
    expect(screen.getByText("暂无每日用量趋势数据")).toBeDefined();

    rerender(
      <UsageTrendChart
        data={[
          {
            date: "2026-09-14",
            totalTokens: 3788000,
            requestsCount: 52,
            inputTokens: 3751000,
            outputTokens: 38000,
            cacheTokens: 2832000,
            costsByCurrency: [{ currency: "USD", amount: 0.65 }],
          },
        ]}
      />,
    );
    expect(screen.getByText("会话用量")).toBeDefined();
    expect(screen.getAllByText("378.8 万").length).toBeGreaterThan(0);

    // Switch metric to requests count
    const requestsToggle = screen.getByRole("button", { name: "请求数" });
    fireEvent.click(requestsToggle);
    expect(screen.getAllByText("52 次").length).toBeGreaterThan(0);
  });

  it("renders UsageToolbar filters and DTO-derived meta line", () => {
    const onRefresh = vi.fn();

    render(
      <UsageToolbar
        {...buildToolbarProps({
          onRefresh,
          totalRequests: 22938,
          modelCount: 3,
          lastRefreshedAt: new Date("2026-01-02T03:04:05"),
          sources: [
            {
              adapterId: "codex",
              sourceId: "src-1",
              sourceName: "默认实例",
              appName: "Codex",
              requestsCount: 100,
              totalTokens: 1000,
              inputTokens: 800,
              outputTokens: 200,
              cacheTokens: 500,
              costsByCurrency: [],
              status: "active",
            },
          ],
        })}
      />,
    );

    expect(screen.getByRole("button", { name: "相对范围" })).toBeDefined();
    expect(screen.getByText("选择日期范围")).toBeDefined();
    expect(screen.getByRole("button", { name: "实例" })).toBeDefined();
    expect(screen.getByRole("button", { name: "项目" })).toBeDefined();

    // 元信息行只讲 DTO 口径：区间请求数 + 模型数 + 最近刷新时间。
    const metaLine = screen.getByTestId("usage-meta-line");
    expect(metaLine.textContent).toContain("区间");
    expect(metaLine.textContent).toContain("22,938");
    expect(metaLine.textContent).toContain("次请求");
    expect(metaLine.textContent).toContain("3");
    expect(metaLine.textContent).toContain("个模型");
    expect(metaLine.textContent).toContain("最近刷新");

    // 扫描口径与固定诊断横幅已移除。
    expect(screen.queryByText(/已扫描/)).toBeNull();
    expect(screen.queryByText(/已入库/)).toBeNull();
    expect(screen.queryByText(/条事件/)).toBeNull();
    expect(screen.queryByText(/本地多源用量统计/)).toBeNull();
    expect(screen.queryByRole("button", { name: "增量扫描" })).toBeNull();
    expect(screen.queryByRole("button", { name: "全量重扫" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "刷新数据" }));
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("renders right-aligned sync action when onSync is provided", () => {
    const onSync = vi.fn();
    render(
      <UsageToolbar
        {...buildToolbarProps({
          onSync,
          syncing: false,
        })}
      />,
    );

    const syncBtn = screen.getByRole("button", { name: "同步对话" });
    expect(syncBtn.parentElement?.hasAttribute("data-toolbar-actions")).toBe(
      true,
    );
    expect(syncBtn.getAttribute("data-toolbar-action-role")).toBe("primary");
    fireEvent.click(syncBtn);
    expect(onSync).toHaveBeenCalledTimes(1);
  });

  it("disables sync button while syncing", () => {
    render(
      <UsageToolbar
        {...buildToolbarProps({
          onSync: vi.fn(),
          syncing: true,
        })}
      />,
    );

    const syncBtn = screen.getByRole("button", { name: "正在同步..." });
    expect(syncBtn.hasAttribute("disabled")).toBe(true);
  });

  it("disables the single refresh action while loading", () => {
    render(<UsageToolbar {...buildToolbarProps({ refreshing: true })} />);

    const refreshBtn = screen.getByRole("button", { name: "正在刷新..." });
    expect(refreshBtn).toBeDefined();
    expect(refreshBtn.hasAttribute("disabled")).toBe(true);
    expect(screen.queryByRole("button", { name: "增量扫描" })).toBeNull();
    expect(screen.queryByRole("button", { name: "全量重扫" })).toBeNull();
  });

  it("renders UsageBreakdownTables with side-by-side and full-width tables", () => {
    render(
      <UsageBreakdownTables
        models={[
          {
            model: "gpt-5.0-turbo",
            provider: "openai",
            requestsCount: 18450,
            totalTokens: 2741000000,
            inputTokens: 2741000000,
            outputTokens: 5667000,
            reasoningTokens: 80000,
            cacheTokens: 2665000000,
            cost: 450.2,
            currency: "USD",
            costBasis: "official",
          },
        ]}
        sources={[
          {
            adapterId: "codex",
            sourceId: "src-1",
            sourceName: "默认实例",
            appName: "Codex",
            requestsCount: 21500,
            totalTokens: 3101000000,
            inputTokens: 3101000000,
            outputTokens: 7780000,
            cacheTokens: 3100000000,
            costsByCurrency: [],
            status: "active",
          },
        ]}
        dates={[
          {
            date: "2026-09-14",
            requestsCount: 52,
            totalTokens: 3788000,
            inputTokens: 3751000,
            outputTokens: 38000,
            cacheTokens: 2832000,
            costsByCurrency: [],
          },
        ]}
      />,
    );

    expect(screen.getByText("按模型")).toBeDefined();
    expect(screen.getByText("按实例")).toBeDefined();
    expect(screen.getByText("按日期")).toBeDefined();
    expect(screen.getAllByText("gpt-5.0-turbo").length).toBeGreaterThanOrEqual(
      1,
    );
    expect(screen.getByText("默认实例")).toBeDefined();
    expect(screen.getByText("2026-09-14")).toBeDefined();
  });

  it("formats instance display name by removing local sessions suffix", () => {
    expect(formatInstanceDisplayName("Codex local sessions")).toBe("Codex");
    expect(formatInstanceDisplayName("Codex (local sessions)")).toBe("Codex");
    expect(formatInstanceDisplayName("Antigravity local session")).toBe(
      "Antigravity",
    );
    expect(formatInstanceDisplayName("Claude")).toBe("Claude");
  });

  it("resolves app shortcuts correctly from global settings catalog", () => {
    const mockShortcuts = [
      {
        profileId: "codex-profile",
        profileName: "Codex",
        appKind: "codex",
        accentColor: "#10b981",
        displayIcon: "app:codex",
      },
    ];

    const matched = findMatchedAppShortcut(
      {
        adapterId: "codex",
        sourceId: "codex-profile",
        sourceName: "Codex local sessions",
        appName: "Codex",
        requestsCount: 1,
        totalTokens: 1,
        inputTokens: 1,
        outputTokens: 1,
        cacheTokens: 1,
        costsByCurrency: [],
        status: "active",
      },
      mockShortcuts as any,
    );

    expect(matched?.accentColor).toBe("#10b981");
    expect(matched?.appKind).toBe("codex");
  });

  it("renders instance costs and paginates dates table when exceeding page size", () => {
    const mockDates = Array.from({ length: 15 }, (_, i) => ({
      date: `2026-09-${String(i + 1).padStart(2, "0")}`,
      requestsCount: 10 + i,
      totalTokens: 1000000 * (i + 1),
      inputTokens: 900000 * (i + 1),
      outputTokens: 100000 * (i + 1),
      cacheTokens: 500000 * (i + 1),
      costsByCurrency: [{ currency: "CNY", amount: 1.5 * (i + 1) }],
    }));

    render(
      <UsageBreakdownTables
        models={[]}
        sources={[
          {
            adapterId: "codex",
            sourceId: "src-1",
            sourceName: "Codex local sessions",
            appName: "Codex",
            requestsCount: 100,
            totalTokens: 2000000000,
            inputTokens: 1800000000,
            outputTokens: 200000000,
            cacheTokens: 1000000000,
            costsByCurrency: [{ currency: "CNY", amount: 217.46 }],
            status: "active",
          },
        ]}
        dates={mockDates}
      />,
    );

    // Strips "local sessions" and shows "Codex"
    expect(screen.getByText("Codex")).toBeDefined();
    // Shows estimated cost for the instance
    expect(screen.getByText("¥217.46")).toBeDefined();

    // Pagination: page 1 shows 2026-09-01 but not 2026-09-15
    expect(screen.getByText("2026-09-01")).toBeDefined();
    expect(screen.queryByText("2026-09-15")).toBeNull();
    expect(screen.getByText(/第 1 \/ 2 页/)).toBeDefined();

    // Click next page
    const nextBtn = screen.getByRole("button", { name: /下一页/ });
    fireEvent.click(nextBtn);

    // Now page 2 shows 2026-09-15 but not 2026-09-01
    expect(screen.getByText("2026-09-15")).toBeDefined();
    expect(screen.queryByText("2026-09-01")).toBeNull();
  });

  it("renders a single refresh control in the streamlined UsageToolbar", () => {
    const onRefresh = vi.fn();
    render(
      <UsageToolbar
        {...buildToolbarProps({
          onRefresh,
          totalRequests: 10,
          modelCount: 1,
        })}
      />,
    );

    expect(screen.queryByRole("button", { name: "刷新" })).toBeNull();
    expect(screen.queryByRole("button", { name: "开始扫描" })).toBeNull();
    expect(screen.queryByRole("button", { name: "增量扫描" })).toBeNull();
    expect(screen.queryByRole("button", { name: "全量重扫" })).toBeNull();

    const refreshBtn = screen.getByRole("button", { name: "刷新数据" });
    fireEvent.click(refreshBtn);
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("renders DateRangePicker, handles open, preset click, and clear", () => {
    const onChange = vi.fn();
    const { rerender } = render(
      <DateRangePicker startDate={null} endDate={null} onChange={onChange} />,
    );

    // Initial placeholder
    const trigger = screen.getByRole("button", { name: /选择日期范围/ });
    expect(trigger).toBeDefined();

    // Open calendar popover
    fireEvent.click(trigger);
    expect(screen.getByText("一")).toBeDefined();
    expect(screen.getByText("日")).toBeDefined();
    expect(screen.getByRole("button", { name: "今天" })).toBeDefined();
    expect(screen.getByRole("button", { name: "近7天" })).toBeDefined();
    expect(screen.getByRole("button", { name: "近30天" })).toBeDefined();

    // Click "今天" preset
    fireEvent.click(screen.getByRole("button", { name: "今天" }));
    expect(onChange).toHaveBeenCalledTimes(1);
    const [startArg, endArg] = onChange.mock.calls[0];
    expect(startArg).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(endArg).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(startArg).toBe(endArg);

    // Rerender with active range and test clear
    rerender(
      <DateRangePicker
        startDate="2026-03-01"
        endDate="2026-03-10"
        onChange={onChange}
      />,
    );
    expect(screen.getByText("2026-03-01 ~ 2026-03-10")).toBeDefined();
    const clearBtn = screen.getByTitle("清空范围");
    expect(clearBtn).toBeDefined();
    fireEvent.click(clearBtn);
    expect(onChange).toHaveBeenCalledWith(null, null);
  });

  it("renders UsageToolbar with DateRangePicker and handles bi-directional changes", () => {
    const onTimeRangeChange = vi.fn();
    const onDateRangeChange = vi.fn();

    render(
      <UsageToolbar
        {...buildToolbarProps({
          onTimeRangeChange,
          startDate: null,
          endDate: null,
          onDateRangeChange,
        })}
      />,
    );

    expect(screen.getByRole("button", { name: "相对范围" })).toBeDefined();
    const datePickerBtn = screen.getByRole("button", { name: /选择日期范围/ });
    expect(datePickerBtn).toBeDefined();

    // Open date picker and select preset
    fireEvent.click(datePickerBtn);
    fireEvent.click(screen.getByRole("button", { name: "近7天" }));

    expect(onDateRangeChange).toHaveBeenCalledTimes(1);
    expect(onTimeRangeChange).toHaveBeenCalledWith("custom");
  });

  it("resets timeRange to last_7_days when DateRangePicker is cleared", () => {
    const onTimeRangeChange = vi.fn();
    const onDateRangeChange = vi.fn();

    render(
      <UsageToolbar
        {...buildToolbarProps({
          timeRange: "custom",
          onTimeRangeChange,
          startDate: "2026-03-01",
          endDate: "2026-03-10",
          onDateRangeChange,
        })}
      />,
    );

    fireEvent.click(screen.getByTitle("清空范围"));
    expect(onDateRangeChange).toHaveBeenCalledWith(null, null);
    expect(onTimeRangeChange).toHaveBeenCalledWith("last_7_days");
  });

  it("renders By Project table and handles project selection click", () => {
    const onSelectProject = vi.fn();
    const mockProjects = [
      {
        projectPath: "~/code-space/assetiweave",
        displayName: "assetiweave",
        isUnassigned: false,
        requestsCount: 150,
        totalTokens: 2500000,
        inputTokens: 2000000,
        outputTokens: 500000,
        cacheTokens: 1000000,
        costsByCurrency: [{ currency: "CNY", amount: 12.34 }],
      },
      {
        projectPath: "__unassigned__",
        displayName: "未分配项目",
        isUnassigned: true,
        requestsCount: 20,
        totalTokens: 300000,
        inputTokens: 250000,
        outputTokens: 50000,
        cacheTokens: 100000,
        costsByCurrency: [{ currency: "CNY", amount: 1.5 }],
      },
    ];

    const { rerender } = render(
      <UsageBreakdownTables
        models={[]}
        sources={[]}
        projects={mockProjects}
        dates={[]}
        selectedProject="all"
        onSelectProject={onSelectProject}
      />,
    );

    expect(screen.getByText("按项目")).toBeDefined();
    expect(screen.getByText("共 2 个项目")).toBeDefined();
    expect(screen.getByText("assetiweave")).toBeDefined();
    expect(screen.getByText("未分配项目")).toBeDefined();
    expect(screen.getByText("250.0 万")).toBeDefined();
    expect(screen.getByText("¥12.34")).toBeDefined();

    // Click on project row
    const projectRow = screen.getByText("assetiweave").closest("tr");
    expect(projectRow).toBeDefined();
    fireEvent.click(projectRow!);
    expect(onSelectProject).toHaveBeenCalledWith("~/code-space/assetiweave");

    // Rerender with selected project
    rerender(
      <UsageBreakdownTables
        models={[]}
        sources={[]}
        projects={mockProjects}
        dates={[]}
        selectedProject="~/code-space/assetiweave"
        onSelectProject={onSelectProject}
      />,
    );

    expect(screen.getByText("已筛选")).toBeDefined();
    const clearBtn = screen.getByRole("button", { name: "清除项目过滤" });
    expect(clearBtn).toBeDefined();
    fireEvent.click(clearBtn);
    expect(onSelectProject).toHaveBeenCalledWith("all");
  });

  it("renders Project selector in UsageToolbar", () => {
    const onProjectChange = vi.fn();
    render(
      <UsageToolbar
        {...buildToolbarProps({
          selectedProject: "all",
          onProjectChange,
          totalRequests: 10,
          modelCount: 1,
          projects: [
            {
              projectPath: "~/code-space/assetiweave",
              displayName: "assetiweave",
              isUnassigned: false,
              requestsCount: 150,
              totalTokens: 2500000,
              inputTokens: 2000000,
              outputTokens: 500000,
              cacheTokens: 1000000,
              costsByCurrency: [{ currency: "CNY", amount: 12.34 }],
            },
          ],
        })}
      />,
    );

    expect(screen.getByRole("button", { name: "项目" })).toBeDefined();
  });

  it("renders By Model table full-width with rawModels column, +N expansion, and ¥0.00 free pricing", () => {
    render(
      <UsageBreakdownTables
        models={[
          {
            model: "gemini-3.8-flash",
            matchedModelId: "gemini-3.8-flash",
            rawModels: [
              "Flash -N",
              "Gemini 3.8 Flash (High)",
              "gemini-3.8-flash-free",
            ],
            provider: "google",
            requestsCount: 3800,
            totalTokens: 561000000,
            inputTokens: 561000000,
            outputTokens: 2135000,
            reasoningTokens: 40000,
            cacheTokens: 535000000,
            cost: 12.34,
            apiCost: 12.34,
            currency: "CNY",
            costBasis: "catalog_estimated",
            apiCostBasis: "catalog_estimated",
            unitPricePerMillion: 0.54,
            apiUnitPricePerMillion: 0.54,
          },
          {
            model: "qwen-2.5-free",
            matchedModelId: "qwen-2.5-free",
            rawModels: ["qwen-2.5-free"],
            provider: "qwen",
            requestsCount: 100,
            totalTokens: 1000000,
            inputTokens: 800000,
            outputTokens: 200000,
            reasoningTokens: 0,
            cacheTokens: 0,
            cost: 0,
            apiCost: 28.39,
            currency: "CNY",
            costBasis: "catalog_estimated",
            apiCostBasis: "catalog_estimated",
            unitPricePerMillion: 0,
            apiUnitPricePerMillion: 1.0,
          },
          {
            model: "unknown-model",
            matchedModelId: null,
            rawModels: ["unknown-model"],
            provider: "custom",
            requestsCount: 5,
            totalTokens: 1000,
            inputTokens: 800,
            outputTokens: 200,
            reasoningTokens: 0,
            cacheTokens: 0,
            cost: null,
            apiCost: null,
            currency: "CNY",
            costBasis: "none",
            apiCostBasis: "none",
            unitPricePerMillion: 0,
            apiUnitPricePerMillion: null,
          },
          {
            model: "未记录模型",
            matchedModelId: null,
            rawModels: [],
            provider: "custom",
            requestsCount: 2,
            totalTokens: 500,
            inputTokens: 400,
            outputTokens: 100,
            reasoningTokens: 0,
            cacheTokens: 0,
            cost: null,
            apiCost: null,
            currency: "CNY",
            costBasis: "none",
            apiCostBasis: "none",
            unitPricePerMillion: null,
            apiUnitPricePerMillion: null,
          },
        ]}
        sources={[
          {
            adapterId: "codex",
            sourceId: "src-codex",
            sourceName: "默认实例",
            appName: "Codex",
            requestsCount: 100,
            totalTokens: 1000000,
            inputTokens: 800000,
            outputTokens: 200000,
            cacheTokens: 0,
            costsByCurrency: [{ currency: "CNY", amount: 12.34 }],
            apiCostsByCurrency: [{ currency: "CNY", amount: 40.73 }],
            status: "active",
          },
        ]}
        projects={[
          {
            projectPath: "~/code-space/assetiweave",
            displayName: "assetiweave",
            isUnassigned: false,
            requestsCount: 100,
            totalTokens: 1000000,
            inputTokens: 800000,
            outputTokens: 200000,
            cacheTokens: 0,
            costsByCurrency: [{ currency: "CNY", amount: 12.34 }],
            apiCostsByCurrency: [{ currency: "CNY", amount: 40.73 }],
          },
        ]}
        dates={[
          {
            date: "2026-09-14",
            requestsCount: 100,
            totalTokens: 1000000,
            inputTokens: 800000,
            outputTokens: 200000,
            cacheTokens: 0,
            costsByCurrency: [{ currency: "CNY", amount: 12.34 }],
            apiCostsByCurrency: [{ currency: "CNY", amount: 40.73 }],
          },
        ]}
      />,
    );

    // 按模型表使用「自定义单价 / API 单价 / 自定义费用 / API 费用」；汇总表使用「预估费用 / API 费用」
    expect(screen.getByText("自定义单价")).toBeDefined();
    expect(screen.getByText("API 单价")).toBeDefined();
    expect(screen.getByText("自定义费用")).toBeDefined();
    expect(screen.getAllByText("预估费用")).toHaveLength(3);
    expect(screen.getAllByText("API 费用")).toHaveLength(4);
    expect(screen.getByText("未记录模型")).toBeDefined();
    expect(screen.getByText("¥1.00/M")).toBeDefined();
    expect(screen.getByText("¥28.39")).toBeDefined();
    expect(screen.getAllByText("¥40.73")).toHaveLength(3);

    // Full-width card (no lg:grid-cols-2 half-width wrapper)
    const modelHeading = screen.getByText("按模型");
    const modelCard = modelHeading.closest("div.rounded-2xl");
    expect(modelCard).not.toBeNull();
    expect(modelCard?.parentElement?.className).not.toContain("lg:grid-cols-2");

    // Column header and primary raw model
    expect(screen.getByText("原始模型")).toBeDefined();
    expect(screen.getByText("gemini-3.8-flash")).toBeDefined();
    expect(screen.getByText("Flash -N")).toBeDefined();

    // +2 capsule badge with title hover and click toggle
    const plusBadge = screen.getByRole("button", { name: /\+2/ });
    expect(plusBadge.getAttribute("title")).toContain(
      "Gemini 3.8 Flash (High)",
    );
    expect(plusBadge.getAttribute("title")).toContain("gemini-3.8-flash-free");
    expect(screen.queryByText("Gemini 3.8 Flash (High)")).toBeNull();

    fireEvent.click(plusBadge);
    expect(screen.getByText("Gemini 3.8 Flash (High)")).toBeDefined();
    expect(screen.getByText("gemini-3.8-flash-free")).toBeDefined();

    fireEvent.click(plusBadge);
    expect(screen.queryByText("Gemini 3.8 Flash (High)")).toBeNull();

    // ¥0.00/M and ¥0.00 for locked free (costBasis !== "none")
    expect(screen.getByText("¥0.00/M")).toBeDefined();
    expect(screen.getByText("¥0.00")).toBeDefined();

    // '-' for costBasis === "none" and apiCostBasis === "none" (参考单价, API 单价, 预估费用, API 理论价)
    expect(screen.getAllByText("-").length).toBeGreaterThanOrEqual(4);
  });

  it("merges unpriced same-base raw models into one row keyed by the canonical base", () => {
    render(
      <UsageBreakdownTables
        models={[
          {
            model: "gemini-4-neon",
            matchedModelId: "gemini-4-neon",
            rawModels: [
              "Gemini 4 Neon (High)",
              "gemini-4-neon-high",
              "gemini-4-neon-preview",
              "Gemini 4 Neon Preview (Low)",
            ],
            provider: "google",
            requestsCount: 40,
            totalTokens: 4000,
            inputTokens: 3000,
            outputTokens: 1000,
            reasoningTokens: 0,
            cacheTokens: 0,
            cost: null,
            currency: "CNY",
            costBasis: "none",
            unitPricePerMillion: null,
          },
        ]}
        sources={[]}
        dates={[]}
      />,
    );

    const table = screen.getByRole("region", { name: "按模型用量明细" });
    const scoped = within(table);

    // 底座名 + 主原始名（请求数最高者）
    expect(scoped.getByText("gemini-4-neon")).toBeDefined();
    expect(scoped.getByText("Gemini 4 Neon (High)")).toBeDefined();

    // 其余 3 条折叠进「+3」胶囊
    const plusBadge = scoped.getByRole("button", { name: /\+3/ });
    expect(scoped.queryByText("gemini-4-neon-preview")).toBeNull();

    fireEvent.click(plusBadge);
    expect(scoped.getByText("gemini-4-neon-high")).toBeDefined();
    expect(scoped.getByText("gemini-4-neon-preview")).toBeDefined();
    expect(scoped.getByText("Gemini 4 Neon Preview (Low)")).toBeDefined();

    // 未定价：单价与费用显示 '-'，绝不显示 ¥0.00
    expect(scoped.queryByText("¥0.00")).toBeNull();
    expect(scoped.getAllByText("-").length).toBeGreaterThanOrEqual(2);
  });

  it("renders claude-code and web sources with brand SVG/colors and safe unknown placeholder", () => {
    const { container } = render(
      <UsageBreakdownTables
        models={[]}
        sources={[
          {
            adapterId: "claude-code",
            sourceId: "src-claude",
            sourceName: "Claude Code local sessions",
            appName: "Claude Code",
            requestsCount: 10,
            totalTokens: 1000,
            inputTokens: 800,
            outputTokens: 200,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
          {
            adapterId: "chatgpt-web",
            appKind: "chatgpt",
            sourceId: "src-chatgpt",
            sourceName: "ChatGPT Web",
            appName: "ChatGPT",
            requestsCount: 5,
            totalTokens: 500,
            inputTokens: 400,
            outputTokens: 100,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
          {
            adapterId: "gemini-web",
            appKind: "gemini",
            sourceId: "src-gemini",
            sourceName: "Gemini Web",
            appName: "Gemini",
            requestsCount: 4,
            totalTokens: 400,
            inputTokens: 300,
            outputTokens: 100,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
          {
            adapterId: "qwen-web",
            appKind: "qwen",
            sourceId: "src-qwen",
            sourceName: "Qwen Web",
            appName: "Qwen",
            requestsCount: 3,
            totalTokens: 300,
            inputTokens: 200,
            outputTokens: 100,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
          {
            adapterId: "mystery-agent",
            sourceId: "src-mystery",
            sourceName: "Mystery Long Agent Name",
            appName: "Mystery Long Agent Name",
            requestsCount: 1,
            totalTokens: 100,
            inputTokens: 50,
            outputTokens: 50,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
        ]}
        dates={[]}
      />,
    );

    const html = container.innerHTML;
    // Claude Code without AppShortcut still renders Claude SVG + #d97757, never cutoff "Cla".
    expect(html).toContain("M4.709 15.955");
    expect(html).toContain("rgb(217, 119, 87)");
    expect(html).not.toContain(">Cla<");
    // Web brands render their registry SVG + brand colors.
    expect(html).toContain("M22.2819 9.8211");
    expect(html).toContain("rgb(16, 163, 127)");
    expect(html).toContain("M20.616 10.835");
    expect(html).toContain("rgb(142, 117, 178)");
    expect(html).toContain("M19.713 2.825");
    expect(html).toContain("rgb(97, 92, 237)");
    // Unknown source uses safe short placeholder, never full name inside badge.
    const mysteryRow = screen
      .getByText("Mystery Long Agent Name")
      .closest("tr");
    const mysteryBadge = mysteryRow?.querySelector('span[aria-hidden="true"]');
    expect(mysteryBadge?.textContent).toBe("My");

    // User AppShortcut custom SVG & accent color override built-in claude icon.
    cleanup();
    const { container: customContainer } = render(
      <UsageBreakdownTables
        appShortcuts={[
          {
            profileId: "claude",
            profileName: "Claude",
            appKind: "claude",
            accentColor: "#112233",
            displayIcon: "app:claude",
            enabled: true,
            iconSvg: {
              viewBox: "0 0 24 24",
              paths: [{ d: "M1 1h22v22H1z" }],
            },
          },
        ]}
        models={[]}
        sources={[
          {
            adapterId: "claude-code",
            appKind: "claude",
            sourceId: "src-claude",
            sourceName: "Claude Code local sessions",
            appName: "Claude Code",
            requestsCount: 10,
            totalTokens: 1000,
            inputTokens: 800,
            outputTokens: 200,
            cacheTokens: 0,
            costsByCurrency: [],
            status: "active",
          },
        ]}
        dates={[]}
      />,
    );
    expect(customContainer.innerHTML).toContain("M1 1h22v22H1z");
    expect(customContainer.innerHTML).toContain("rgb(17, 34, 51)");
  });
});
