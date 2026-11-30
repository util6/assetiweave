/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ModelTagFilterDropdown } from "./ModelTagFilterDropdown";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type { ModelTagDefinition } from "../../types";

afterEach(cleanup);

const t: Translator = (key, params?: TranslationParams) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

const tags: ModelTagDefinition[] = [
  { id: "tag-plan", name: "规划", colorTone: "primary" },
  { id: "tag-exec", name: "执行", colorTone: "neutral" },
];

function openMenu() {
  const trigger = screen.getByRole("button", { name: "模型标签" });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
}

describe("ModelTagFilterDropdown", () => {
  it("lists every tag with its semantic swatch and toggles the selected id", async () => {
    const onToggleTag = vi.fn();
    const { container } = render(
      <ModelTagFilterDropdown
        onClear={vi.fn()}
        onManageModelTags={vi.fn()}
        onToggleTag={onToggleTag}
        selectedTagIds={[]}
        t={t}
        tags={tags}
      />,
    );

    openMenu();

    const plan = await screen.findByText("规划");
    expect(container.ownerDocument.querySelectorAll("[data-toolbar-option-swatch]")).toHaveLength(2);
    fireEvent.click(plan);
    expect(onToggleTag).toHaveBeenCalledWith("tag-plan");
  });

  it("shows the selected count on the trigger", () => {
    render(
      <ModelTagFilterDropdown
        onClear={vi.fn()}
        onManageModelTags={vi.fn()}
        onToggleTag={vi.fn()}
        selectedTagIds={["tag-plan"]}
        t={t}
        tags={tags}
      />,
    );

    expect(screen.getByText("模型标签(1)")).toBeTruthy();
  });

  it("jumps to model tag management from the footer and closes the menu", async () => {
    const onManageModelTags = vi.fn();
    render(
      <ModelTagFilterDropdown
        onClear={vi.fn()}
        onManageModelTags={onManageModelTags}
        onToggleTag={vi.fn()}
        selectedTagIds={[]}
        t={t}
        tags={tags}
      />,
    );

    openMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "管理模型标签…" }),
    );

    expect(onManageModelTags).toHaveBeenCalledTimes(1);
    expect(
      screen.queryByRole("menuitem", { name: "管理模型标签…" }),
    ).toBeNull();
  });

  it("keeps the management entry available when no tags exist", async () => {
    render(
      <ModelTagFilterDropdown
        onClear={vi.fn()}
        onManageModelTags={vi.fn()}
        onToggleTag={vi.fn()}
        selectedTagIds={[]}
        t={t}
        tags={[]}
      />,
    );

    openMenu();
    expect(await screen.findByText("暂无可用标签")).toBeTruthy();
    expect(
      screen.getByRole("menuitem", { name: "管理模型标签…" }),
    ).toBeTruthy();
  });
});
