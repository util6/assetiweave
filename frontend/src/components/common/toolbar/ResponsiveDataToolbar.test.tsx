/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { Filter, Plus, RefreshCw, Settings } from "lucide-react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "../../ui/tooltip";
import {
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
} from "../DataToolbar";
import { ResponsiveDataToolbar } from "./ResponsiveDataToolbar";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function ControlledToolbar({
  width,
  onAction = vi.fn(),
  onSearchChange = vi.fn(),
  initialQuery = "",
  initialSelectedKinds = [] as string[],
}: {
  width: number | null;
  onAction?: (id: string) => void;
  onSearchChange?: (q: string) => void;
  initialQuery?: string;
  initialSelectedKinds?: string[];
}) {
  const [query, setQuery] = useState(initialQuery);
  const [selectedKinds, setSelectedKinds] =
    useState<string[]>(initialSelectedKinds);
  const [sort, setSort] = useState("name");
  const [dir, setDir] = useState<"asc" | "desc">("desc");

  return (
    <TooltipProvider delayDuration={0}>
      <ResponsiveDataToolbar
        actions={[
          {
            id: "create",
            icon: <Plus size={16} />,
            label: "新建资产",
            onClick: () => onAction("create"),
            primary: true,
            text: "新建资产",
            canCollapseLabel: false,
            canOverflow: false,
          },
          {
            id: "secondary",
            groupIndex: 0,
            icon: <RefreshCw size={16} />,
            label: "拉取更新",
            onClick: () => onAction("secondary"),
            text: "拉取更新",
            canCollapseLabel: true,
            canOverflow: true,
            collapsePriority: 62,
            overflowPriority: 52,
          },
          {
            id: "settings",
            groupIndex: 1,
            icon: <Settings size={16} />,
            label: "设置",
            onClick: () => onAction("settings"),
            canOverflow: true,
            overflowPriority: 44,
          },
        ]}
        ariaLabel="测试响应式工具栏"
        containerWidthOverride={width}
        controls={[
          {
            id: "kind",
            activeCount: selectedKinds.length,
            estimatedWidth: 132,
            overflowPriority: 10,
            render: () => (
              <ToolbarMultiSelectDropdown
                allLabel="全部类型"
                ariaLabel="类型筛选"
                clearLabel="清空筛选"
                emptyLabel="暂无"
                icon={<Filter size={14} />}
                label="类型筛选"
                onClear={() => setSelectedKinds([])}
                onToggleValue={(value) =>
                  setSelectedKinds((prev) =>
                    prev.includes(value)
                      ? prev.filter((item) => item !== value)
                      : [...prev, value],
                  )
                }
                options={[{ label: "Skill", value: "skill" }]}
                selectedValues={selectedKinds}
              />
            ),
          },
          {
            id: "sort",
            estimatedWidth: 120,
            overflowGroup: "sort",
            overflowPriority: 30,
            render: () => (
              <ToolbarSingleSelectDropdown
                ariaLabel="排序"
                onChange={setSort}
                options={[
                  { label: "按名称", value: "name" },
                  { label: "按时间", value: "updated" },
                ]}
                value={sort}
              />
            ),
          },
          {
            id: "sort-direction",
            estimatedWidth: 36,
            overflowGroup: "sort",
            overflowPriority: 30,
            render: () => (
              <ToolbarSortDirectionButton
                direction={dir}
                label="切换排序方向"
                onClick={() => setDir((d) => (d === "desc" ? "asc" : "desc"))}
                title="切换方向"
              />
            ),
          },
        ]}
        search={{
          commitDelayMs: 200,
          onChange: (next) => {
            setQuery(next);
            onSearchChange(next);
          },
          placeholder: "搜索资产...",
          submitLabel: "提交搜索",
          value: query,
        }}
      />
    </TooltipProvider>
  );
}

describe("ResponsiveDataToolbar", () => {
  it("never renders horizontal scroll masks or overflow-x-auto", () => {
    const { container } = render(<ControlledToolbar width={744} />);
    const root = container.querySelector("[data-toolbar-root]");
    const leading = container.querySelector("[data-toolbar-leading]");
    expect(root?.getAttribute("data-toolbar-responsive")).toBe("true");
    expect(leading?.className).not.toContain("overflow-x-auto");
    expect(leading?.className).not.toContain("toolbar-overflow-viewport");
  });

  it("opens anchored popover for button-mode search, supports debounced commit, Enter, clear and Escape", async () => {
    vi.useFakeTimers();
    const onSearchChange = vi.fn();
    render(<ControlledToolbar onSearchChange={onSearchChange} width={600} />);

    const trigger = screen.getByRole("button", { name: "搜索资产..." });
    expect(trigger.getAttribute("data-toolbar-search-mode")).toBe("button");
    expect(screen.queryByRole("dialog")).toBeNull();

    fireEvent.click(trigger);
    const dialog = screen.getByRole("dialog", { name: "搜索资产..." });
    expect(dialog.getAttribute("data-toolbar-search-popover")).toBe("");
    const input = screen.getByPlaceholderText(
      "搜索资产...",
    ) as HTMLInputElement;

    fireEvent.change(input, { target: { value: "alpha" } });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(onSearchChange).toHaveBeenCalledWith("alpha");

    // Enter commits immediately and closes the popover.
    onSearchChange.mockClear();
    fireEvent.change(input, { target: { value: "beta" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSearchChange).toHaveBeenCalledWith("beta");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(
      trigger.querySelector("[data-toolbar-search-active-dot]"),
    ).not.toBeNull();

    // Clear resets and commits empty string.
    onSearchChange.mockClear();
    fireEvent.click(trigger);
    fireEvent.click(screen.getAllByRole("button", { name: "清空" })[0]!);
    expect(onSearchChange).toHaveBeenCalledWith("");

    // Escape closes the popover without committing.
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("commits pending draft when clicking outside the button-mode search popover", () => {
    vi.useFakeTimers();
    const onSearchChange = vi.fn();
    render(<ControlledToolbar onSearchChange={onSearchChange} width={600} />);

    fireEvent.click(screen.getByRole("button", { name: "搜索资产..." }));
    const input = screen.getByPlaceholderText("搜索资产...");
    fireEvent.change(input, { target: { value: "pending-term" } });
    expect(onSearchChange).not.toHaveBeenCalled();

    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onSearchChange).toHaveBeenCalledWith("pending-term");
  });

  it("opens overflow menu with actions and controls, keeps menu open when opening nested dropdown, and flags active filters", async () => {
    const onAction = vi.fn();
    render(
      <ControlledToolbar
        initialSelectedKinds={["skill"]}
        onAction={onAction}
        width={300}
      />,
    );

    const overflowTrigger = document.querySelector(
      '[data-toolbar-control="overflow-trigger"]',
    ) as HTMLButtonElement;
    expect(overflowTrigger).toBeTruthy();
    expect(overflowTrigger.getAttribute("data-active-filter-count")).toBe("1");
    expect(
      overflowTrigger.querySelector("[data-toolbar-overflow-active-dot]"),
    ).not.toBeNull();

    fireEvent.click(overflowTrigger);
    expect(
      document.querySelector("[data-toolbar-overflow-popover]"),
    ).toBeTruthy();

    // Opening a nested Radix dropdown inside the overflow menu must NOT close the outer popover.
    const filterTrigger = screen.getByRole("button", { name: "类型筛选" });
    fireEvent.pointerDown(filterTrigger, { button: 0, ctrlKey: false });
    const menuContent = await screen.findByText("清空筛选");
    expect(menuContent).toBeTruthy();
    expect(
      document.querySelector("[data-toolbar-overflow-popover]"),
    ).toBeTruthy();

    // Clicking an item inside the dropdown closes the dropdown on Escape first, leaving the overflow menu open.
    fireEvent.keyDown(document, { key: "Escape" });
    expect(
      document.querySelector("[data-toolbar-overflow-popover]"),
    ).toBeTruthy();

    // Clicking an overflow action invokes callback and closes overflow popover.
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    expect(onAction).toHaveBeenCalledWith("settings");
    expect(
      document.querySelector("[data-toolbar-overflow-popover]"),
    ).toBeNull();
  });

  it("collapses non-primary action label to icon before overflowing controls", () => {
    render(<ControlledToolbar width={600} />);
    const secondary = screen.getByRole("button", { name: "拉取更新" });
    expect(secondary.getAttribute("data-toolbar-collapsed")).toBe("true");
    expect(secondary.textContent).toBe("");
    expect(
      screen.getByRole("button", { name: "新建资产" }).textContent,
    ).toContain("新建资产");
  });

  it("orders right actions as direct -> dialog -> overflow -> primary", () => {
    const { container } = render(
      <TooltipProvider delayDuration={0}>
        <ResponsiveDataToolbar
          actions={[
            {
              id: "primary",
              icon: <Plus size={16} />,
              label: "新增",
              primary: true,
              role: "primary",
              text: "新增",
            },
            {
              id: "dialog",
              icon: <Settings size={16} />,
              label: "导入弹窗",
              role: "dialog",
              text: "导入弹窗",
            },
            {
              id: "direct",
              icon: <RefreshCw size={16} />,
              label: "刷新",
              role: "direct",
              text: "刷新",
            },
          ]}
          ariaLabel="顺序校验工具栏"
          containerWidthOverride={420}
          controls={[
            {
              id: "kind",
              estimatedWidth: 132,
              overflowPriority: 10,
              render: () => <button type="button">筛选</button>,
            },
          ]}
          search={{
            onChange: vi.fn(),
            placeholder: "搜索...",
            value: "",
          }}
        />
      </TooltipProvider>,
    );

    const actionsContainer = container.querySelector("[data-toolbar-actions]");
    const buttons = Array.from(
      actionsContainer?.querySelectorAll("button") ?? [],
    ).map((el) => el.getAttribute("aria-label"));
    expect(buttons[0]).toBe("刷新");
    expect(buttons[1]).toBe("导入弹窗");
    expect(buttons[buttons.length - 1]).toBe("新增");

    const overflowed = render(
      <TooltipProvider delayDuration={0}>
        <ResponsiveDataToolbar
          actions={[
            {
              id: "primary",
              icon: <Plus size={16} />,
              label: "新增",
              primary: true,
              role: "primary",
              text: "新增",
            },
            {
              id: "dialog",
              icon: <Settings size={16} />,
              label: "导入弹窗",
              role: "dialog",
              text: "导入弹窗",
            },
            {
              id: "direct",
              icon: <RefreshCw size={16} />,
              label: "刷新",
              role: "direct",
              text: "刷新",
            },
          ]}
          ariaLabel="溢出顺序校验工具栏"
          containerWidthOverride={300}
          controls={[
            {
              id: "kind",
              estimatedWidth: 132,
              overflowPriority: 50,
              render: () => <button type="button">筛选</button>,
            },
          ]}
          search={{
            onChange: vi.fn(),
            placeholder: "搜索...",
            value: "",
          }}
        />
      </TooltipProvider>,
    );
    const overflowActions = overflowed.container.querySelector(
      "[data-toolbar-actions]",
    );
    const overflowButtons = Array.from(
      overflowActions?.querySelectorAll("button") ?? [],
    ).map((el) => el.getAttribute("aria-label"));
    expect(overflowButtons).toEqual(["导入弹窗", "更多选项", "新增"]);
  });
});
