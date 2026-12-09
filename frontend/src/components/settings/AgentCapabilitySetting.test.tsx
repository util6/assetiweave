/* @vitest-environment jsdom */

import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { builtinBrandIconSeed } from "../../store/brandIcons/brandIconSeed";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../store/brandIcons/brandIconStore";
import { AgentCapabilitySetting } from "./AgentCapabilitySetting";

describe("AgentCapabilitySetting", () => {
  afterEach(() => {
    cleanup();
    resetBrandIconRegistryForTests();
  });

  it("renders built-in and icon-center customized agent appearance directly via AppBrandBadge", () => {
    const i18n = createAppI18nSync("zh");
    const { container, rerender } = render(
      <I18nProvider i18n={i18n}>
        <AgentCapabilitySetting
          agentId="hermes"
          description="desc"
          onOpen={() => {}}
        />
      </I18nProvider>,
    );

    expect(container.querySelector("svg")).toBeTruthy();

    publishBrandIconRegistry(
      builtinBrandIconSeed().map((entry) =>
        entry.brandKey === "hermes"
          ? {
              ...entry,
              accentColor: "#123456",
              svgContent:
                '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>',
              source: "user",
              customized: true,
            }
          : entry,
      ),
    );

    rerender(
      <I18nProvider i18n={i18n}>
        <AgentCapabilitySetting
          agentId="hermes"
          description="desc"
          onOpen={() => {}}
        />
      </I18nProvider>,
    );

    expect(container.querySelector("circle")).toBeTruthy();
    const badge = container.querySelector("span[style]");
    expect(badge?.getAttribute("style")).toContain("rgb(18, 52, 86)");
  });
});
