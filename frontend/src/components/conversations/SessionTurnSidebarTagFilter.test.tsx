/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SessionTurnSidebarTagFilter } from "./SessionTurnSidebarTagFilter";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";

afterEach(cleanup);

const t: Translator = (key, params?: TranslationParams) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

const entries = [
  { id: "tag-plan", name: "规划", count: 2 },
  { id: "tag-exec", name: "执行", count: 1 },
];

describe("SessionTurnSidebarTagFilter", () => {
  it("renders an all option plus one capsule per tag with counts", () => {
    render(
      <SessionTurnSidebarTagFilter
        entries={entries}
        onSelect={vi.fn()}
        selectedId="all"
        t={t}
        totalCount={3}
      />,
    );

    expect(screen.getByText("全部 (3)")).toBeTruthy();
    expect(screen.getByText("规划 (2)")).toBeTruthy();
    expect(screen.getByText("执行 (1)")).toBeTruthy();
  });

  it("marks the active capsule and reports selection by tag id", () => {
    const onSelect = vi.fn();
    render(
      <SessionTurnSidebarTagFilter
        entries={entries}
        onSelect={onSelect}
        selectedId="tag-exec"
        t={t}
        totalCount={3}
      />,
    );

    expect(
      screen.getByRole("button", { name: "执行 (1)" }).getAttribute(
        "aria-pressed",
      ),
    ).toBe("true");
    expect(
      screen.getByRole("button", { name: "全部 (3)" }).getAttribute(
        "aria-pressed",
      ),
    ).toBe("false");

    fireEvent.click(screen.getByRole("button", { name: "规划 (2)" }));
    expect(onSelect).toHaveBeenCalledWith("tag-plan");
  });

  it("exposes a labelled group for the tag filter row", () => {
    render(
      <SessionTurnSidebarTagFilter
        entries={entries}
        onSelect={vi.fn()}
        selectedId="all"
        t={t}
        totalCount={3}
      />,
    );

    expect(screen.getByRole("group", { name: "按模型标签筛选轮次" })).toBeTruthy();
  });
});
