/* @vitest-environment jsdom */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ModelTagBadge, ModelTagBadgeGroup } from "./ModelTagBadge";
import { TooltipProvider } from "../ui/tooltip";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type { ModelTagTone } from "../../types";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const t: Translator = (key, params?: TranslationParams) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

function tag(
  id: string,
  name: string,
  colorTone: ModelTagTone = "primary",
  extra: { turnCount?: number; matchedModels?: string[] } = {},
) {
  return { id, name, colorTone, ...extra };
}

describe("ModelTagBadge", () => {
  it("renders a rounded, non-uppercase capsule with the tag name", () => {
    const { container } = render(
      <ModelTagBadge size="sm" tag={tag("tag-plan", "规划")} />,
    );

    const badge = container.querySelector("[data-model-tag-badge='tag-plan']");
    expect(badge?.textContent).toBe("规划");
    expect(badge?.className).toContain("rounded-full");
    expect(badge?.className).toContain("normal-case");
    expect(badge?.className).toContain("tracking-normal");
  });

  it("shows turn count and matched models in a tooltip rather than a native title", () => {
    render(
      <TooltipProvider>
        <ModelTagBadge
          size="sm"
          t={t}
          tag={tag("tag-plan", "规划", "primary", {
            matchedModels: ["o3", "gpt-5"],
            turnCount: 4,
          })}
        />
      </TooltipProvider>,
    );

    const trigger = screen.getByText("规划");
    expect(trigger.hasAttribute("title")).toBe(false);

    fireEvent.pointerMove(trigger, { pointerType: "mouse" });
    act(() => {
      vi.advanceTimersByTime(1000);
    });

    expect(screen.getByRole("tooltip").textContent).toBe(
      "规划 · 4 轮（o3, gpt-5）",
    );
  });
});

describe("ModelTagBadgeGroup", () => {
  it("renders nothing when no tags are provided", () => {
    const { container } = render(<ModelTagBadgeGroup tags={[]} t={t} />);
    expect(container.firstChild).toBeNull();
  });

  it("renders every tag in order when within maxVisible", () => {
    const { container } = render(
      <ModelTagBadgeGroup
        maxVisible={3}
        size="xs"
        t={t}
        tags={[tag("a", "规划"), tag("b", "架构", "update")]}
      />,
    );

    const badges = container.querySelectorAll("[data-model-tag-badge]");
    expect([...badges].map((node) => node.textContent)).toEqual([
      "规划",
      "架构",
    ]);
  });

  it("folds overflow tags into a neutral +N badge with full details in a tooltip", () => {
    render(
      <TooltipProvider>
        <ModelTagBadgeGroup
          maxVisible={2}
          size="xs"
          t={t}
          tags={[
            tag("a", "规划"),
            tag("b", "架构", "update"),
            tag("c", "执行", "create"),
            tag("d", "复盘", "conflict"),
          ]}
        />
      </TooltipProvider>,
    );

    expect(screen.getByText("+2")).toBeTruthy();
    expect(screen.queryByText("执行")).toBeNull();

    fireEvent.pointerMove(screen.getByText("+2"), { pointerType: "mouse" });
    act(() => {
      vi.advanceTimersByTime(1000);
    });

    const tooltip = screen.getByRole("tooltip");
    expect(tooltip.textContent).toContain("执行");
    expect(tooltip.textContent).toContain("复盘");
    expect(tooltip.textContent).not.toContain("0 轮");
    expect(tooltip.textContent).not.toContain("规划");
  });

  it("includes turn counts and models in the +N tooltip when summary metrics are provided", () => {
    render(
      <TooltipProvider>
        <ModelTagBadgeGroup
          maxVisible={1}
          size="xs"
          t={t}
          tags={[
            tag("a", "规划", "primary", { matchedModels: ["o3"], turnCount: 2 }),
            tag("b", "执行", "create", { matchedModels: ["gpt-5"], turnCount: 3 }),
          ]}
        />
      </TooltipProvider>,
    );

    fireEvent.pointerMove(screen.getByText("+1"), { pointerType: "mouse" });
    act(() => {
      vi.advanceTimersByTime(1000);
    });

    expect(screen.getByRole("tooltip").textContent).toContain(
      "执行 · 3 轮（gpt-5）",
    );
  });
});
