/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { AssetInvocationMetric } from "./AssetInvocationMetric";

afterEach(cleanup);

describe("AssetInvocationMetric", () => {
  it("renders invoked count as focal primary metric with accurate aria-label and navigates on click", () => {
    const onOpenSkillInvocations = vi.fn();
    render(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-1"
          assetName="to-spec"
          onOpenSkillInvocations={onOpenSkillInvocations}
          stats={{
            skill_id: "sk-1",
            turn_count: 14,
            session_count: 5,
            ambiguous_turn_count: 2,
          }}
        />
      </I18nProvider>,
    );

    const button = screen.getByRole("button", {
      name: /14 conversation invocations for to-spec \(\+2 ambiguous\)/i,
    });
    expect(button.getAttribute("type")).toBe("button");
    expect(button.getAttribute("data-asset-invocation-state")).toBe("invoked");
    expect(screen.getByText("14")).toBeTruthy();
    expect(screen.getByText("calls")).toBeTruthy();
    expect(screen.getByText(/\+2 Ambiguous/i)).toBeTruthy();

    fireEvent.click(button);
    expect(onOpenSkillInvocations).toHaveBeenCalledWith("sk-1");
  });

  it("renders unused and ambiguous-only states and disables click when no handler is provided", () => {
    const { rerender } = render(
      <I18nProvider>
        <AssetInvocationMetric assetId="sk-unused" assetName="unused" />
      </I18nProvider>,
    );
    const unusedBtn = screen.getByRole("button", {
      name: /unused.*\(unused\)/i,
    });
    expect(unusedBtn.hasAttribute("disabled")).toBe(true);
    expect(screen.getByText("0")).toBeTruthy();
    expect(screen.getByText("Unused")).toBeTruthy();

    rerender(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-amb"
          assetName="teach"
          onOpenSkillInvocations={vi.fn()}
          stats={{
            skill_id: "sk-amb",
            turn_count: 0,
            session_count: 0,
            ambiguous_turn_count: 3,
          }}
        />
      </I18nProvider>,
    );
    const btn = screen.getByRole("button", {
      name: /3 ambiguous multi-source invocations for teach/i,
    });
    expect(btn.getAttribute("data-asset-invocation-state")).toBe("ambiguous");
    expect(screen.getByText("Ambiguous")).toBeTruthy();
  });

  it("renders non-interactive placeholder states for loading, error, and untracked sources", () => {
    const onOpen = vi.fn();
    const { rerender } = render(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-load"
          assetName="demo"
          loading
          onOpenSkillInvocations={onOpen}
        />
      </I18nProvider>,
    );
    let btn = screen.getByRole("button", { name: /Loading invocation count/i });
    expect(btn.getAttribute("data-asset-invocation-state")).toBe("loading");
    expect(btn.hasAttribute("disabled")).toBe(true);
    expect(screen.getByText("—")).toBeTruthy();

    rerender(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-err"
          assetName="demo"
          error
          onOpenSkillInvocations={onOpen}
        />
      </I18nProvider>,
    );
    btn = screen.getByRole("button", { name: /Invocation count unavailable/i });
    expect(btn.getAttribute("data-asset-invocation-state")).toBe("error");
    expect(btn.hasAttribute("disabled")).toBe(true);

    rerender(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-off"
          assetName="demo"
          onOpenSkillInvocations={onOpen}
          tracked={false}
        />
      </I18nProvider>,
    );
    btn = screen.getByRole("button", {
      name: /Invocation tracking disabled/i,
    });
    expect(btn.getAttribute("data-asset-invocation-state")).toBe("untracked");
    expect(btn.hasAttribute("disabled")).toBe(true);
    expect(onOpen).not.toHaveBeenCalled();
  });
});
