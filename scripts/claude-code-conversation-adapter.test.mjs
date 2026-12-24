import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { PAYLOAD_POLICY_VERSION } from "../builtin-assets/adapters/claude-code/payload-policy.mjs";
import { classifyPromptText } from "../builtin-assets/adapters/claude-code/src/domain/protocol-runtime.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/claude-code/adapter.mjs");

test("Claude Code normalizes a Read execution in-place and removes its successful body", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-read-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-read.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "读取入口文件" }]),
      message("2026-08-05T00:00:01Z", "assistant", [{
        type: "tool_use",
        id: "tool-read",
        name: "Read",
        input: { file_path: "/tmp/project/src/main.ts", offset: 10, limit: 20 },
      }]),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "tool-read",
        content: "10→const value = true;",
      }], { toolUseResult: { type: "text", file: { filePath: "/tmp/project/src/main.ts" } } }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 1);
    assert.equal(parts[0].source_execution_id, "tool-read");
    assert.equal(parts[0].content_card.kind, "claude-code.ambient");
    assert.equal(parts[0].content_card.semantic_role, "ambient");
    assert.equal(parts[0].content_card.renderer, "compact_action");
    assert.equal(parts[0].text, "Read /tmp/project/src/main.ts#L10-29");
    const meta = JSON.parse(parts[0].metadata_json);
    assert.equal(meta.signal, "ambient");
    assert.equal(meta.execution_kind, "read");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code stores one canonical diff in the original Edit result Part", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-edit-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-edit.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "修改入口文件" }]),
      message("2026-08-05T00:00:01Z", "assistant", [{
        type: "tool_use",
        id: "tool-edit",
        name: "Edit",
        input: { file_path: "/tmp/project/src/main.ts", old_string: "old", new_string: "new" },
      }]),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "tool-edit",
        content: "The file /tmp/project/src/main.ts has been updated successfully.",
      }], {
        toolUseResult: {
          filePath: "/tmp/project/src/main.ts",
          oldString: "old",
          newString: "new",
          structuredPatch: [{
            oldStart: 4,
            oldLines: 1,
            newStart: 4,
            newLines: 1,
            lines: ["-old", "+new"],
          }],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 2);
    assert.deepEqual(parts.map((part) => part.source_execution_id), ["tool-edit", "tool-edit"]);
    assert.equal(parts[1].kind, "file_change");
    assert.equal(parts[1].content_card.kind, "claude-code.file-change");
    assert.equal(parts[1].content_card.renderer, "diff");
    assert.match(parts[1].text, /^diff --git a\/tmp\/project\/src\/main\.ts b\/tmp\/project\/src\/main\.ts/m);
    assert.match(parts[1].text, /@@ -4,1 \+4,1 @@\n-old\n\+new/);
    assert.equal(parts[1].text.includes("updated successfully"), false);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps an aggregated Bash execution raw without persisted display projection", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-shell-projection-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-shell.jsonl");
    const command = [
      "printf '%s\\n' '--- inspect ---'",
      "rg 'quoted && value' ./src | sed 's/;/|/'",
      "git status --short > /tmp/status.txt",
    ].join(" && ");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "检查工作区" }]),
      message("2026-08-05T00:00:01Z", "assistant", [{
        type: "tool_use",
        id: "tool-shell-projection",
        name: "Bash",
        input: { command, description: "inspect" },
      }]),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "tool-shell-projection",
        content: "Error: failed",
        is_error: true,
      }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 2);
    assert.deepEqual(parts.map((part) => part.source_execution_id), [
      "tool-shell-projection",
      "tool-shell-projection",
    ]);
    assert.equal(parts[0].command, command);
    assert.equal(parts[1].text, "Error: failed");
    assert.equal(JSON.parse(parts[0].metadata_json).shell_execution_projection, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps a simple Bash execution boundary and omits persisted display projection", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-simple-shell-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-simple-shell.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "查看状态" }]),
      message("2026-08-05T00:00:01Z", "assistant", [{
        type: "tool_use",
        id: "tool-simple-shell",
        name: "Bash",
        input: { command: "cargo check" },
      }]),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "tool-simple-shell",
        content: "clean",
      }]),
    ].join("\n"));

    const parts = readFixtureSession(fixtureRoot).turns[0].parts;
    assert.equal(parts.length, 2);
    assert.equal(parts[0].command, "cargo check");
    assert.deepEqual(parts.map((part) => part.source_execution_id), [
      "tool-simple-shell",
      "tool-simple-shell",
    ]);
    assert.equal(JSON.parse(parts[0].metadata_json).shell_execution_projection, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code extracts model identifier onto the turn object", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-model-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-model.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "测试模型提取" }]),
      JSON.stringify({
        timestamp: "2026-08-05T00:00:01Z",
        type: "assistant",
        message: {
          role: "assistant",
          model: "claude-3-7-sonnet-20250219",
          content: [{ type: "text", text: "模型回答测试" }],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns[0].model, "claude-3-7-sonnet-20250219");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code turns inline sidechain events into a hidden child session without splitting the parent turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-sidechain-"));
  try {
    writeFileSync(path.join(fixtureRoot, "session.jsonl"), [
      message("2026-08-06T00:00:00Z", "user", [{ type: "text", text: "Refactor database queries" }]),
      JSON.stringify({
        timestamp: "2026-08-06T00:00:01Z",
        type: "assistant",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "Dispatching sidechain agent to review schemas" }],
        },
      }),
      // Sidechain task prompt
      JSON.stringify({
        timestamp: "2026-08-06T00:00:02Z",
        isSidechain: true,
        agentId: "agent-side-1",
        type: "user",
        message: {
          role: "user",
          content: [{ type: "text", text: "Review schema migration files for index usage" }],
        },
      }),
      // Sidechain tool use
      JSON.stringify({
        timestamp: "2026-08-06T00:00:03Z",
        isSidechain: true,
        agentId: "agent-side-1",
        type: "assistant",
        message: {
          role: "assistant",
          content: [{
            type: "tool_use",
            id: "toolu_side_1",
            name: "Bash",
            input: { command: "cat migrations/001.sql" },
          }],
        },
      }),
      // Sidechain tool result
      JSON.stringify({
        timestamp: "2026-08-06T00:00:04Z",
        isSidechain: true,
        agentId: "agent-side-1",
        type: "user",
        message: {
          role: "user",
          content: [{
            type: "tool_result",
            tool_use_id: "toolu_side_1",
            content: "CREATE TABLE users (id TEXT PRIMARY KEY, email TEXT);",
          }],
        },
      }),
      // Sidechain assistant answer
      JSON.stringify({
        timestamp: "2026-08-06T00:00:05Z",
        isSidechain: true,
        agentId: "agent-side-1",
        type: "assistant",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "Found 1 missing index on email column." }],
        },
      }),
      // Main agent continues inside the same turn
      JSON.stringify({
        timestamp: "2026-08-06T00:00:06Z",
        type: "assistant",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "Schema review complete. Adding index on email." }],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1, "一次人类提问必须严格保持为 1 个 Turn");
    assert.equal(session.user_visible, true);
    assert.equal(session.execution_origin, "user");

    const turn = session.turns[0];
    assert.equal(turn.turn_index, 0);
    assert.equal(turn.user_text, "Refactor database queries");
    assert.equal(turn.turn_kind, undefined);
    assert.ok(
      turn.parts.some((part) => part.text && part.text.includes("Schema review complete")),
      "子代理返回后的主代理输出必须留在同一个父轮次里",
    );

    const anchor = turn.parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "父轮次必须包含子代理委派锚点");
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.child_external_id, "session:subagent:agent-side-1");
    assert.match(anchor.text, /^\[委派任务\] /);
    assert.match(anchor.text, /\[汇报结论\] Found 1 missing index/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code emits a dispatch anchor for Agent tool calls and keeps the parent turn intact", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-agenttool-"));
  try {
    writeFileSync(path.join(fixtureRoot, "session.jsonl"), [
      message("2026-08-07T00:00:00Z", "user", [{ type: "text", text: "Explore the codebase" }]),
      JSON.stringify({
        timestamp: "2026-08-07T00:00:01Z",
        type: "assistant",
        message: {
          role: "assistant",
          content: [
            { type: "text", text: "Invoking explorer subagent." },
            {
              type: "tool_use",
              id: "toolu_agent_1",
              name: "Agent",
              input: {
                prompt: "Locate authentication middleware implementations",
                subagent_type: "Explore",
              },
            },
          ],
        },
      }),
      JSON.stringify({
        timestamp: "2026-08-07T00:00:02Z",
        type: "user",
        message: {
          role: "user",
          content: [{
            type: "tool_result",
            tool_use_id: "toolu_agent_1",
            content: "Auth middleware found in src/middleware/auth.ts",
          }],
        },
      }),
      JSON.stringify({
        timestamp: "2026-08-07T00:00:03Z",
        type: "assistant",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "Found the auth middleware, now inspecting." }],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1, "派发子代理不得切分父轮次");

    const turn = session.turns[0];
    const kinds = turn.parts.map((part) => part.kind);
    assert.deepEqual(kinds, ["text", "subagent", "text"]);
    assert.equal(turn.parts[0].text, "Invoking explorer subagent.");

    const anchor = turn.parts[1];
    assert.equal(anchor.role, "assistant");
    assert.equal(anchor.source_execution_id, "toolu_agent_1");
    assert.match(anchor.text, /\[委派任务\] Locate authentication middleware implementations|\[委派任务\] Explore/);
    assert.match(anchor.text, /\[汇报结论\] Auth middleware found/);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.agent_role, "Explore");
    assert.equal(anchorMeta.spawn_anchor, "toolu_agent_1");
    assert.equal(anchorMeta.child_external_id, "session:subagent:toolu_agent_1");

    // 派发结果不再作为独立 result 零件重复出现
    assert.ok(
      !turn.parts.some((part) => part.source_execution_id === "toolu_agent_1" && part.kind !== "subagent"),
      "子代理派发的结果已被锚点吸收，不得再落一份重复零件",
    );
    assert.match(turn.parts[2].text, /Found the auth middleware/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code materializes subagents/agent-*.jsonl as deterministic hidden child sessions", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-subagentfile-"));
  try {
    const parentSessionId = "parent-session";
    const mainFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    const agentFile = path.join(subagentsDir, "agent-a434.jsonl");

    writeFileSync(mainFile, [
      JSON.stringify({
        timestamp: "2026-08-08T00:00:00Z",
        sessionId: parentSessionId,
        type: "user",
        message: { role: "user", content: [{ type: "text", text: "Main session task" }] },
      }),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:01Z",
        sessionId: parentSessionId,
        type: "assistant",
        message: {
          role: "assistant",
          content: [{
            type: "tool_use",
            id: "toolu_file_1",
            name: "Agent",
            input: { subagent_type: "Explore", description: "审计路径处理", prompt: "Audit path handling" },
          }],
        },
      }),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:02Z",
        type: "user",
        message: {
          role: "user",
          content: [{ type: "tool_result", tool_use_id: "toolu_file_1", content: "Async agent launched successfully." }],
        },
      }),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:03Z",
        sessionId: parentSessionId,
        type: "assistant",
        message: { role: "assistant", content: [{ type: "text", text: "Main session answer" }] },
      }),
    ].join("\n"));

    writeFileSync(agentFile, [
      JSON.stringify({
        timestamp: "2026-08-08T00:00:00Z",
        sessionId: parentSessionId,
        agentId: "a434",
        isSidechain: true,
        type: "user",
        message: { role: "user", content: [{ type: "text", text: "Audit path handling" }] },
      }),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:01Z",
        sessionId: parentSessionId,
        agentId: "a434",
        isSidechain: true,
        type: "assistant",
        message: {
          role: "assistant",
          content: [{ type: "text", text: "发现 3 处硬编码路径分隔符。" }],
        },
      }),
    ].join("\n"));
    writeFileSync(
      path.join(subagentsDir, "agent-a434.meta.json"),
      JSON.stringify({
        agentType: "Explore",
        description: "审计路径处理",
        toolUseId: "toolu_file_1",
        spawnDepth: 1,
      }),
    );

    // 1. 父会话读取必须同时产出父子两个会话
    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const sessions = result.stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line))
      .filter((entry) => entry.type === "item")
      .map((entry) => entry.item.session);
    assert.equal(sessions.length, 2, "一个父会话 + 一个子代理会话");

    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    const child = sessions.find((entry) => entry.external_id === `${parentSessionId}:subagent:a434`);
    assert.ok(parent, "父会话必须存在");
    assert.ok(child, "子会话 external_id 必须是 <parent>:subagent:<agentId>");

    assert.equal(parent.turns.length, 1);
    const anchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.child_external_id, `${parentSessionId}:subagent:a434`);
    assert.equal(anchorMeta.agent_role, "Explore");
    assert.equal(anchorMeta.title, "审计路径处理");
    assert.equal(anchorMeta.spawn_anchor, "toolu_file_1");
    assert.equal(anchorMeta.step_count, 0);
    assert.match(anchor.text, /\[汇报结论\] 发现 3 处硬编码路径分隔符/);

    assert.equal(child.user_visible, false);
    assert.equal(child.execution_origin, "subagent");
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.parent_external_id, parentSessionId);
    assert.equal(purpose.parent_turn_index, 0);
    assert.equal(purpose.agent_role, "Explore");
    assert.equal(purpose.spawn_anchor, "toolu_file_1");
    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].user_text, "Audit path handling");

    // 2. 单独读取子代理文件同样产出隐藏子会话
    const childReadResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: agentFile }, params: {} }),
    });
    assert.equal(childReadResult.status, 0, childReadResult.stderr);
    const standalone = childReadResult.stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line))
      .find((entry) => entry.type === "item")?.item?.session;
    assert.equal(standalone.external_id, `${parentSessionId}:subagent:a434`);
    assert.equal(standalone.user_visible, false);
    assert.equal(standalone.execution_origin, "subagent");

    // 3. list_sessions 必须包含子代理描述符，否则增量同步会把它误判为源已消失
    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(listResult.status, 0);
    const descriptors = listResult.stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line))
      .filter((entry) => entry.type === "item")
      .map((entry) => entry.item);
    const ids = descriptors.map((entry) => entry.external_id).sort();
    assert.deepEqual(ids, [parentSessionId, `${parentSessionId}:subagent:a434`].sort());
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code preserves anchor user turn when assistant dispatches Agent with zero preceding text", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-zerotext-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session.jsonl");
    writeFileSync(sessionFile, [
      message("2026-08-08T00:00:00Z", "user", [{ type: "text", text: "Fix database pool leak" }], { id: "msg-user-1" }),
      message("2026-08-08T00:00:01Z", "assistant", [
        {
          type: "tool_use",
          id: "toolu_agent_1",
          name: "Agent",
          input: { subagent_type: "Explore", prompt: "Trace connection pool leak" },
        },
      ]),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:02Z",
        type: "user",
        message: {
          role: "user",
          content: [
            {
              type: "tool_result",
              tool_use_id: "toolu_agent_1",
              content: "Leak traced to unclosed connection in healthcheck",
            },
          ],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1, "派发子代理不得产生额外轮次");
    assert.equal(session.turns[0].turn_index, 0);
    assert.equal(session.turns[0].user_text, "Fix database pool leak");
    assert.equal(session.turns[0].turn_kind, undefined);
    const anchor = session.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "零前置文本也必须留下委派锚点");
    assert.match(anchor.text, /\[汇报结论\] Leak traced to unclosed connection/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps subagent anchors distinct for sequential dispatches without ghost turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-sequential-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session.jsonl");
    writeFileSync(sessionFile, [
      message("2026-08-08T00:00:00Z", "user", [{ type: "text", text: "Execute two tasks in sequence" }], { id: "msg-user-1" }),
      message("2026-08-08T00:00:01Z", "assistant", [
        {
          type: "tool_use",
          id: "toolu_agent_seq_1",
          name: "Agent",
          input: { subagent_type: "Explore", prompt: "Task 1 prompt" },
        },
      ]),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:02Z",
        type: "user",
        message: {
          role: "user",
          content: [{ type: "tool_result", tool_use_id: "toolu_agent_seq_1", content: "Result 1" }],
        },
      }),
      message("2026-08-08T00:00:03Z", "assistant", [
        {
          type: "tool_use",
          id: "toolu_agent_seq_2",
          name: "Agent",
          input: { subagent_type: "Plan", prompt: "Task 2 prompt" },
        },
      ]),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:04Z",
        type: "user",
        message: {
          role: "user",
          content: [{ type: "tool_result", tool_use_id: "toolu_agent_seq_2", content: "Result 2" }],
        },
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1, "连续两次派发仍然只有 1 个父轮次");
    assert.equal(session.turns.filter((turn) => turn.turn_kind).length, 0, "不得再产出伪轮次");

    const anchors = session.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(anchors.length, 2);
    const childIds = anchors.map((part) => JSON.parse(part.metadata_json).child_external_id);
    assert.deepEqual(childIds, [
      "session:subagent:toolu_agent_seq_1",
      "session:subagent:toolu_agent_seq_2",
    ]);
    assert.match(anchors[0].text, /\[汇报结论\] Result 1/);
    assert.match(anchors[1].text, /\[汇报结论\] Result 2/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps an interrupted dispatch anchor inside its own parent turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-interrupt-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session.jsonl");
    writeFileSync(sessionFile, [
      message("2026-08-08T00:00:00Z", "user", [{ type: "text", text: "Start long subagent" }], { id: "msg-user-1" }),
      message("2026-08-08T00:00:01Z", "assistant", [
        {
          type: "tool_use",
          id: "toolu_agent_interrupted",
          name: "Agent",
          input: { subagent_type: "Explore", prompt: "Long running search" },
        },
      ]),
      // 用户在工具结果返回前打断
      message("2026-08-08T00:00:05Z", "user", [{ type: "text", text: "Stop, do this instead" }], { id: "msg-user-2" }),
      message("2026-08-08T00:00:06Z", "assistant", [{ type: "text", text: "Understood, stopped." }]),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 2);
    assert.equal(session.turns[0].user_text, "Start long subagent");
    assert.equal(session.turns[1].user_text, "Stop, do this instead");
    assert.equal(session.turns[1].turn_kind, undefined, "打断后的新提问是正常轮次，不是续接伪轮次");
    assert.equal(session.turns[1].parent_turn_id, undefined);

    const anchor = session.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "被打断的派发仍要留下锚点");
    assert.equal(JSON.parse(anchor.metadata_json).child_external_id, "session:subagent:toolu_agent_interrupted");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code multi-turn session keeps the second question at turn index 1", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-multiturn-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session.jsonl");
    writeFileSync(sessionFile, [
      message("2026-08-08T00:00:00Z", "user", [{ type: "text", text: "Question 1: Fix bug" }], { id: "msg-user-1" }),
      message("2026-08-08T00:00:01Z", "assistant", [
        {
          type: "tool_use",
          id: "toolu_agent_q1",
          name: "Agent",
          input: { subagent_type: "Explore", prompt: "Subtask prompt" },
        },
      ]),
      JSON.stringify({
        timestamp: "2026-08-08T00:00:02Z",
        type: "user",
        message: {
          role: "user",
          content: [{ type: "tool_result", tool_use_id: "toolu_agent_q1", content: "Done" }],
        },
      }),
      message("2026-08-08T00:00:03Z", "assistant", [{ type: "text", text: "Question 1 complete" }]),
      message("2026-08-08T00:05:00Z", "user", [{ type: "text", text: "Question 2: What is the weather in Tokyo?" }], { id: "msg-user-2" }),
      message("2026-08-08T00:05:01Z", "assistant", [{ type: "text", text: "Tokyo is sunny." }]),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 2, "两次真实提问必须是两个物理轮次");
    const q2Turn = session.turns[1];
    assert.equal(q2Turn.turn_index, 1, "子代理派发不得让后续人类提问的轮次号偏移");
    assert.equal(q2Turn.user_text, "Question 2: What is the weather in Tokyo?");
    assert.equal(q2Turn.turn_kind, undefined);
    assert.equal(q2Turn.parent_turn_id, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code attaches Turn usage to the enclosing read_session turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-usage-single-"));
  try {
    const sessionFile = path.join(fixtureRoot, "claude-session-1.jsonl");
    writeFileSync(
      sessionFile,
      [
        message("2026-10-30T04:00:00Z", "user", [{ type: "text", text: "Explain rust ownership" }]),
        JSON.stringify({
          timestamp: "2026-10-30T04:00:02.123Z",
          type: "assistant",
          message: {
            role: "assistant",
            model: "claude-3-7-sonnet-20250219",
            content: [{ type: "text", text: "Rust ownership ensures memory safety..." }],
            usage: {
              input_tokens: 120,
              output_tokens: 65,
              cache_read_input_tokens: 40,
              cache_creation_input_tokens: 15,
              reasoning_tokens: 25,
            },
          },
        }),
      ].join("\n")
    );

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];
    assert.equal(turn.model, "claude-3-7-sonnet-20250219");
    assert.deepEqual(turn.usage, {
      input_tokens: 120,
      output_tokens: 65,
      cache_read_tokens: 40,
      cache_write_tokens: 15,
      reasoning_tokens: 25,
      provider: "anthropic",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code accumulates multi-step tool calls and thinking tokens in one Turn usage", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-usage-multi-step-"));
  try {
    const sessionFile = path.join(fixtureRoot, "claude-multi-step.jsonl");
    writeFileSync(
      sessionFile,
      [
        message("2026-10-30T04:10:00Z", "user", [{ type: "text", text: "Refactor database query" }]),
        JSON.stringify({
          timestamp: "2026-10-30T04:10:01.500Z",
          type: "assistant",
          message: {
            role: "assistant",
            model: "claude-3-7-sonnet-20250219",
            content: [{ type: "tool_use", id: "tool-read", name: "Read", input: { file_path: "db.ts" } }],
            usage: {
              input_tokens: 100,
              output_tokens: 30,
              cache_read_input_tokens: 10,
              cache_creation_input_tokens: 5,
              reasoning_tokens: 15,
            },
          },
        }),
        JSON.stringify({
          timestamp: "2026-10-30T04:10:02.000Z",
          type: "user",
          message: {
            role: "user",
            content: [{ type: "tool_result", tool_use_id: "tool-read", content: "export function query() {}" }],
          },
        }),
        JSON.stringify({
          timestamp: "2026-10-30T04:10:05.800Z",
          type: "assistant",
          message: {
            role: "assistant",
            model: "claude-3-7-sonnet-20250219",
            content: [{ type: "text", text: "Refactoring complete." }],
            usage: {
              input_tokens: 150,
              output_tokens: 40,
              cache_read_input_tokens: 20,
              cache_creation_input_tokens: 0,
              reasoning_tokens: 10,
            },
          },
        }),
      ].join("\n")
    );

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1);
    assert.deepEqual(session.turns[0].usage, {
      input_tokens: 250,
      output_tokens: 70,
      cache_read_tokens: 30,
      cache_write_tokens: 5,
      reasoning_tokens: 25,
      provider: "anthropic",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps per-turn usage for cross-day multi-turn sessions", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-usage-cross-day-"));
  try {
    const sessionFile = path.join(fixtureRoot, "claude-cross-day.jsonl");
    writeFileSync(
      sessionFile,
      [
        message("2026-10-28T10:00:00Z", "user", [{ type: "text", text: "Day 1 query" }]),
        JSON.stringify({
          timestamp: "2026-10-28T10:00:01.100Z",
          type: "assistant",
          message: {
            role: "assistant",
            content: [{ type: "text", text: "Day 1 answer" }],
            usage: { input_tokens: 50, output_tokens: 25 },
          },
        }),
        message("2026-10-29T11:00:00Z", "user", [{ type: "text", text: "Day 2 query" }]),
        JSON.stringify({
          timestamp: "2026-10-29T11:00:03.200Z",
          type: "assistant",
          message: {
            role: "assistant",
            content: [{ type: "text", text: "Day 2 answer" }],
            usage: { input_tokens: 60, output_tokens: 30 },
          },
        }),
      ].join("\n")
    );

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 2);
    assert.equal(session.turns[0].started_at, "2026-10-28T10:00:00Z");
    assert.equal(session.turns[0].usage.input_tokens, 50);
    assert.equal(session.turns[0].usage.output_tokens, 25);
    assert.equal(session.turns[1].started_at, "2026-10-29T11:00:00Z");
    assert.equal(session.turns[1].usage.input_tokens, 60);
    assert.equal(session.turns[1].usage.output_tokens, 30);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code omits usage on zero-token turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-usage-zero-token-"));
  try {
    const sessionFile = path.join(fixtureRoot, "claude-zero-token.jsonl");
    writeFileSync(
      sessionFile,
      [
        message("2026-10-30T05:00:00Z", "user", [{ type: "text", text: "Turn 0 has no tokens" }]),
        message("2026-10-30T05:00:01Z", "assistant", [{ type: "text", text: "No usage info" }]),
        message("2026-10-30T05:01:00Z", "user", [{ type: "text", text: "Turn 1 has real tokens" }]),
        JSON.stringify({
          timestamp: "2026-10-30T05:01:02.500Z",
          type: "assistant",
          message: {
            role: "assistant",
            content: [{ type: "text", text: "Here are tokens" }],
            usage: { input_tokens: 80, output_tokens: 40 },
          },
        }),
      ].join("\n")
    );

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 2);
    assert.equal("usage" in session.turns[0], false, "零 token 轮次不得输出 usage 字段");
    assert.equal(session.turns[1].usage.input_tokens, 80);
    assert.equal(session.turns[1].usage.output_tokens, 40);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code falls back to the default model only when a usage-bearing turn lacks one", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-usage-fallback-model-"));
  try {
    const sessionFile = path.join(fixtureRoot, "claude-fallback.jsonl");
    writeFileSync(
      sessionFile,
      [
        message("2026-10-30T06:00:00Z", "user", [{ type: "text", text: "Which model answered?" }]),
        JSON.stringify({
          timestamp: "2026-10-30T06:00:01Z",
          type: "assistant",
          message: {
            role: "assistant",
            content: [{ type: "text", text: "No model field" }],
            usage: { input_tokens: 10, output_tokens: 5 },
          },
        }),
      ].join("\n")
    );

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns[0].model, "claude-3-7-sonnet-20250219");
    assert.equal(session.turns[0].usage.provider, "anthropic");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code no longer dispatches the retired read_usage method", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-no-read-usage-"));
  try {
    writeFileSync(path.join(fixtureRoot, "only.jsonl"), [
      message("2026-10-30T07:00:00Z", "user", [{ type: "text", text: "hi" }]),
    ].join("\n"));

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_usage", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    const error = messages.find((entry) => entry.type === "error");
    assert.ok(error, "read_usage 应报不支持");
    assert.match(error.message, /unsupported method: read_usage/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code adapter is 100% self-contained when copied to an isolated temp directory", () => {
  const isolatedRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-isolated-"));
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-isolated-data-"));
  try {
    const isolatedAdapterDir = path.join(isolatedRoot, "claude-code-plugin");
    cpSync(path.join(repositoryRoot, "builtin-assets/adapters/claude-code"), isolatedAdapterDir, { recursive: true });
    const isolatedEntry = path.join(isolatedAdapterDir, "adapter.mjs");

    const parentSessionId = "isolated-parent";
    const parentFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentDir, { recursive: true });
    const agentFile = path.join(subagentDir, "agent-iso1.jsonl");
    const agentMetaFile = path.join(subagentDir, "agent-iso1.meta.json");

    writeFileSync(parentFile, [
      message("2026-11-26T00:00:00Z", "user", [{ type: "text", text: "Run isolated self-containment checks" }], {
        cwd: "/tmp/isolated-proj",
      }),
      JSON.stringify({
        timestamp: "2026-11-26T00:00:01Z",
        type: "assistant",
        message: {
          role: "assistant",
          model: "claude-sonnet-4-20250514",
          content: [
            { type: "thinking", thinking: "Inspecting isolated workspace state" },
            {
              type: "tool_use",
              id: "iso-bash-1",
              name: "Bash",
              input: { command: "git status", description: "Check status" },
            },
          ],
          usage: {
            input_tokens: 100,
            output_tokens: 40,
            cache_read_input_tokens: 20,
            cache_creation_input_tokens: 10,
            reasoning_tokens: 15,
          },
        },
      }),
      message("2026-11-26T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "iso-bash-1",
        content: "Process exited with code 0\nOutput:\non branch main",
      }]),
      message("2026-11-26T00:00:03Z", "assistant", [{
        type: "tool_use",
        id: "iso-edit-1",
        name: "Edit",
        input: { file_path: "/tmp/isolated-proj/src/app.ts", old_string: "a", new_string: "b" },
      }]),
      message("2026-11-26T00:00:04Z", "user", [{
        type: "tool_result",
        tool_use_id: "iso-edit-1",
        content: "Updated file",
      }], {
        toolUseResult: {
          filePath: "/tmp/isolated-proj/src/app.ts",
          structuredPatch: [{
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: ["-a", "+b"],
          }],
        },
      }),
      message("2026-11-26T00:00:05Z", "assistant", [{
        type: "tool_use",
        id: "iso-agent-1",
        name: "Agent",
        input: { description: "Verify subagent isolation", subagent_type: "worker" },
      }]),
      message("2026-11-26T00:00:06Z", "user", [{
        type: "tool_result",
        tool_use_id: "iso-agent-1",
        content: "Async agent launched",
      }]),
      JSON.stringify({
        timestamp: "2026-11-26T00:00:07Z",
        type: "assistant",
        message: {
          role: "assistant",
          model: "claude-sonnet-4-20250514",
          content: [{ type: "text", text: "All isolated checks passed." }],
          usage: {
            input_tokens: 20,
            output_tokens: 10,
            cache_read_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_tokens: 0,
          },
        },
      }),
    ].join("\n"));

    writeFileSync(agentMetaFile, JSON.stringify({
      toolUseId: "iso-agent-1",
      agentType: "worker",
      description: "Verify subagent isolation",
    }));

    writeFileSync(agentFile, [
      JSON.stringify({
        timestamp: "2026-11-26T00:00:05.500Z",
        sessionId: parentSessionId,
        type: "user",
        message: { role: "user", content: [{ type: "text", text: "Inspect isolated child task" }] },
      }),
      JSON.stringify({
        timestamp: "2026-11-26T00:00:06.500Z",
        sessionId: parentSessionId,
        type: "assistant",
        message: {
          role: "assistant",
          model: "claude-sonnet-4-20250514",
          content: [{ type: "text", text: "Child check complete." }],
        },
      }),
    ].join("\n"));

    const runIsolated = (payload) => {
      const result = spawnSync(process.execPath, [isolatedEntry], {
        cwd: isolatedRoot,
        encoding: "utf8",
        input: JSON.stringify(payload),
      });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.trim().split("\n").map((line) => JSON.parse(line));
    };

    // 1. probe
    const probeEvents = runIsolated({ method: "probe", source: { location: fixtureRoot }, params: {} });
    const probeComplete = probeEvents.find((ev) => ev.type === "complete");
    assert.equal(probeComplete?.item?.session_count, 0);

    // 2. list_sessions
    const listEvents = runIsolated({ method: "list_sessions", source: { location: fixtureRoot }, params: {} });
    const descriptorIds = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(descriptorIds.sort(), [parentSessionId, `${parentSessionId}:subagent:iso1`]);
    const listComplete = listEvents.find((ev) => ev.type === "complete");
    assert.equal(listComplete?.item?.snapshot_complete, true);

    // 3. read_session (directory + source_locator single-file check)
    const readEvents = runIsolated({ method: "read_session", source: { location: fixtureRoot }, params: {} });
    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    const parentSession = sessions.find((s) => s.external_id === parentSessionId);
    const childSession = sessions.find((s) => s.external_id === `${parentSessionId}:subagent:iso1`);
    assert.ok(parentSession, "parent session should be emitted");
    assert.ok(childSession, "child session should be emitted");
    assert.equal(parentSession.user_visible, true);
    assert.equal(parentSession.execution_origin, "user");
    assert.equal(childSession.user_visible, false);
    assert.equal(childSession.execution_origin, "subagent");

    const turn = parentSession.turns[0];
    assert.ok(turn.usage, "turn.usage should be populated");
    assert.equal(turn.usage.input_tokens, 120);
    assert.equal(turn.usage.output_tokens, 50);
    assert.equal(turn.usage.cache_read_tokens, 20);
    assert.equal(turn.usage.cache_write_tokens, 10);
    assert.equal(turn.usage.reasoning_tokens, 15);
    const reasoningPart = turn.parts.find((p) => p.content_card?.kind === "claude-code.reasoning");
    const commandPart = turn.parts.find((p) => p.content_card?.kind === "claude-code.command");
    const diffPart = turn.parts.find((p) => p.content_card?.kind === "claude-code.file-change");
    const answerPart = turn.parts.find((p) => p.content_card?.kind === "claude-code.answer");
    const subagentPart = turn.parts.find((p) => p.kind === "subagent");
    assert.ok(reasoningPart, "claude-code.reasoning part should exist");
    assert.ok(commandPart, "claude-code.command part should exist");
    assert.ok(diffPart, "claude-code.file-change part should exist");
    assert.ok(answerPart, "claude-code.answer part should exist");
    assert.ok(subagentPart, "subagent anchor part should exist");
    assert.equal(JSON.parse(subagentPart.metadata_json).child_external_id, `${parentSessionId}:subagent:iso1`);
    assert.equal(JSON.parse(commandPart.metadata_json).payload_policy_version, PAYLOAD_POLICY_VERSION);

    const locatorEvents = runIsolated({
      method: "read_session",
      source: { location: fixtureRoot },
      params: { source_locator: agentFile },
    });
    const locatorSessions = locatorEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.equal(locatorSessions.length, 1);
    assert.equal(locatorSessions[0].external_id, `${parentSessionId}:subagent:iso1`);

    // 4. project_command_parts
    const projEvents = runIsolated({
      method: "project_command_parts",
      params: { parts: [{ id: "p1", command: "git status", cwd: "/tmp/isolated-proj" }] },
    });
    const projItem = projEvents.find((ev) => ev.type === "item" && ev.item?.kind === "command_projection");
    const projComplete = projEvents.find((ev) => ev.type === "complete");
    assert.ok(projItem, "command_projection item should be emitted");
    assert.ok(
      typeof projComplete?.item?.projector_version === "string" && projComplete.item.projector_version.length > 0,
      "projector_version should be non-empty",
    );
  } finally {
    rmSync(isolatedRoot, { force: true, recursive: true });
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});


function message(timestamp, role, content, extra = {}) {
  return JSON.stringify({ timestamp, type: role, message: { role, content }, ...extra });
}

function readFixtureSession(fixtureRoot) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({ method: "read_session", source: { location: fixtureRoot }, params: {} }),
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
  const session = messages.find((entry) => entry.type === "item")?.item?.session;
  assert.ok(session);
  return session;
}

test("Claude Code classifies system prompts, strips host envelopes, and keeps subagent briefs neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-system-prompts-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-classify.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{
        type: "text",
        text: "请帮我检查 <div>example</div> 这段写法是否合法",
      }]),
      message("2026-08-05T00:00:01Z", "assistant", [{ type: "text", text: "写法合法。" }]),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "text",
        text: "<system-reminder>Repository context only.</system-reminder>\n\n重构同步管线。",
      }]),
      message("2026-08-05T00:00:03Z", "assistant", [{ type: "text", text: "同步管线已重构。" }]),
      message("2026-08-05T00:00:04Z", "user", [{
        type: "text",
        text: "<task-notification>\n<summary>Rust Option<String> & Map<string, number> passed</summary>\n<status>completed</status>\n</task-notification>",
      }]),
      message("2026-08-05T00:00:05Z", "user", [{
        type: "text",
        text: "帮我查 <user_request>示例</user_request> 在哪剥壳",
      }]),
      message("2026-08-05T00:00:06Z", "assistant", [{ type: "text", text: "在 domain/prompt-classification.mjs。" }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 3, "无实质回答的系统回调不得占独立空系统轮");

    assert.match(session.turns[0].user_text, /<div>example<\/div>/);
    assert.equal(session.turns[0].prompt_kind, undefined, "普通 XML 代码示例不得被判为系统轮");

    assert.equal(session.turns[1].user_text, "重构同步管线。", "夹心壳必须只保留干净正文");
    assert.equal(session.turns[1].prompt_kind, undefined);
    const envelope = session.turns[1].parts.find((part) => part.content_card?.kind === "prompt_envelope");
    assert.ok(envelope, "剥离出的宿主上下文必须落成折叠卡片");
    assert.match(envelope.text, /<system-reminder>/);
    const absorbedNotification = session.turns[1].parts.find((part) => part.content_card?.kind === "claude-code.ambient"
      && /Rust Option/.test(part.text ?? ""));
    assert.ok(absorbedNotification, "无 tool-use-id 的 task-notification 必须吸收进当前活跃轮");
    assert.equal(session.turns.some((turn) => turn.prompt_kind === "system"), false);

    assert.equal(session.turns[2].user_text, "帮我查 <user_request>示例</user_request> 在哪剥壳");
    assert.equal(session.turns[2].prompt_kind, undefined);
    assert.ok(!session.turns[2].parts.some((part) => part.content_card?.kind === "prompt_envelope"));

    const subagentRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-subagent-neutral-"));
    const parentFile = path.join(subagentRoot, "session-parent.jsonl");
    writeFileSync(parentFile, message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "派发子代理" }]));
    const subagentsDir = path.join(subagentRoot, "session-parent", "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    writeFileSync(path.join(subagentsDir, "agent-neutral.jsonl"), [
      message("2026-08-05T00:00:01Z", "user", [{
        type: "text",
        text: "<task-notification>delegation brief</task-notification>",
      }]),
      message("2026-08-05T00:00:02Z", "assistant", [{ type: "text", text: "子代理执行完成。" }]),
    ].join("\n"));

    const subagentResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: subagentRoot }, params: {} }),
    });
    assert.equal(subagentResult.status, 0, subagentResult.stderr);
    const subagentSessions = subagentResult.stdout.trim().split("\n")
      .map((line) => JSON.parse(line))
      .filter((entry) => entry.type === "item" && entry.item?.session)
      .map((entry) => entry.item.session);
    const child = subagentSessions.find((entry) => entry.execution_origin === "subagent");
    assert.ok(child, "必须产出子代理会话");
    assert.equal(child.turns[0].prompt_kind, undefined, "子代理委派 Prompt 永不为系统轮");
    assert.equal(child.turns[0].prompt_tag, undefined);
    rmSync(subagentRoot, { force: true, recursive: true });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code compacts consecutive Read, Grep, and safe piped Bash into one ambient part while isolating failures", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-ambient-batch-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-ambient-batch.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "排查代码与搜索" }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:01Z", "assistant", [{
        type: "tool_use",
        id: "cc-read-1",
        name: "Read",
        input: { file_path: "/tmp/project/src/a.ts", offset: 1, limit: 20 },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:02Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-read-1",
        content: "const a = 1;",
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:03Z", "assistant", [{
        type: "tool_use",
        id: "cc-grep-2",
        name: "Grep",
        input: { pattern: "turn_kind", path: "/tmp/project/src" },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:04Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-grep-2",
        content: "src/a.ts:1:turn_kind",
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:05Z", "assistant", [{
        type: "tool_use",
        id: "cc-bash-3",
        name: "Bash",
        input: { command: 'rg -n "foo" src 2>/dev/null | head -n 40', description: "Search foo" },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:06Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-bash-3",
        content: "src/b.ts:2:foo",
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:07Z", "assistant", [{
        type: "tool_use",
        id: "cc-read-fail",
        name: "Read",
        input: { file_path: "/tmp/project/src/missing.ts" },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:08Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-read-fail",
        content: "ENOENT: no such file",
        is_error: true,
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:09Z", "assistant", [{
        type: "tool_use",
        id: "cc-edit-1",
        name: "Edit",
        input: { file_path: "/tmp/project/src/a.ts", old_string: "1", new_string: "2" },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:10Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-edit-1",
        content: "Updated",
      }], {
        cwd: "/tmp/project",
        toolUseResult: {
          filePath: "/tmp/project/src/a.ts",
          structuredPatch: [{
            oldStart: 1,
            oldLines: 1,
            newStart: 1,
            newLines: 1,
            lines: ["-1", "+2"],
          }],
        },
      }),
      message("2026-08-05T00:00:11Z", "assistant", [{
        type: "tool_use",
        id: "cc-read-4",
        name: "Read",
        input: { file_path: "/tmp/project/src/b.ts" },
      }], { cwd: "/tmp/project" }),
      message("2026-08-05T00:00:12Z", "user", [{
        type: "tool_result",
        tool_use_id: "cc-read-4",
        content: "const b = 2;",
      }], { cwd: "/tmp/project" }),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    const parts = session.turns[0].parts;
    const ambientParts = parts.filter((part) => part.content_card?.kind === "claude-code.ambient");
    assert.equal(ambientParts.length, 3);

    const firstBatch = ambientParts[0];
    assert.deepEqual(firstBatch.text.split("\n"), [
      "Read /tmp/project/src/a.ts#L1-20",
      'Search "turn_kind" @ /tmp/project/src',
      'Search "foo" @ /tmp/project/src',
    ]);
    assert.equal(JSON.parse(firstBatch.metadata_json).batch_count, 3);

    const failedCall = parts.find(
      (part) => part.source_execution_id === "cc-read-fail" && part.content_card?.kind === "claude-code.ambient"
    );
    const failedResult = parts.find(
      (part) => part.source_execution_id === "cc-read-fail" && part.content_card?.kind === "claude-code.result"
    );
    assert.ok(failedCall, "failed Read ambient call should remain isolated");
    assert.equal(failedCall.text, "Read /tmp/project/src/missing.ts");
    assert.ok(failedResult, "failed Read result must be preserved");
    assert.equal(failedResult.status, "failed");
    assert.equal(failedResult.text, "ENOENT: no such file");

    assert.ok(parts.some((part) => part.content_card?.kind === "claude-code.file-change"));
    assert.equal(ambientParts[2].text, "Read /tmp/project/src/b.ts");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code drops local command noise, absorbs top-level isMeta and interrupts, and routes task notifications by tool source", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-wire-routing-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-wire.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "/provider" }]),
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "<command-name>/exit</command-name><local-command-stdout>bye</local-command-stdout>" }]),
      message("2026-08-05T00:00:01Z", "user", [{ type: "text", text: "请启动后台任务与子代理" }]),
      message("2026-08-05T00:00:02Z", "user", [{ type: "text", text: "meta context from wire" }], { isMeta: true }),
      message("2026-08-05T00:00:03Z", "assistant", [
        { type: "tool_use", id: "toolu_bg", name: "Bash", input: { command: "sleep 1" } },
        { type: "tool_use", id: "toolu_agent", name: "Agent", input: { description: "审计模块", subagent_type: "res-1" } },
      ]),
      message("2026-08-05T00:00:04Z", "user", [{
        type: "text",
        text: "<task-notification><tool-use-id>toolu_bg</tool-use-id><summary>Background task completed.</summary></task-notification>",
      }]),
      message("2026-08-05T00:00:05Z", "user", [{
        type: "text",
        text: "<task-notification><tool-use-id>toolu_agent</tool-use-id><summary>子代理审计完成</summary></task-notification>",
      }]),
      message("2026-08-05T00:00:06Z", "user", [{ type: "text", text: "[Request interrupted by user]" }]),
      message("2026-08-05T00:00:07Z", "assistant", [{ type: "text", text: "全部处理完毕。" }]),
      message("2026-08-05T00:00:08Z", "user", [{ type: "text", text: "第二个问题" }]),
      message("2026-08-05T00:00:09Z", "assistant", [{ type: "text", text: "第二个回答。" }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 2, "local commands/meta/notifications/interrupt must never split human turns");
    const [first] = session.turns;
    assert.equal(first.user_text, "请启动后台任务与子代理");

    const ambientParts = first.parts.filter((part) => part.content_card?.kind === "claude-code.ambient");
    const metaPart = ambientParts.find((part) => JSON.parse(part.metadata_json).isMeta === true);
    assert.ok(metaPart, "top-level isMeta wire record must be absorbed as ambient process card");
    const bgPart = ambientParts.find((part) => /Background task completed/.test(part.text));
    assert.ok(bgPart, "non-subagent task-notification must degrade into ambient card");
    assert.match(bgPart.text, /Tool execution interrupted|Request interrupted by user/);
    assert.ok(ambientParts.some((part) => /Request interrupted by user/.test(part.text)),
      "interrupt frame must be absorbed into active turn instead of opening a new turn");

    const anchor = first.parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "Agent tool call must create subagent anchor");
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.status, "completed");
    assert.match(anchorMeta.report_summary ?? "", /子代理审计完成/);
    assert.equal(first.parts.some((part) => part.prompt_kind === "system"), false);
    assert.ok(first.parts.some((part) => part.content_card?.kind === "claude-code.answer" && /全部处理完毕/.test(part.text)));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code drops /provider and /exit local command prefixes from the declarative profile", () => {
  for (const text of ["/provider", "  /PROVIDER  ", "/provider\n", "/Provider foo bar", "/exit", "\t/EXIT now"]) {
    const classification = classifyPromptText(text);
    assert.equal(classification.dropped, true, `expected dropped for ${JSON.stringify(text)}`);
    assert.equal(classification.disposition, "Drop");
    assert.equal(classification.plane, "harness");
  }
  for (const text of ["/providerx", "ask about /provider", "/exiting", "请解释 /exit 的用途"]) {
    assert.equal(classifyPromptText(text).dropped, false, `expected kept for ${JSON.stringify(text)}`);
  }

  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-local-command-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-local-command.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "/provider" }]),
      message("2026-08-05T00:00:01Z", "assistant", [{ type: "text", text: "provider unchanged" }]),
      message("2026-08-05T00:00:02Z", "user", [{ type: "text", text: "/exit" }]),
      message("2026-08-05T00:00:03Z", "assistant", [{ type: "text", text: "bye" }]),
      message("2026-08-05T00:00:04Z", "user", [{ type: "text", text: "真实人类问题" }]),
      message("2026-08-05T00:00:05Z", "assistant", [{ type: "text", text: "真实回答" }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1);
    assert.equal(session.turns[0].user_text, "真实人类问题");
    for (const turn of session.turns) {
      assert.ok(!/^\s*\/(?:provider|exit)(?:\s|$)/i.test(turn.user_text ?? ""), `local command leaked as human turn: ${turn.user_text}`);
    }
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code keeps leading protocol context, absorbs context-only frames, and only retains system callbacks with substantive output", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-leading-context-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-leading.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "<system-reminder>leading context</system-reminder>" }]),
      message("2026-08-05T00:00:00Z", "user", [{ type: "text", text: "leading meta note" }], { isMeta: true }),
      message("2026-08-05T00:00:01Z", "user", [{ type: "text", text: "第一个真实问题" }]),
      message("2026-08-05T00:00:02Z", "assistant", [{ type: "text", text: "第一个回答" }]),
      message("2026-08-05T00:00:03Z", "user", [{ type: "text", text: "<system-reminder>mid context only</system-reminder>" }]),
      message("2026-08-05T00:00:04Z", "user", [{ type: "text", text: "<system_message>系统触发</system_message>" }]),
      message("2026-08-05T00:00:05Z", "assistant", [{ type: "text", text: "系统触发的回答" }]),
      message("2026-08-05T00:00:06Z", "user", [{ type: "text", text: "第二个真实问题" }]),
      message("2026-08-05T00:00:07Z", "assistant", [{ type: "text", text: "第二个回答" }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 3, "leading/mid context must not create empty system turns");
    const first = session.turns[0];
    assert.equal(first.user_text, "第一个真实问题");
    const ambient = first.parts.filter((part) => part.content_card?.kind === "claude-code.ambient");
    const leadingBatch = ambient.find((part) => /leading context/.test(part.text ?? ""));
    assert.ok(leadingBatch, "leading system context must attach to first human turn");
    assert.ok(/leading context[\s\S]*leading meta note/.test(leadingBatch.text ?? ""),
      "leading protocol frames must be preserved in original order without dropping isMeta");
    assert.equal(JSON.parse(leadingBatch.metadata_json).batch_count, 2);
    assert.ok(ambient.some((part) => /mid context only/.test(part.text ?? "")), "mid context-only frame must absorb into active turn");

    assert.equal(session.turns[1].prompt_kind, "system");
    assert.equal(session.turns[1].prompt_tag, "system_message");
    assert.ok(session.turns[1].parts.some((part) => /系统触发的回答/.test(part.text ?? "")),
      "system callback with substantive answer must be retained");
    assert.equal(session.turns[2].user_text, "第二个真实问题");
    assert.equal(session.turns.filter((turn) => turn.prompt_kind === "system").length, 1);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Claude Code still backfills Agent subagent anchor when task-notification carries isSynthetic=true", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-claude-syn-notify-"));
  try {
    const sessionPath = path.join(fixtureRoot, "session-syn-notify.jsonl");
    writeFileSync(sessionPath, [
      message("2026-08-05T00:00:01Z", "user", [{ type: "text", text: "派发审查子代理" }]),
      message("2026-08-05T00:00:02Z", "assistant", [
        { type: "tool_use", id: "toolu_syn_agent", name: "Agent", input: { description: "审查权限", subagent_type: "reviewer" } },
      ]),
      message("2026-08-05T00:00:03Z", "user", [{
        type: "text",
        text: "<task-notification><tool-use-id>toolu_syn_agent</tool-use-id><summary>权限审查通过</summary></task-notification>",
      }], { isSynthetic: true }),
      message("2026-08-05T00:00:04Z", "assistant", [{ type: "text", text: "收到审查结论。" }]),
    ].join("\n"));

    const session = readFixtureSession(fixtureRoot);
    assert.equal(session.turns.length, 1);
    const anchor = session.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.status, "completed");
    assert.match(anchorMeta.report_summary ?? "", /权限审查通过/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});
