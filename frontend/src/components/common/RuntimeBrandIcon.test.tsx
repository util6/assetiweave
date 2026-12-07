// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { RuntimeBrandIcon, isBrandRuntimeDriver } from "./RuntimeBrandIcon";
import {
  buildRuntimeRows,
  driverLabel,
  resolveDisplayDriver,
} from "../runtime/runtimeModel";

afterEach(cleanup);

describe("RuntimeBrandIcon", () => {
  it.each(["claude", "codex", "antigravity", "opencode"])(
    "renders an inline vector mark for %s",
    (driver) => {
      const { container } = render(<RuntimeBrandIcon driver={driver} />);
      const svg = container.querySelector("svg");
      expect(svg).toBeTruthy();
      expect(svg?.getAttribute("stroke")).toBe("currentColor");
      expect(svg?.querySelector("path, rect, circle, ellipse")).toBeTruthy();
      expect(isBrandRuntimeDriver(driver)).toBe(true);
    },
  );

  it("renders nothing for a driver without a brand mark", () => {
    const { container } = render(<RuntimeBrandIcon driver="generic_acp" />);
    expect(container.querySelector("svg")).toBeNull();
    expect(isBrandRuntimeDriver("generic_acp")).toBe(false);
  });
});

describe("OpenCode runtime presentation", () => {
  it("labels opencode and keeps it in the first-party brand order", () => {
    expect(driverLabel("opencode")).toBe("OpenCode");
    expect(resolveDisplayDriver({ driver: "generic_acp", runtimeDriver: "opencode" })).toBe(
      "opencode",
    );
    expect(resolveDisplayDriver({ driver: "generic_acp" })).toBe("generic_acp");
  });

  it("shows a locally provisioned OpenCode instance as its own card", () => {
    const rows = buildRuntimeRows({
      statuses: [
        {
          instance_id: "opencode",
          driver: "generic_acp",
          display_name: "OpenCode",
          enabled: true,
          installed: true,
          available: true,
          state: "ready",
          auth_status: "unknown",
          checked_at: "2026-12-07T02:00:00Z",
        },
      ],
      instances: [
        {
          instanceId: "opencode",
          driver: "generic_acp",
          runtimeDriver: "opencode",
          displayName: "OpenCode",
          enabled: true,
        },
      ],
      runtimes: [
        {
          driver: "opencode",
          source: "system_path",
          form: null,
          binaryPath: "/opt/homebrew/bin/opencode",
          version: null,
          launchArgs: ["acp"],
          updatedAt: "2026-12-07T02:00:00Z",
        },
      ],
    });

    expect(rows).toHaveLength(1);
    expect(rows[0].driver).toBe("opencode");
    expect(rows[0].runtimeDriver).toBe("opencode");
    expect(rows[0].state).toBe("ready");
  });
});
