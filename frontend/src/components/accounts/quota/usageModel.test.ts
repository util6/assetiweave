import { describe, expect, it } from "vitest";

import type { AccountUsageSource } from "../../../types/agentProviders";
import {
  compactQuotaIndicator,
  enginePoolSummary,
  formatResetCountdown,
  lowRemainingTone,
  quotaModeLabel,
  windowDurationLabel,
} from "./usageModel";

function source(overrides: Partial<AccountUsageSource>): AccountUsageSource {
  return {
    instance_id: "codex-work",
    driver: "codex",
    display_name: "Codex",
    quota_mode: "subscription_windows",
    refresh_policy: "auto_with_cooldown",
    windows: [],
    balances: [],
    ...overrides,
  };
}

describe("compactQuotaIndicator", () => {
  it("shows the tightest window as a percentage", () => {
    const indicator = compactQuotaIndicator(
      source({
        windows: [
          {
            id: "five_hour",
            kind: "session",
            label: "5-hour",
            used_percent: 20,
            remaining_percent: 80,
          },
          {
            id: "seven_day",
            kind: "weekly",
            label: "Weekly",
            used_percent: 90,
            remaining_percent: 10,
          },
        ],
      }),
    );
    expect(indicator).toEqual({
      kind: "window",
      percent: 10,
      label: "Weekly",
      tone: "critical",
    });
  });

  it("renders a balance pill for a prepaid account", () => {
    const indicator = compactQuotaIndicator(
      source({
        quota_mode: "prepaid_balance",
        balances: [{ currency: "USD", remaining: 7.5, total: 10 }],
      }),
    );
    expect(indicator).toEqual({
      kind: "balance",
      percent: 75,
      label: "USD 7.5",
      tone: "healthy",
    });
  });

  it("flags a nearly exhausted balance with the critical tone", () => {
    const indicator = compactQuotaIndicator(
      source({
        quota_mode: "prepaid_balance",
        balances: [{ currency: "USD", remaining: 0.5, total: 10 }],
      }),
    );
    expect(indicator.tone).toBe("critical");
  });

  it("is silent for a pay-as-you-go account instead of pretending to be an error", () => {
    expect(
      compactQuotaIndicator(source({ quota_mode: "pay_as_you_go_no_quota" })),
    ).toEqual({
      kind: "none",
      percent: null,
      label: "按量计费（无固定窗口配额）",
      tone: "neutral",
    });
  });
});

describe("lowRemainingTone", () => {
  it("uses semantic thresholds", () => {
    expect(lowRemainingTone(60)).toBe("healthy");
    expect(lowRemainingTone(25)).toBe("warning");
    expect(lowRemainingTone(8)).toBe("critical");
  });
});

describe("formatResetCountdown", () => {
  const now = new Date("2026-12-12T09:00:00Z");

  it("formats hours and minutes", () => {
    expect(formatResetCountdown("2026-12-12T12:30:00Z", now)).toBe("3 小时 30 分");
  });

  it("reports an elapsed reset honestly", () => {
    expect(formatResetCountdown("2026-12-12T08:00:00Z", now)).toBe("已重置");
  });

  it("returns null when the source reports no reset time", () => {
    expect(formatResetCountdown(null, now)).toBeNull();
  });
});

describe("quotaModeLabel", () => {
  it("labels every mode", () => {
    expect(quotaModeLabel("subscription_windows")).toBe("订阅窗口配额");
    expect(quotaModeLabel("prepaid_balance")).toBe("预付余额");
    expect(quotaModeLabel("pay_as_you_go_no_quota")).toBe(
      "按量计费（无固定窗口配额）",
    );
    expect(quotaModeLabel("unsupported")).toBe("该引擎不提供配额查询");
  });
});

describe("windowDurationLabel", () => {
  it("names the common windows", () => {
    expect(windowDurationLabel(300)).toBe("5 小时窗口");
    expect(windowDurationLabel(10080)).toBe("7 天窗口");
    expect(windowDurationLabel(null)).toBe("配额窗口");
  });
});

describe("enginePoolSummary", () => {
  it("pools remaining quota per engine without mixing engines", () => {
    const summary = enginePoolSummary(
      [
        source({
          instance_id: "codex-a",
          windows: [
            {
              id: "secondary",
              kind: "weekly",
              label: "Weekly",
              used_percent: 20,
              remaining_percent: 80,
            },
          ],
        }),
        source({
          instance_id: "codex-b",
          windows: [
            {
              id: "secondary",
              kind: "weekly",
              label: "Weekly",
              used_percent: 60,
              remaining_percent: 40,
            },
          ],
        }),
        source({
          instance_id: "claude-a",
          driver: "claude",
          windows: [
            {
              id: "five_hour",
              kind: "session",
              label: "5-hour",
              used_percent: 10,
              remaining_percent: 90,
            },
          ],
        }),
      ],
      "codex",
    );
    expect(summary).toEqual({
      accountCount: 2,
      windowCount: 2,
      remainingPercent: 60,
      tone: "healthy",
    });
  });

  it("reports an empty pool for an engine with no quota data", () => {
    expect(enginePoolSummary([], "codex")).toEqual({
      accountCount: 0,
      windowCount: 0,
      remainingPercent: null,
      tone: "neutral",
    });
  });
});
