import { describe, expect, it } from "vitest";
import type { RecentTreeNodeView } from "../../../types/memory";
import { buildNodeResumePrompt, resolveSessionShortId } from "./resumePrompt";

function makeNode(overrides?: Partial<RecentTreeNodeView>): RecentTreeNodeView {
  return {
    id: "sess1234#T4",
    parentId: null,
    status: "unexplored",
    label: "补齐测试",
    summary: "补齐 Memory 卡片接续提示词单测",
    recordedAt: "2026-12-29T09:00:00Z",
    sourceSessionId:
      "conversation-session-0123456789abcdef0123456789abcdef",
    turnIndex: 4,
    ...overrides,
  };
}

describe("resumePrompt", () => {
  it("builds a full structured zh prompt without empty fields", () => {
    const prompt = buildNodeResumePrompt({
      locale: "zh",
      node: makeNode({
        context: "之前在做 T06 时先改好了 Rust camelCase 包装。",
        todo: {
          whyPending: "还没写 resumePrompt.test.ts 边界用例。",
          nextStep: "先跑 vitest 确认用例全绿，再提交。",
          verdict: "unverified",
        },
      }),
      projectPath: "/Users/demo/assetiweave",
      projectTitle: "AssetIWeave",
      topicName: "Memory M1",
    });

    expect(prompt).toContain("请先核对当前代码仓库的最新状态");
    expect(prompt).toContain("- 项目：AssetIWeave (/Users/demo/assetiweave)");
    expect(prompt).toContain("- 主题：Memory M1");
    expect(prompt).toContain("- 任务：补齐 Memory 卡片接续提示词单测");
    expect(prompt).toContain(
      "- 前因：之前在做 T06 时先改好了 Rust camelCase 包装。",
    );
    expect(prompt).toContain("- 搁置原因：还没写 resumePrompt.test.ts 边界用例。");
    expect(prompt).toContain("- 建议下一步：先跑 vitest 确认用例全绿，再提交。");
    expect(prompt).toContain("- 原对话锚点：`sess1234#T4`");
    expect(prompt).toContain(
      "`aiwc conversation outline sess1234 --layer outline`",
    );
    expect(prompt).not.toContain("undefined");
    expect(prompt).not.toContain("null");
  });

  it("builds a full structured en prompt", () => {
    const prompt = buildNodeResumePrompt({
      locale: "en",
      node: makeNode({
        context: "Switched todo view serialization to camelCase.",
        todo: {
          whyPending: "Unit tests for prompt generation were not written yet.",
          nextStep: "Add resumePrompt.test.ts and run vitest.",
          verdict: "actionable",
        },
      }),
      projectPath: "/Users/demo/assetiweave",
      projectTitle: "AssetIWeave",
      topicName: "Memory M1",
    });

    expect(prompt).toContain("Please check the current state of the repository");
    expect(prompt).toContain("- Project: AssetIWeave (/Users/demo/assetiweave)");
    expect(prompt).toContain("- Topic: Memory M1");
    expect(prompt).toContain("- Context: Switched todo view serialization");
    expect(prompt).toContain(
      "- Why paused: Unit tests for prompt generation were not written yet.",
    );
    expect(prompt).toContain(
      "- Suggested next step: Add resumePrompt.test.ts and run vitest.",
    );
    expect(prompt).toContain(
      "`aiwc conversation outline sess1234 --layer outline`",
    );
  });

  it("omits optional sections cleanly for legacy nodes", () => {
    const prompt = buildNodeResumePrompt({
      locale: "zh",
      node: makeNode({
        context: null,
        todo: null,
      }),
    });

    expect(prompt).not.toContain("- 项目：");
    expect(prompt).not.toContain("- 主题：");
    expect(prompt).not.toContain("- 前因：");
    expect(prompt).not.toContain("- 搁置原因：");
    expect(prompt).not.toContain("- 建议下一步：");
    expect(prompt).toContain("- 任务：补齐 Memory 卡片接续提示词单测");
    expect(prompt).not.toContain("undefined");
    expect(prompt).not.toContain("null");
  });

  it("falls back to canonical sourceSessionId prefix when node.id lacks #T", () => {
    const node = makeNode({
      id: "legacy-node-without-anchor",
      sourceSessionId:
        "conversation-session-abcdef0123456789abcdef0123456789",
      turnIndex: 7,
    });

    expect(resolveSessionShortId(node)).toBe("abcdef01");

    const prompt = buildNodeResumePrompt({
      locale: "en",
      node,
    });
    expect(prompt).toContain("- Original session anchor: `abcdef01#T7`");
    expect(prompt).toContain(
      "`aiwc conversation outline abcdef01 --layer outline`",
    );
  });
});
