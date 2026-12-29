import { describe, expect, it } from "vitest";
import type { TaskStageView } from "../../types/taskCenter";
import {
  isTerminalStageStatus,
  parseAdapterStageId,
  projectTaskTopology,
} from "./taskTopology";

function stage(
  id: string,
  status: TaskStageView["status"] = "pending",
  overrides: Partial<TaskStageView> = {},
): TaskStageView {
  return {
    id,
    name: id,
    status,
    metrics: [],
    failures: [],
    ...overrides,
  };
}

describe("parseAdapterStageId", () => {
  it("解析 adapter:<id>:<phase> 三段式", () => {
    expect(parseAdapterStageId("adapter:codex:scan")).toEqual({
      adapterId: "codex",
      phase: "scan",
    });
  });

  it("无 phase 时返回 null phase", () => {
    expect(parseAdapterStageId("adapter:codex")).toEqual({
      adapterId: "codex",
      phase: null,
    });
  });

  it("非 adapter 前缀返回 null", () => {
    expect(parseAdapterStageId("session_facts")).toBeNull();
    expect(parseAdapterStageId("price_usage_models")).toBeNull();
    expect(parseAdapterStageId("adapter:")).toBeNull();
    expect(parseAdapterStageId(":scan")).toBeNull();
    expect(parseAdapterStageId("")).toBeNull();
    expect(parseAdapterStageId(null)).toBeNull();
  });
});

describe("isTerminalStageStatus", () => {
  it("区分终态与活动态", () => {
    expect(isTerminalStageStatus("succeeded")).toBe(true);
    expect(isTerminalStageStatus("partial_success")).toBe(true);
    expect(isTerminalStageStatus("failed")).toBe(true);
    expect(isTerminalStageStatus("canceled")).toBe(true);
    expect(isTerminalStageStatus("skipped")).toBe(true);
    expect(isTerminalStageStatus("pending")).toBe(false);
    expect(isTerminalStageStatus("running")).toBe(false);
  });
});

describe("projectTaskTopology", () => {
  it("按 adapter 前缀分组为并行泳道，并保留三步链顺序", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan"),
      stage("adapter:codex:sync"),
      stage("adapter:codex:persist"),
      stage("adapter:claude:scan"),
      stage("adapter:claude:sync"),
      stage("adapter:claude:persist"),
    ]);

    expect(topology.layout).toBe("lanes");
    expect(topology.branchCount).toBe(2);
    expect(topology.lanes.map((lane) => lane.key)).toEqual([
      "adapter:codex",
      "adapter:claude",
    ]);
    expect(topology.lanes[0].label).toBe("codex");
    expect(topology.lanes[0].source).toBe("stageId");
    expect(topology.lanes[0].stages.map((entry) => entry.phase)).toEqual([
      "scan",
      "sync",
      "persist",
    ]);
    expect(topology.globalStages).toHaveLength(0);
  });

  it("无前缀阶段归入全局收尾组", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "succeeded"),
      stage("adapter:codex:sync", "succeeded"),
      stage("adapter:claude:scan", "succeeded"),
      stage("adapter:claude:sync", "succeeded"),
      stage("price_usage_models"),
    ]);

    expect(topology.layout).toBe("lanes");
    expect(topology.branchCount).toBe(2);
    expect(topology.globalStages.map((entry) => entry.stage.id)).toEqual([
      "price_usage_models",
    ]);
  });

  it("metadata 优先于 stage.id 前缀", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "pending", {
        metadata: { groupKey: "lane-a", laneLabel: "账号 A" },
      }),
      stage("adapter:codex:sync", "pending", {
        metadata: { groupKey: "lane-a", laneLabel: "账号 A" },
      }),
      stage("adapter:claude:scan", "pending", {
        metadata: { groupKey: "lane-b", laneLabel: "账号 B" },
      }),
      stage("adapter:claude:sync", "pending", {
        metadata: { groupKey: "lane-b", laneLabel: "账号 B" },
      }),
    ]);

    expect(topology.lanes.map((lane) => lane.key)).toEqual([
      "lane-a",
      "lane-b",
    ]);
    expect(topology.lanes.map((lane) => lane.label)).toEqual([
      "账号 A",
      "账号 B",
    ]);
    expect(topology.lanes.every((lane) => lane.source === "metadata")).toBe(
      true,
    );
  });

  it("metadata.topology 声明为 global 时强制归入全局组", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "pending", {
        metadata: { groupKey: "lane-a", topology: "global" },
      }),
      stage("adapter:claude:scan", "pending", {
        metadata: { groupKey: "lane-b" },
      }),
      stage("adapter:gemini:scan", "pending", {
        metadata: { groupKey: "lane-c" },
      }),
    ]);

    expect(topology.lanes.map((lane) => lane.key)).toEqual([
      "lane-b",
      "lane-c",
    ]);
    expect(topology.globalStages.map((entry) => entry.stage.id)).toEqual([
      "adapter:codex:scan",
    ]);
  });

  it("单分支任务退化为紧凑行", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan"),
      stage("adapter:codex:sync"),
      stage("adapter:codex:persist"),
      stage("price_usage_models"),
    ]);

    expect(topology.layout).toBe("compact");
    expect(topology.branchCount).toBe(1);
    expect(topology.lanes).toHaveLength(1);
    expect(topology.globalStages).toHaveLength(1);
  });

  it("纯顺序阶段任务退化为紧凑行且无泳道", () => {
    const topology = projectTaskTopology([
      stage("session_facts", "succeeded"),
      stage("recent_snapshot", "running"),
      stage("global_consolidation", "pending"),
    ]);

    expect(topology.layout).toBe("compact");
    expect(topology.branchCount).toBe(0);
    expect(topology.lanes).toHaveLength(0);
    expect(topology.globalStages).toHaveLength(3);
  });

  it("空阶段与 null 输入不抛错", () => {
    for (const input of [[], null, undefined]) {
      const topology = projectTaskTopology(input);
      expect(topology.layout).toBe("compact");
      expect(topology.branchCount).toBe(0);
      expect(topology.lanes).toHaveLength(0);
      expect(topology.globalStages).toHaveLength(0);
      expect(topology.completedBranchCount).toBe(0);
    }
  });

  it("统计已完成分支数与泳道整体状态", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "succeeded"),
      stage("adapter:codex:sync", "succeeded"),
      stage("adapter:claude:scan", "succeeded"),
      stage("adapter:claude:sync", "running"),
      stage("adapter:gemini:scan", "failed"),
      stage("adapter:gemini:sync", "pending"),
    ]);

    expect(topology.branchCount).toBe(3);
    expect(topology.completedBranchCount).toBe(1);
    expect(topology.lanes[0].completed).toBe(true);
    expect(topology.lanes[0].status).toBe("succeeded");
    expect(topology.lanes[1].completed).toBe(false);
    expect(topology.lanes[1].status).toBe("running");
    // failed 优先于 pending
    expect(topology.lanes[2].status).toBe("failed");
  });

  it("跳过 null 阶段条目", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan"),
      null as unknown as TaskStageView,
      stage("adapter:claude:scan"),
    ]);

    expect(topology.branchCount).toBe(2);
  });

  it("canceled 优先于 pending 决定泳道整体状态", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "canceled"),
      stage("adapter:codex:sync", "pending"),
    ]);

    expect(topology.lanes[0].status).toBe("canceled");
  });

  it("同一泳道内首个非空 metadata.laneLabel 生效，不被后续阶段覆盖", () => {
    const topology = projectTaskTopology([
      stage("adapter:codex:scan", "pending", {
        metadata: { groupKey: "lane-a", laneLabel: "第一个标签" },
      }),
      stage("adapter:codex:sync", "pending", {
        metadata: { groupKey: "lane-a", laneLabel: "第二个标签" },
      }),
    ]);

    expect(topology.lanes[0].label).toBe("第一个标签");
  });
});
