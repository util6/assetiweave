import { describe, expect, it } from "vitest";
import type { Translator } from "./I18nProvider";
import { headerTabLabel, subNavLabel } from "./navigation";

const t: Translator = (key) => key;

describe("memory navigation labels", () => {
  it("uses the localized header label for the default Memory tab", () => {
    const item = { id: "memory", label: "Memory", enabled: true };

    expect(headerTabLabel(item, t, "zh")).toBe("nav.header.memory");
    expect(headerTabLabel(item, t, "en")).toBe("nav.header.memory");
  });

  it.each([
    ["recent", "Recent", "memory.recent", "nav.sub.memory.recent"],
    ["recall", "Recall", "memory.recall", "nav.sub.memory.recall"],
  ])(
    "uses a stable localized label for Memory %s",
    (id, label, routeKey, expected) => {
      expect(subNavLabel({ id, label, routeKey, enabled: true }, t, "zh")).toBe(
        expected,
      );
    },
  );

  it.each([
    [
      "sessions",
      "Sessions",
      "conversations.sessions",
      "nav.sub.conversations.sessions",
    ],
    [
      "skill-invocations",
      "Skill Invocations",
      "conversations.skill-invocations",
      "nav.sub.conversations.skillInvocations",
    ],
    [
      "web-records",
      "Web Records",
      "conversations.web-records",
      "nav.sub.conversations.webRecords",
    ],
    [
      "usage",
      "Token Usage",
      "conversations.usage",
      "nav.sub.conversations.usage",
    ],
  ])(
    "uses a stable localized label for Conversations %s",
    (id, label, routeKey, expected) => {
      expect(subNavLabel({ id, label, routeKey, enabled: true }, t, "zh")).toBe(
        expected,
      );
    },
  );

  it("preserves a user-defined Memory label", () => {
    expect(
      headerTabLabel(
        {
          id: "memory",
          label: "Knowledge Ledger",
          labels: { en: "Knowledge Ledger" },
          enabled: true,
        },
        t,
        "en",
      ),
    ).toBe("Knowledge Ledger");
  });

  it("uses localized labels for AI Providers and AI Capabilities tabs and sub-nav items", () => {
    expect(
      headerTabLabel(
        { id: "ai-providers", label: "AI 接入", enabled: true },
        t,
        "zh",
      ),
    ).toBe("nav.header.aiProviders");
    expect(
      headerTabLabel(
        { id: "ai-capabilities", label: "AI 能力", enabled: true },
        t,
        "en",
      ),
    ).toBe("nav.header.aiCapabilities");
    expect(
      subNavLabel(
        {
          id: "acp",
          label: "ACP",
          routeKey: "ai-providers.acp",
          enabled: true,
        },
        t,
        "zh",
      ),
    ).toBe("nav.sub.aiProviders.acp");
    expect(
      subNavLabel(
        {
          id: "bindings",
          label: "能力路由",
          routeKey: "ai-capabilities.bindings",
          enabled: true,
        },
        t,
        "zh",
      ),
    ).toBe("nav.sub.aiCapabilities.bindings");
  });
});
