/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { AssetInvocationMetric } from "./AssetInvocationMetric";

afterEach(cleanup);

describe("AssetInvocationMetric", () => {
  it("renders invoked count as focal primary metric and navigates on click", () => {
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
      name: /to-spec.*14/i,
    });
    expect(button.getAttribute("data-asset-invocation-state")).toBe("invoked");
    expect(screen.getByText("14")).toBeTruthy();
    expect(screen.getByText("calls")).toBeTruthy();
    expect(screen.getByText(/\+2 Ambiguous/i)).toBeTruthy();

    fireEvent.click(button);
    expect(onOpenSkillInvocations).toHaveBeenCalledWith("sk-1");
  });

  it("renders unused state subtly and ambiguous-only state with conflict tone", () => {
    const { rerender } = render(
      <I18nProvider>
        <AssetInvocationMetric assetId="sk-unused" assetName="unused" />
      </I18nProvider>,
    );
    expect(screen.getByText("0")).toBeTruthy();
    expect(screen.getByText("Unused")).toBeTruthy();

    rerender(
      <I18nProvider>
        <AssetInvocationMetric
          assetId="sk-amb"
          assetName="teach"
          stats={{
            skill_id: "sk-amb",
            turn_count: 0,
            session_count: 0,
            ambiguous_turn_count: 3,
          }}
        />
      </I18nProvider>,
    );
    const btn = screen.getByRole("button", { name: /teach.*3/i });
    expect(btn.getAttribute("data-asset-invocation-state")).toBe("ambiguous");
    expect(screen.getByText("Ambiguous")).toBeTruthy();
  });
});
