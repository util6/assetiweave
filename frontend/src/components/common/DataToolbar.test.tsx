/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Download } from "lucide-react";
import { TooltipProvider } from "../ui/tooltip";
import {
  DataToolbar,
  DebouncedToolbarSearch,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarMultiSelectDropdown,
  ToolbarSearch,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
  ToolbarTextButton,
} from "./DataToolbar";
import { ToolbarButton } from "./ToolbarButton";

describe("DataToolbar", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("clips toolbar overflow instead of wrapping controls into another row", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={
          <>
            <button type="button">Export</button>
            <button type="button">Sync</button>
          </>
        }
        ariaLabel="Conversation toolbar"
        leading={
          <>
            <span>Search</span>
            <span>Questions 83</span>
            <span>Selected 0</span>
          </>
        }
      />,
    );

    expect(html).toContain("overflow-hidden");
    expect(html).toContain("data-toolbar-leading");
    expect(html).toContain("data-toolbar-actions");
    expect(html).toContain("overflow-x-auto");
    expect(html).toContain("flex-nowrap");
    expect(html).not.toContain("max-[820px]:grid-cols-1");
  });

  it("fills the available toolbar width instead of sizing to content", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={<button type="button">Sync</button>}
        ariaLabel="Conversation toolbar"
        leading={<span>Search</span>}
        sticky
        stickyBleed
      />,
    );

    expect(html).toContain("data-toolbar-root");
    expect(html).toContain("w-full");
    expect(html).toContain("sticky");
    expect(html).toContain("toolbar-bleed");
    expect(html).toContain("-mx-[var(--app-page-x)]");
  });

  it("keeps clustered toolbar controls on one clipped row", () => {
    const html = renderToStaticMarkup(
      <ToolbarCluster ariaLabel="Content visibility">
        <label>回答文字</label>
        <label>工具调用</label>
        <label>命令执行</label>
      </ToolbarCluster>,
    );

    expect(html).toContain("overflow-x-auto");
    expect(html).toContain("flex-nowrap");
    expect(html).toContain("[&amp;&gt;*]:whitespace-nowrap");
    expect(html).not.toContain("flex-wrap");
  });

  it("keeps toolbar control text horizontal when space is clipped", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={
          <>
            <ToolbarActionButton
              icon={<Download size={17} />}
              label="批量导出"
              text="批量导出"
            />
            <ToolbarTextButton icon={<Download size={17} />} label="设置" />
          </>
        }
        ariaLabel="Conversation toolbar"
        leading={
          <>
            <ToolbarSearch
              onChange={() => undefined}
              placeholder="搜索当前 Session 的问题..."
              value=""
            />
          </>
        }
      />,
    );

    expect(html).toContain("shrink-0");
    expect(html).toContain("whitespace-nowrap");
    expect(html).toContain('data-toolbar-control="action"');
    expect(html).toContain('data-toolbar-control="text"');
    expect(html).toContain('data-toolbar-control="search"');
    expect(html).toContain("rounded-2xl");
    expect(html).toContain("duration-200");
  });

  it("coalesces debounced toolbar search typing and supports immediate submit", async () => {
    vi.useFakeTimers();
    const onChange = vi.fn();

    render(
      <DebouncedToolbarSearch
        commitDelayMs={700}
        onChange={onChange}
        placeholder="Search assets..."
        submitLabel="Search assets"
        value=""
      />,
    );

    const searchInput = screen.getByPlaceholderText(
      "Search assets...",
    ) as HTMLInputElement;
    fireEvent.change(searchInput, { target: { value: "s" } });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(300);
    });
    fireEvent.change(searchInput, { target: { value: "sk" } });
    expect(
      screen.getByRole("button", { name: "Search assets" }).innerHTML,
    ).toContain("animate-spin");

    await act(async () => {
      await vi.advanceTimersByTimeAsync(699);
    });

    expect(onChange).not.toHaveBeenCalled();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });

    expect(onChange).toHaveBeenCalledWith("sk");
    expect(
      screen.getByRole("button", { name: "Search assets" }).innerHTML,
    ).not.toContain("animate-spin");
    onChange.mockClear();

    fireEvent.change(searchInput, { target: { value: "skill" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    expect(onChange).toHaveBeenCalledWith("skill");

    await act(async () => {
      await vi.advanceTimersByTimeAsync(700);
    });

    expect(onChange).toHaveBeenCalledTimes(1);
    onChange.mockClear();

    fireEvent.change(searchInput, { target: { value: "agent" } });
    fireEvent.click(screen.getByRole("button", { name: "Search assets" }));

    expect(onChange).toHaveBeenCalledWith("agent");
  });

  it("commits recognized short IDs without waiting for the debounce timer", () => {
    vi.useFakeTimers();
    const onChange = vi.fn();

    render(
      <DebouncedToolbarSearch
        commitDelayMs={700}
        commitImmediatelyWhen={(value) => /^[0-9a-f]{8}$/i.test(value.trim())}
        onChange={onChange}
        placeholder="Search conversations..."
        value=""
      />,
    );

    fireEvent.change(screen.getByPlaceholderText("Search conversations..."), {
      target: { value: "ABCDEF01" },
    });

    expect(onChange).toHaveBeenCalledWith("ABCDEF01");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("renders custom toolbar dropdown triggers instead of native select controls", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={<button type="button">Refresh</button>}
        ariaLabel="Asset toolbar"
        leading={
          <>
            <ToolbarMultiSelectDropdown
              allLabel="全部"
              ariaLabel="筛选"
              clearLabel="清空筛选"
              emptyLabel="暂无"
              label="筛选"
              onClear={() => undefined}
              onToggleValue={() => undefined}
              options={[{ label: "Skill", value: "skill" }]}
              selectedValues={["skill"]}
            />
            <ToolbarSingleSelectDropdown
              ariaLabel="排序"
              onChange={() => undefined}
              options={[{ label: "按创建时间", value: "created" }]}
              value="created"
            />
          </>
        }
      />,
    );

    expect(html).toContain('data-toolbar-control="dropdown"');
    expect(html).toContain("筛选(1)");
    expect(html).toContain("按创建时间");
    expect(html).not.toContain("<select");
  });

  it("renders an optional footer action that closes the menu when selected", async () => {
    const onManage = vi.fn();

    render(
      <ToolbarMultiSelectDropdown
        allLabel="全部标签"
        ariaLabel="模型标签筛选"
        clearLabel="清除筛选"
        emptyLabel="暂无可用标签"
        footerAction={{ label: "管理模型标签…", onSelect: onManage }}
        label="模型标签"
        onClear={() => undefined}
        onToggleValue={() => undefined}
        options={[{ label: "规划", value: "tag-plan" }]}
        selectedValues={[]}
      />,
    );

    const trigger = screen.getByRole("button", { name: "模型标签筛选" });
    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    const footer = await screen.findByRole("menuitem", {
      name: "管理模型标签…",
    });
    fireEvent.click(footer);

    expect(onManage).toHaveBeenCalledTimes(1);
    expect(
      screen.queryByRole("menuitem", { name: "管理模型标签…" }),
    ).toBeNull();
  });

  it("keeps filter, sort, and text action controls compact", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={
          <>
            <ToolbarActionButton
              icon={<Download size={17} />}
              label="批量导出"
              text="导出"
            />
            <ToolbarTextButton icon={<Download size={17} />} label="设置" />
          </>
        }
        ariaLabel="Asset toolbar"
        leading={
          <>
            <ToolbarSingleSelectDropdown
              ariaLabel="排序"
              onChange={() => undefined}
              options={[{ label: "按创建时间", value: "created" }]}
              value="created"
            />
            <ToolbarSortDirectionButton
              direction="desc"
              label="切换排序方向"
              onClick={() => undefined}
              title="当前：降序，点击切换为升序"
            />
          </>
        }
      />,
    );

    expect(html).toContain("max-w-[11.5rem]");
    expect(html).toContain("gap-1.5");
    expect(html).toContain("px-2.5");
    expect(html).toContain("min-w-[5.25rem]");
    expect(html).toContain("w-9");
  });

  it("keeps toolbar icons and labels centered on one row", () => {
    render(
      <>
        <ToolbarMultiSelectDropdown
          allLabel="全部 (93)"
          ariaLabel="筛选类型"
          clearLabel="清空筛选"
          emptyLabel="暂无"
          label="筛选"
          onClear={() => undefined}
          onToggleValue={() => undefined}
          options={[{ label: "Skill", value: "skill" }]}
          selectedValues={["skill"]}
        />
        <ToolbarSortDirectionButton
          direction="desc"
          label="切换排序方向"
          onClick={() => undefined}
          title="当前：降序"
        />
        <ToolbarActionButton
          icon={<Download size={17} />}
          label="导出"
          primary
          text="导出"
        />
        <ToolbarTextButton icon={<Download size={17} />} label="设置" />
        <ToolbarButton icon={<Download size={17} />} label="下载" />
      </>,
    );

    for (const button of [
      screen.getByRole("button", { name: "筛选类型" }),
      screen.getByRole("button", { name: "切换排序方向" }),
      screen.getByRole("button", { name: "导出" }),
      screen.getByRole("button", { name: "设置" }),
      screen.getByRole("button", { name: "下载" }),
    ]) {
      expect(button.className).toContain("inline-flex");
      expect(button.className).toContain("items-center");
      expect(button.className).toContain("justify-center");
      expect(button.className).toContain("whitespace-nowrap");
    }

    expect(screen.getByRole("button", { name: "导出" }).className).toContain(
      "gap-1.5",
    );
  });

  it("shows tooltips on overflowing dropdown button and menu option labels", () => {
    vi.useFakeTimers();
    const longOption = "按最近一次完整会话更新时间降序排列（非常长的选项名称）";

    render(
      <TooltipProvider>
        <ToolbarSingleSelectDropdown
          ariaLabel="排序方式"
          onChange={() => undefined}
          options={[{ label: longOption, value: "updated" }]}
          value="updated"
        />
      </TooltipProvider>,
    );

    const triggerLabel = screen.getByText(longOption);
    Object.defineProperty(triggerLabel, "clientWidth", {
      configurable: true,
      get: () => 100,
    });
    Object.defineProperty(triggerLabel, "scrollWidth", {
      configurable: true,
      get: () => 280,
    });
    Object.defineProperty(triggerLabel, "clientHeight", {
      configurable: true,
      get: () => 20,
    });
    Object.defineProperty(triggerLabel, "scrollHeight", {
      configurable: true,
      get: () => 20,
    });

    fireEvent.mouseEnter(triggerLabel);
    act(() => {
      vi.advanceTimersByTime(320);
    });
    expect(screen.getByRole("tooltip").textContent).toBe(longOption);
  });

  it("omits horizontal scrolling when overflowMode is responsive", () => {
    const html = renderToStaticMarkup(
      <DataToolbar
        actions={<button type="button">Export</button>}
        ariaLabel="Responsive toolbar"
        leading={<span>Filters</span>}
        overflowMode="responsive"
      />,
    );

    expect(html).toContain('data-toolbar-responsive="true"');
    expect(html).not.toContain("overflow-x-auto");
    expect(html).not.toContain("toolbar-overflow-viewport");
  });

  it("renders collapsed ToolbarActionButton without text span and marks collapsed attribute", () => {
    const html = renderToStaticMarkup(
      <ToolbarActionButton
        collapsed
        icon={<Download size={17} />}
        label="批量导出"
        text="批量导出"
      />,
    );

    expect(html).toContain('data-toolbar-collapsed="true"');
    expect(html).toContain("w-10 px-0");
    expect(html).not.toContain(">批量导出<");
  });

  it("renders ToolbarSearch trigger button when mode is button", () => {
    const html = renderToStaticMarkup(
      <ToolbarSearch
        mode="button"
        onChange={() => undefined}
        placeholder="搜索内容..."
        value="hello"
      />,
    );

    expect(html).toContain('data-toolbar-control="search-trigger"');
    expect(html).toContain('data-toolbar-search-mode="button"');
    expect(html).toContain('data-search-active="true"');
    expect(html).toContain("data-toolbar-search-active-dot");
  });
});
