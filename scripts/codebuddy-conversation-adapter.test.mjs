import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";
import { PAYLOAD_POLICY_VERSION } from "../builtin-assets/adapters/codebuddy/payload-policy.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/codebuddy/adapter.mjs");

function readFixtureSession(filePath) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({ method: "read_session", source: { location: filePath }, params: {} }),
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
  const session = messages.find((message) => message.type === "item")?.item?.session;
  assert.ok(session, `session not found in messages: ${result.stdout}`);
  return session;
}

function readFixtureSessions(filePath, sourceLocation = filePath) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({ method: "read_session", source: { location: sourceLocation }, params: { source_locator: filePath } }),
  });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter((message) => message.type === "item" && message.item?.session)
    .map((message) => message.item.session);
}

function anchorPartsOf(session) {
  return session.turns.flatMap((turn) => (turn.parts ?? []).filter((part) => part.kind === "subagent"));
}

test("CodeBuddy parses Bash command and extracts clean output with exitCode", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-bash-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-1.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Run cargo build" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-1",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Bash",
        callId: "call_bash_1",
        arguments: { command: "cargo build --bin demo", description: "Build demo binary" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-1",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Bash",
        callId: "call_bash_1",
        status: "completed",
        output: {
          type: "text",
          text: "Command: cargo build --bin demo\nStdout: (empty)\nStderr: error[E0425]: cannot find value `x` in this scope\nExit Code: 1",
        },
        providerData: {
          toolResult: {
            rawResponse: {
              exitCode: 1,
            },
          },
        },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns[0].parts.length, 3); // User, Command, Result

    const cmdPart = session.turns[0].parts[1];
    const resPart = session.turns[0].parts[2];

    assert.equal(cmdPart.kind, "command");
    assert.equal(cmdPart.content_card?.kind, "codebuddy.command");
    assert.equal(cmdPart.command, "cargo build --bin demo");

    assert.equal(resPart.kind, "tool");
    assert.equal(resPart.content_card?.kind, "codebuddy.result");
    assert.equal(resPart.content_card?.renderer, "terminal_output");
    assert.equal(resPart.exit_code, 1);
    assert.equal(resPart.status, "failed");
    assert.match(resPart.text, /cannot find value `x`/);
    assert.doesNotMatch(resPart.text, /^Command:/);
    assert.equal(resPart.source_execution_id, "call_bash_1");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy reconstructs concrete unified diff from Write tool call", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-write-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-write.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Create config file" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-w",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Write",
        callId: "call_write_1",
        arguments: {
          path: "/project/config.json",
          content: '{\n  "mode": "dev"\n}',
        },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-w",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Write",
        callId: "call_write_1",
        status: "completed",
        output: { type: "text", text: "File created successfully" },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const fileChange = session.turns[0].parts.find((p) => p.kind === "file_change");
    assert.ok(fileChange, "file_change part should exist");
    assert.equal(fileChange.content_card?.kind, "codebuddy.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/project\/config\.json b\/project\/config\.json/m);
    assert.match(fileChange.text, /\+\s*"mode": "dev"/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy reconstructs concrete unified diff from Edit tool call", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-edit-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-edit.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Edit config" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-e",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Edit",
        callId: "call_edit_1",
        arguments: {
          path: "/project/config.json",
          old_string: '"mode": "dev"',
          new_string: '"mode": "prod"',
        },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-e",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Edit",
        callId: "call_edit_1",
        status: "completed",
        output: { type: "text", text: "File updated successfully" },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const fileChange = session.turns[0].parts.find((p) => p.kind === "file_change");
    assert.ok(fileChange, "file_change part should exist");
    assert.equal(fileChange.content_card?.kind, "codebuddy.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/project\/config\.json b\/project\/config\.json/m);
    assert.match(fileChange.text, /-"mode": "dev"/);
    assert.match(fileChange.text, /\+"mode": "prod"/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy marks Read, Grep, Glob with ambient signal", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-ambient-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-ambient.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Inspect codebase" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-read",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Read",
        callId: "call_read_1",
        arguments: { path: "/project/README.md" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-read",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Read",
        callId: "call_read_1",
        status: "completed",
        output: { type: "text", text: "# Project Readme\nline 2" },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const ambientParts = session.turns[0].parts.filter(
      (part) => part.content_card?.kind === "codebuddy.ambient"
    );
    assert.equal(ambientParts.length, 1);
    const ambientPart = ambientParts[0];
    assert.equal(ambientPart.text, "Read /project/README.md");
    assert.equal(ambientPart.content_card.semantic_role, "ambient");
    assert.equal(ambientPart.content_card.renderer, "compact_action");
    assert.equal(
      session.turns[0].parts.some(
        (part) =>
          part.source_execution_id === ambientPart.source_execution_id &&
          part.content_card?.kind === "codebuddy.result"
      ),
      false
    );

    const ambientMeta = JSON.parse(ambientPart.metadata_json);
    assert.equal(ambientMeta.signal, "ambient");
    assert.equal(ambientMeta.execution_kind, "read");
    assert.equal(ambientMeta.file_path, "/project/README.md");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy links Agent tool call to subagent child session and discovers subagent", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-subagent-"));
  try {
    const parentSessionId = "session-main";
    const subagentId = "agent-explore-123";

    // Create session directories
    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    const subagentFile = path.join(subagentsDir, `${subagentId}.jsonl`);

    // Write subagent session
    writeFileSync(subagentFile, [
      JSON.stringify({
        id: "sub-msg-1",
        timestamp: 1791000001500,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "摸底架构设计与实现" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "sub-msg-2",
        timestamp: 1791000002000,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "已完成架构摸底。" }],
        cwd: "/project",
      }),
    ].join("\n"));

    // Write main session
    writeFileSync(mainSessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "派发子代理探索" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-agent",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_1",
        arguments: {
          description: "摸底架构设计与实现",
          prompt: "摸底架构设计与实现",
          subagent_type: "Explore",
        },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-agent",
        timestamp: 1791000003000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_1",
        status: "completed",
        output: { type: "text", text: "已完成架构摸底报告" },
        cwd: "/project",
      }),
    ].join("\n"));

    // 1. 父会话：一次人类提问 = 1 个完整 Turn，派发处只有锚点 Part
    const sessions = readFixtureSessions(mainSessionFile);
    assert.equal(sessions.length, 2, "一个父会话 + 一个独立子代理会话");
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    assert.ok(parent);
    assert.equal(parent.user_visible, true);
    assert.equal(parent.turns.length, 1, "派发子代理不得切分父轮次");
    assert.ok(parent.turns.every((turn) => turn.turn_kind === undefined));

    const anchors = anchorPartsOf(parent);
    assert.equal(anchors.length, 1);
    assert.equal(anchors[0].source_execution_id, "call_agent_1");
    assert.ok(!("content_card" in anchors[0]), "锚点不得携带 content_card");
    assert.match(anchors[0].text, /^\[委派任务\] /);
    assert.match(anchors[0].text, /\[汇报结论\] 已完成架构摸底/);
    const meta = JSON.parse(anchors[0].metadata_json);
    assert.equal(meta.child_external_id, `${parentSessionId}:subagent:${subagentId}`);
    assert.equal(meta.agent_role, "Explore");
    assert.equal(meta.title, "摸底架构设计与实现");
    assert.equal(meta.status, "completed");
    assert.equal(meta.spawn_anchor, "call_agent_1");
    assert.equal(meta.report_summary, "已完成架构摸底。");

    // 2. 子会话：独立、隐藏、带父子溯源元数据
    const child = sessions.find((entry) => entry.external_id === `${parentSessionId}:subagent:${subagentId}`);
    assert.ok(child);
    assert.equal(child.user_visible, false);
    assert.equal(child.execution_origin, "subagent");
    assert.match(child.title, /子代理/);
    assert.equal(child.turns.length, 1, "子会话 #T1 承载全量委派 Prompt 与最终汇报");
    assert.equal(child.turns[0].user_text, "摸底架构设计与实现");
    assert.ok(child.turns[0].parts.some((part) => part.role === "assistant" && part.text?.includes("已完成架构摸底")));
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.parent_external_id, parentSessionId);
    assert.equal(purpose.parent_turn_index, 0);
    assert.equal(purpose.agent_role, "Explore");
    assert.equal(purpose.spawn_anchor, "call_agent_1");

    // 3. 单独读取子代理文件同样产出隐藏子会话
    const standalone = readFixtureSession(subagentFile);
    assert.equal(standalone.external_id, `${parentSessionId}:subagent:${subagentId}`);
    assert.equal(standalone.execution_origin, "subagent");
    assert.equal(standalone.user_visible, false);

    // 4. list_sessions 必须列出子代理描述符，否则增量同步会把它误判为源已消失
    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(listResult.status, 0);
    const ids = listResult.stdout
      .trim()
      .split("\n")
      .map((l) => JSON.parse(l))
      .filter((m) => m.type === "item")
      .map((m) => m.item.external_id)
      .sort();
    assert.deepEqual(ids, [parentSessionId, `${parentSessionId}:subagent:${subagentId}`].sort());
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy keeps the main agent continuation inside the same parent turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-cont-"));
  try {
    const parentSessionId = "session-cont-main";
    const subagentId = "agent-arch-explore";

    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    const subagentFile = path.join(subagentsDir, `${subagentId}.jsonl`);

    writeFileSync(subagentFile, [
      JSON.stringify({
        id: "sub-1",
        timestamp: 1791000001200,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "调研微服务划分" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "sub-2",
        timestamp: 1791000001800,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "微服务划分方案：按DDD领域拆分。" }],
        cwd: "/project",
      }),
    ].join("\n"));

    writeFileSync(mainSessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "请协助设计微服务架构" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-agent",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_sub_1",
        arguments: {
          description: "调研微服务划分",
          prompt: "调研微服务划分",
          subagent_type: "ArchitectureExpert",
        },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-agent",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_sub_1",
        status: "completed",
        output: { type: "text", text: "子代理微服务调研完成" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "msg-2",
        timestamp: 1791000003000,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "综合子代理调研结论，建议采用4个核心领域服务。" }],
        cwd: "/project",
      }),
    ].join("\n"));

    const sessions = readFixtureSessions(mainSessionFile);
    assert.equal(sessions.length, 2, "父会话 + 一个独立子会话");
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    const child = sessions.find((entry) => entry.external_id === `${parentSessionId}:subagent:${subagentId}`);
    assert.ok(parent);
    assert.ok(child);

    assert.equal(parent.turns.length, 1, "子代理返回后主代理的动作必须留在同一个父轮次");
    const turn = parent.turns[0];
    assert.equal(turn.external_id, "msg-1");
    assert.equal(turn.user_text, "请协助设计微服务架构");
    assert.equal(turn.turn_kind, undefined);
    assert.equal(turn.parent_turn_id, undefined);
    assert.ok(
      turn.parts.some((part) => part.text?.includes("综合子代理调研结论")),
      "主代理的最终回答不能再被切到续接伪轮次里",
    );

    const anchors = anchorPartsOf(parent);
    assert.equal(anchors.length, 1);
    const meta = JSON.parse(anchors[0].metadata_json);
    assert.equal(meta.child_external_id, `${parentSessionId}:subagent:${subagentId}`);
    assert.equal(meta.agent_role, "ArchitectureExpert");
    assert.match(anchors[0].text, /\[汇报结论\] 微服务划分方案/);

    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].user_text, "调研微服务划分");
    assert.ok(child.turns[0].parts.some((part) => part.text?.includes("微服务划分方案")));
    assert.equal(JSON.parse(child.execution_purpose).parent_turn_index, 0);
    assert.ok(sessions.every((entry) => entry.turns.every((item) => item.turn_kind === undefined)));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy parses assistant message with output_text as Markdown answer card", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-output-text-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-output-text.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "如何设计架构？" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-1",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Read",
        callId: "call_read_1",
        arguments: { path: "/project/ARCHITECTURE.md" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-1",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Read",
        callId: "call_read_1",
        status: "completed",
        output: { type: "text", text: "# Architecture" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "asst-1",
        timestamp: 1791000003000,
        type: "message",
        role: "assistant",
        status: "completed",
        content: [
          {
            type: "output_text",
            text: "## 架构设计建议\n\n1. 采用分层解耦架构；\n2. 保持领域层纯粹。\n\n**总结**：零入侵收口。",
          },
        ],
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];

    // Verify last part is assistant Markdown answer, NOT trapped in tool result
    const lastPart = turn.parts.at(-1);
    assert.equal(lastPart.role, "assistant");
    assert.equal(lastPart.kind, "text");
    assert.equal(lastPart.content_card?.kind, "codebuddy.answer");
    assert.equal(lastPart.content_card?.renderer, "markdown");
    assert.match(lastPart.text, /## 架构设计建议/);
    assert.match(lastPart.text, /\*\*总结\*\*：零入侵收口。/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy parses standalone reasoning entry and extracts thinking markdown", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-reasoning-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-reasoning.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "分析一下性能瓶颈" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "reason-1",
        timestamp: 1791000001000,
        type: "reasoning",
        content: [],
        rawContent: [{ type: "reasoning_text", text: "首先观察日志中的耗时瓶颈点，确定是否由大IO引起。" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "asst-1",
        timestamp: 1791000002000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "已完成性能分析。" }],
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const turn = session.turns[0];

    const reasoningPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.reasoning");
    assert.ok(reasoningPart, "reasoning part must exist");
    assert.equal(reasoningPart.role, "assistant");
    assert.equal(reasoningPart.content_card?.renderer, "markdown");
    assert.match(reasoningPart.text, /首先观察日志中的耗时瓶颈点/);

    const answerPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.answer");
    assert.ok(answerPart, "answer part must exist");
    assert.equal(answerPart.text, "已完成性能分析。");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy cleans present_files array output and tags ambient signal", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-present-files-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-present-files.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "生成报告" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-1",
        timestamp: 1791000001000,
        type: "function_call",
        name: "present_files",
        callId: "call_pf_1",
        arguments: { files: ["/project/report.md"] },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-1",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "present_files",
        callId: "call_pf_1",
        status: "completed",
        output: [
          {
            type: "input_text",
            text: JSON.stringify({
              type: "present_files_result",
              files: ["/project/report.md"],
              explanation: "完整报告已生成",
            }),
          },
        ],
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const turn = session.turns[0];
    const callPart = turn.parts[1];
    const resPart = turn.parts[2];

    const callMeta = JSON.parse(callPart.metadata_json);
    assert.equal(callMeta.signal, "ambient");
    assert.equal(callMeta.execution_kind, "read");

    const resMeta = JSON.parse(resPart.metadata_json);
    assert.equal(resMeta.signal, "ambient");
    assert.equal(resMeta.execution_kind, "read");
    assert.equal(resPart.content_card?.renderer, "plain");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy multi-turn session keeps subsequent question as standard user turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-multiturn-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-multi.jsonl");
    writeFileSync(sessionFile, [
      // Question 1
      JSON.stringify({
        id: "msg-q1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Question 1: Fix bug" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-agent-q1",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_q1",
        arguments: { prompt: "Subtask prompt", subagent_type: "Explore" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-agent-q1",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_q1",
        status: "completed",
        output: { type: "text", text: "Subtask complete" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "msg-ans-q1",
        timestamp: 1791000003000,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "Question 1 is fixed." }],
        cwd: "/project",
      }),
      // Question 2
      JSON.stringify({
        id: "msg-q2",
        timestamp: 1791000010000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Question 2: What is the weather today in Tokyo?" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "msg-ans-q2",
        timestamp: 1791000011000,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "Tokyo is sunny." }],
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const q2Turn = session.turns.find((t) => t.user_text && t.user_text.includes("Question 2: What is the weather today in Tokyo?"));
    assert.ok(q2Turn, "Question 2 turn must exist");
    assert.equal(q2Turn.turn_kind, undefined, "Question 2 must NOT be marked as continuation");
    assert.equal(q2Turn.parent_turn_id, undefined, "Question 2 must NOT have parent_turn_id");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy keeps a non-empty anchor title when the subagent prompt is whitespace-only", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-ws-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-ws.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Run delegator" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-agent-ws",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_ws",
        arguments: { prompt: "   \t\n  ", subagent_type: "Explore" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-agent-ws",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_ws",
        status: "completed",
        output: { type: "text", text: "Subtask complete" },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1, "空提示词不得让父轮次被切分");
    const anchors = anchorPartsOf(session);
    assert.equal(anchors.length, 1);
    assert.ok(anchors[0].text.trim().length > 0);
    assert.match(anchors[0].text, /^\[委派任务\] /);
    assert.match(anchors[0].text, /\[汇报结论\] Subtask complete/);
    const meta = JSON.parse(anchors[0].metadata_json);
    assert.equal(meta.child_external_id, "session-ws:subagent:call_agent_ws");
    assert.ok(!meta.title, "全空白的 description/prompt 不得成为锚点标题");
    assert.ok(session.turns.every((turn) => turn.turn_kind === undefined));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy folds every child round into the child session #T1", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-merge-"));
  try {
    const parentSessionId = "session-merge-main";
    const subagentId = "agent-merge-child";
    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    const subagentFile = path.join(subagentsDir, `${subagentId}.jsonl`);

    writeFileSync(subagentFile, [
      JSON.stringify({
        id: "child-1",
        timestamp: 1791000001100,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "先核对索引" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "child-2",
        timestamp: 1791000001200,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "索引核对完成。" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "child-3",
        timestamp: 1791000001300,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "再核对外键" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "child-4",
        timestamp: 1791000001400,
        type: "message",
        role: "assistant",
        content: [{ type: "text", text: "外键核对完成：无违规。" }],
        cwd: "/project",
      }),
    ].join("\n"));

    writeFileSync(mainSessionFile, [
      JSON.stringify({
        id: "main-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "审查数据库迁移" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "main-call-agent",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_merge_agent",
        arguments: {
          description: "审查数据库迁移",
          prompt: "先核对索引，再核对外键",
          subagent_type: "DatabaseReviewer",
        },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "main-res-agent",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_merge_agent",
        status: "completed",
        output: { type: "text", text: "子代理审查完成" },
        cwd: "/project",
      }),
    ].join("\n"));

    const sessions = readFixtureSessions(mainSessionFile);
    assert.equal(sessions.length, 2);
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    const child = sessions.find((entry) => entry.external_id === `${parentSessionId}:subagent:${subagentId}`);
    assert.ok(parent);
    assert.ok(child);

    assert.equal(parent.turns.length, 1, "子代理的多轮内容不得裂成父会话的伪轮次");
    assert.equal(anchorPartsOf(parent).length, 1);
    assert.equal(JSON.parse(anchorPartsOf(parent)[0].metadata_json).agent_role, "DatabaseReviewer");

    assert.equal(child.turns.length, 1, "子代理逐轮内容折进独立子会话的 #T1");
    assert.equal(child.turns[0].user_text, "先核对索引");
    assert.equal(child.turns[0].turn_kind, undefined);
    assert.deepEqual(
      child.turns[0].parts.filter((part) => part.role === "assistant").map((part) => part.text),
      ["索引核对完成。", "外键核对完成：无违规。"],
      "子代理逐轮内容按原顺序串成 #T1 的 parts"
    );
    assert.equal(JSON.parse(child.execution_purpose).parent_turn_index, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy leaves anchor agent_role empty when the dispatch declares no subagent_type", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-roleless-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-roleless.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "派发一个未声明类型的子代理" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-agent-roleless",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_roleless",
        arguments: { prompt: "未声明类型的任务" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-agent-roleless",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_roleless",
        status: "completed",
        output: { type: "text", text: "任务完成" },
        cwd: "/project",
      }),
    ].join("\n"));

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: sessionFile }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
    const session = messages.find((message) => message.type === "item")?.item?.session;
    assert.ok(session);

    const anchors = anchorPartsOf(session);
    assert.equal(anchors.length, 1, "派发仍必须留下锚点");
    const meta = JSON.parse(anchors[0].metadata_json);
    assert.ok(!meta.agent_role, "缺少 subagent_type 时角色必须留空，不得伪造 Explore");
    assert.equal(session.turns.length, 1);
    assert.ok(
      messages.some(
        (message) =>
          message.type === "warning" && /has no subagent_type/.test(message.message ?? "")
      ),
      "角色缺失必须发出告警"
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy attaches turn usage from providerData.rawUsage to the enclosing turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-usage-single-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-usage-1.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "u-1",
        timestamp: 1791001000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Explain the retry policy" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "a-1",
        timestamp: 1791001001000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "The policy retries three times." }],
        providerData: {
          model: "hunyuan-turbos",
          rawUsage: {
            prompt_tokens: 1200,
            completion_tokens: 400,
            prompt_cache_hit_tokens: 800,
            cache_creation_input_tokens: 500,
            completion_thinking_tokens: 300,
          },
        },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];
    assert.equal(turn.model, "hunyuan-turbos");
    assert.deepEqual(turn.usage, {
      input_tokens: 1200,
      output_tokens: 400,
      cache_read_tokens: 800,
      cache_write_tokens: 500,
      reasoning_tokens: 300,
      provider: "tencent",
    });
    assert.equal("host_reported_cost" in turn.usage, false, "CodeBuddy 不上报费用，不得伪造 hc");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy accumulates usage from multiple assistant messages in one turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-usage-multi-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-usage-multi.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "u-1",
        timestamp: 1791002000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Refactor the loader" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "a-1",
        timestamp: 1791002001000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "Step one." }],
        providerData: { model: "hunyuan-turbos", rawUsage: { prompt_tokens: 100, completion_tokens: 30 } },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "a-2",
        timestamp: 1791002002000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "Step two." }],
        message: { usage: { input_tokens: 150, output_tokens: 40, cache_read_input_tokens: 20 } },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1);
    assert.deepEqual(session.turns[0].usage, {
      input_tokens: 250,
      output_tokens: 70,
      cache_read_tokens: 20,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      provider: "tencent",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy omits usage on turns without tokens", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-usage-zero-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-usage-zero.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "u-1",
        timestamp: 1791003000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Turn without usage" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "a-1",
        timestamp: 1791003001000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "No usage recorded." }],
        providerData: { model: "hunyuan-turbos", rawUsage: { prompt_tokens: 0, completion_tokens: 0 } },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1);
    assert.equal("usage" in session.turns[0], false);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy no longer dispatches the retired read_usage method", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-no-read-usage-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-1.jsonl");
    writeFileSync(sessionFile, JSON.stringify({
      id: "u-1",
      timestamp: 1791004000000,
      type: "message",
      role: "user",
      content: [{ type: "input_text", text: "hi" }],
      cwd: "/project",
    }));

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_usage", source: { location: sessionFile }, params: {} }),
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

test("CodeBuddy filters internal agent-runs directories in list_sessions and handles string user content", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-filter-"));
  try {
    const projectsDir = path.join(fixtureRoot, "projects");
    const internalDir = path.join(projectsDir, "Users-me-.assetiweave-agent-runs-memory-execution-1");
    const libraryUserDir = path.join(projectsDir, "Users-me-.assetiweave-library");
    const cwdInternalDir = path.join(projectsDir, "Users-me-custom");
    mkdirSync(internalDir, { recursive: true });
    mkdirSync(libraryUserDir, { recursive: true });
    mkdirSync(cwdInternalDir, { recursive: true });

    writeFileSync(
      path.join(internalDir, "internal-run.jsonl"),
      [
        JSON.stringify({
          id: "u1",
          timestamp: 1791000000000,
          type: "message",
          role: "user",
          content: [{ type: "input_text", text: "内部记忆提炼任务" }],
          cwd: "/Users/me/.assetiweave/agent-runs/memory-execution-1",
        }),
        JSON.stringify({
          id: "a1",
          timestamp: 1791000001000,
          type: "message",
          role: "assistant",
          content: [{ type: "text", text: "done" }],
        }),
      ].join("\n"),
    );

    writeFileSync(
      path.join(cwdInternalDir, "cwd-internal.jsonl"),
      [
        JSON.stringify({
          id: "u2",
          timestamp: 1791000000000,
          type: "message",
          role: "user",
          content: [{ type: "input_text", text: "内部执行目录" }],
          cwd: "/Users/me/.assetiweave/agent-executions/job-2",
        }),
        JSON.stringify({
          id: "a2",
          timestamp: 1791000001000,
          type: "message",
          role: "assistant",
          content: [{ type: "text", text: "done" }],
        }),
      ].join("\n"),
    );

    const userSessionFile = path.join(libraryUserDir, "user-string-content.jsonl");
    writeFileSync(
      userSessionFile,
      [
        JSON.stringify({
          id: "u3",
          timestamp: 1791000000000,
          type: "message",
          role: "user",
          content: "整理知识库笔记",
          cwd: "/Users/me/.assetiweave/library",
        }),
        JSON.stringify({
          id: "a3",
          timestamp: 1791000001000,
          type: "message",
          role: "assistant",
          content: "已完成整理。",
        }),
      ].join("\n"),
    );

    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(listResult.status, 0, listResult.stderr);
    const descriptors = listResult.stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line))
      .filter((msg) => msg.type === "item" && msg.item?.kind === "session_descriptor")
      .map((msg) => msg.item);

    assert.deepEqual(
      descriptors.map((d) => d.external_id),
      ["user-string-content"],
      "只应保留非内部运行目录的真实用户会话",
    );

    const readSessionResult = readFixtureSession(userSessionFile);
    assert.equal(readSessionResult.external_id, "user-string-content");
    assert.equal(readSessionResult.source_fingerprint, descriptors[0].version_token);
    assert.equal(readSessionResult.turns.length, 1);
    assert.equal(readSessionResult.turns[0].user_text, "整理知识库笔记");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy adapter is 100% self-contained when copied to an isolated temp directory", () => {
  const isolatedRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-isolated-"));
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-isolated-data-"));
  try {
    const isolatedAdapterDir = path.join(isolatedRoot, "codebuddy-plugin");
    cpSync(path.join(repositoryRoot, "builtin-assets/adapters/codebuddy"), isolatedAdapterDir, { recursive: true });
    const isolatedEntry = path.join(isolatedAdapterDir, "adapter.mjs");

    const codebuddyRoot = path.join(fixtureRoot, ".codebuddy");
    const codebuddyProjectDir = path.join(codebuddyRoot, "projects", "proj-a");
    const subagentsDir = path.join(codebuddyProjectDir, "cb-parent", "subagents");
    const workbuddyRoot = path.join(fixtureRoot, ".workbuddy");
    const workbuddyProjectDir = path.join(workbuddyRoot, "projects", "proj-b");

    mkdirSync(subagentsDir, { recursive: true });
    mkdirSync(workbuddyProjectDir, { recursive: true });

    const parentPath = path.join(codebuddyProjectDir, "cb-parent.jsonl");
    const childPath = path.join(subagentsDir, "agent-1.jsonl");
    const workbuddyPath = path.join(workbuddyProjectDir, "wb-session.jsonl");
    const workbuddyDbPath = path.join(workbuddyRoot, "workbuddy.db");

    writeFileSync(parentPath, [
      JSON.stringify({
        id: "u1",
        sessionId: "cb-parent",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Run isolated self-containment checks" }],
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "r1",
        timestamp: 1791000001000,
        type: "reasoning",
        content: [{ type: "thinking", text: "Check repository state before applying changes." }],
      }),
      JSON.stringify({
        id: "c-read",
        timestamp: 1791000002000,
        type: "function_call",
        name: "Read",
        callId: "iso-read-1",
        arguments: { path: "README.md" },
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "res-read",
        timestamp: 1791000002500,
        type: "function_call_result",
        name: "Read",
        callId: "iso-read-1",
        status: "completed",
        output: "Project README",
      }),
      JSON.stringify({
        id: "c-bash",
        timestamp: 1791000003000,
        type: "function_call",
        name: "Bash",
        callId: "iso-bash-1",
        arguments: { command: "cargo check", description: "Check workspace" },
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "res-bash",
        timestamp: 1791000003500,
        type: "function_call_result",
        name: "Bash",
        callId: "iso-bash-1",
        status: "completed",
        output: "Command: cargo check\nStdout: Finished dev profile\nStderr: (empty)\nExit Code: 0",
        providerData: { toolResult: { rawResponse: { exitCode: 0 } } },
      }),
      JSON.stringify({
        id: "c-write",
        timestamp: 1791000004000,
        type: "function_call",
        name: "Write",
        callId: "iso-write-1",
        arguments: { path: "src/hello.txt", content: "hello\n" },
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "res-write",
        timestamp: 1791000004100,
        type: "function_call_result",
        name: "Write",
        callId: "iso-write-1",
        status: "completed",
        output: "ok",
      }),
      JSON.stringify({
        id: "c-edit",
        timestamp: 1791000004500,
        type: "function_call",
        name: "Edit",
        callId: "iso-edit-1",
        arguments: { path: "src/hello.txt", old_string: "hello", new_string: "hello world" },
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "res-edit",
        timestamp: 1791000004600,
        type: "function_call_result",
        name: "Edit",
        callId: "iso-edit-1",
        status: "completed",
        output: "ok",
      }),
      JSON.stringify({
        id: "c-agent",
        timestamp: 1791000005000,
        type: "function_call",
        name: "Agent",
        callId: "iso-agent-1",
        arguments: {
          description: "Inspect isolated child task",
          prompt: "Inspect isolated child task",
          subagent_type: "explorer",
        },
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "res-agent",
        timestamp: 1791000006000,
        type: "function_call_result",
        name: "Agent",
        callId: "iso-agent-1",
        status: "completed",
        output: "Delegated inspection started",
      }),
      JSON.stringify({
        id: "a1",
        timestamp: 1791000007000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "All isolated checks passed." }],
        providerData: {
          model: "glm-5",
          rawUsage: {
            input_tokens: 150,
            output_tokens: 45,
            cache_read_input_tokens: 30,
            cache_creation_input_tokens: 10,
            reasoning_tokens: 12,
          },
        },
      }),
    ].join("\n"));

    writeFileSync(childPath, [
      JSON.stringify({
        id: "cu1",
        sessionId: "cb-child-sub-1",
        timestamp: 1791000005100,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Inspect isolated child task" }],
        cwd: "/tmp/proj-a",
      }),
      JSON.stringify({
        id: "ca1",
        sessionId: "cb-child-sub-1",
        timestamp: 1791000005500,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "Child check complete." }],
      }),
    ].join("\n"));

    writeFileSync(workbuddyPath, [
      JSON.stringify({
        id: "wu1",
        sessionId: "wb-session",
        timestamp: 1791000008000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Fallback WorkBuddy prompt" }],
        cwd: "/tmp/proj-b-fallback",
      }),
      JSON.stringify({
        id: "wa1",
        sessionId: "wb-session",
        timestamp: 1791000009000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "WorkBuddy response." }],
      }),
    ].join("\n"));

    const db = new DatabaseSync(workbuddyDbPath);
    try {
      db.exec("CREATE TABLE sessions (id TEXT, title TEXT, custom_title TEXT, cwd TEXT, deleted_at TEXT);");
      db.prepare("INSERT INTO sessions VALUES (?, ?, ?, ?, NULL)")
        .run("wb-session", "WorkBuddy Raw Title", "WorkBuddy Custom Title", "/tmp/proj-b-db");
    } finally {
      db.close();
    }

    const runIsolated = (payload) => {
      const result = spawnSync(process.execPath, [isolatedEntry], {
        cwd: isolatedRoot,
        encoding: "utf8",
        input: JSON.stringify(payload),
      });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    };

    // 1. probe
    const probeEvents = runIsolated({ method: "probe", source: { location: codebuddyRoot }, params: {} });
    const probeComplete = probeEvents.find((ev) => ev.type === "complete");
    assert.equal(probeComplete?.item?.session_count, 0);

    // 2. list_sessions
    const listEvents = runIsolated({ method: "list_sessions", source: { location: codebuddyRoot }, params: {} });
    const descriptorIds = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(descriptorIds.sort(), ["cb-child-sub-1", "cb-parent", "wb-session"]);
    const listComplete = listEvents.find((ev) => ev.type === "complete");
    assert.equal(listComplete?.item?.snapshot_complete, true);

    // 3. read_session
    const readEvents = runIsolated({ method: "read_session", source: { location: codebuddyRoot }, params: {} });
    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    const parentSession = sessions.find((s) => s.external_id === "cb-parent");
    const childSession = sessions.find((s) => s.external_id === "cb-child-sub-1");
    const workbuddySession = sessions.find((s) => s.external_id === "wb-session");

    assert.ok(parentSession, "parent session should be emitted");
    assert.ok(childSession, "subagent child session should be emitted");
    assert.ok(workbuddySession, "WorkBuddy session should be emitted");

    assert.equal(parentSession.execution_origin, "codebuddy-cli");
    assert.equal(parentSession.user_visible, true);
    assert.equal(childSession.execution_origin, "subagent");
    assert.equal(childSession.user_visible, false);
    assert.equal(workbuddySession.execution_origin, "workbuddy");
    assert.equal(workbuddySession.title, "WorkBuddy Custom Title");
    assert.equal(workbuddySession.project_path, "/tmp/proj-b-db");

    const turn = parentSession.turns[0];
    assert.ok(turn.usage, "turn.usage should be populated");
    assert.equal(turn.usage.input_tokens, 150);
    assert.equal(turn.usage.output_tokens, 45);
    assert.equal(turn.usage.provider, "tencent");

    const commandPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.command");
    const diffPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.file-change");
    const reasoningPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.reasoning");
    const answerPart = turn.parts.find((p) => p.content_card?.kind === "codebuddy.answer");
    const subagentPart = turn.parts.find((p) => p.kind === "subagent");
    assert.ok(commandPart, "codebuddy.command part should exist");
    assert.ok(diffPart, "codebuddy.file-change part should exist");
    assert.ok(reasoningPart, "codebuddy.reasoning part should exist");
    assert.ok(answerPart, "codebuddy.answer part should exist");
    assert.ok(subagentPart, "subagent anchor part should exist");
    assert.equal(JSON.parse(subagentPart.metadata_json).child_external_id, "cb-child-sub-1");
    assert.equal(JSON.parse(commandPart.metadata_json).payload_policy_version, PAYLOAD_POLICY_VERSION);

    // 4. project_command_parts
    const projEvents = runIsolated({
      method: "project_command_parts",
      params: { parts: [{ id: "p1", command: "git status", cwd: "/tmp/proj-a" }] },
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

test("CodeBuddy classifies system prompts, strips host envelopes, and keeps subagent briefs neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-system-prompts-"));
  try {
    const parentSessionId = "session-classify";
    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });

    const userEntry = (id, text, timestamp) => JSON.stringify({
      id,
      timestamp,
      type: "message",
      role: "user",
      content: [{ type: "input_text", text }],
      cwd: "/project",
    });
    const assistantEntry = (id, text, timestamp) => JSON.stringify({
      id,
      timestamp,
      type: "message",
      role: "assistant",
      content: [{ type: "text", text }],
      cwd: "/project",
    });

    writeFileSync(mainSessionFile, [
      userEntry("msg-1", "请解释 <div>example</div> 的语义", 1791000000000),
      assistantEntry("msg-2", "它是块级元素。", 1791000001000),
      userEntry("msg-3", "<system-reminder>Repository context only.</system-reminder>\n\n重构同步管线。", 1791000002000),
      assistantEntry("msg-4", "同步管线已重构。", 1791000003000),
      userEntry("msg-5", "<task-notification>\n<summary>Rust Option<String> passed</summary>\n</task-notification>", 1791000004000),
      assistantEntry("msg-6", "收到通知。", 1791000005000),
      userEntry("msg-7", "帮我查 <user_request>示例</user_request> 在哪剥壳", 1791000006000),
      assistantEntry("msg-8", "在分类模块里。", 1791000007000),
    ].join("\n"));

    writeFileSync(path.join(subagentsDir, "agent-neutral.jsonl"), [
      userEntry("sub-1", "<task-notification>delegation brief</task-notification>", 1791000008000),
      assistantEntry("sub-2", "子代理完成。", 1791000009000),
    ].join("\n"));

    const sessions = readFixtureSessions(mainSessionFile);
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    assert.ok(parent);
    assert.equal(parent.turns.length, 3, "缺 tool-use-id 的 task-notification 不得另开空系统轮");
    assert.match(parent.turns[0].user_text, /<div>example<\/div>/);
    assert.equal(parent.turns[0].prompt_kind, undefined);
    assert.equal(parent.turns[1].user_text, "重构同步管线。");
    assert.equal(parent.turns[1].prompt_kind, undefined);
    assert.ok(
      parent.turns[1].parts.some((part) => part.content_card?.kind === "prompt_envelope"),
      "CodeBuddy 形态 A 必须保留 prompt_envelope 折叠卡片",
    );
    assert.ok(parent.turns[1].parts.some((part) => part.content_card?.kind === "codebuddy.ambient"
      && /Rust Option/.test(part.text ?? "")), "task-notification 必须吸收进当前活跃轮");
    assert.equal(parent.turns.some((turn) => turn.prompt_kind === "system"), false);
    assert.equal(parent.turns[2].user_text, "帮我查 <user_request>示例</user_request> 在哪剥壳");
    assert.equal(parent.turns[2].prompt_kind, undefined);
    assert.ok(!parent.turns[2].parts.some((part) => part.content_card?.kind === "prompt_envelope"));

    const child = sessions.find((entry) => entry.execution_origin === "subagent");
    assert.ok(child);
    assert.equal(child.turns[0].prompt_kind, undefined, "子代理委派 Prompt 永不为系统轮");
    assert.equal(child.turns[0].prompt_tag, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy classifies teammate-message callbacks as system turns with attribute titles and keeps subagents neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-teammate-"));
  try {
    const parentSessionId = "session-teammate-parent";
    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    const subagentsDir = path.join(fixtureRoot, parentSessionId, "subagents");
    mkdirSync(subagentsDir, { recursive: true });

    const userEntry = (id, text, timestamp) => JSON.stringify({
      id,
      timestamp,
      type: "message",
      role: "user",
      content: [{ type: "input_text", text }],
      cwd: "/project",
    });
    const assistantEntry = (id, text, timestamp) => JSON.stringify({
      id,
      timestamp,
      type: "message",
      role: "assistant",
      content: [{ type: "text", text }],
      cwd: "/project",
    });

    writeFileSync(mainSessionFile, [
      userEntry("u-1", "@skill:implement-spec issue #389", 1791000000000),
      assistantEntry("a-1", "Dispatching team.", 1791000001000),
      userEntry(
        "u-2",
        '<teammate-message teammate_id="explorer-389" summary="Code map -> notes.md">\nReport body\n</teammate-message>',
        1791000002000,
      ),
      assistantEntry("a-2", "Got code map.", 1791000003000),
      userEntry(
        "u-3",
        '<teammate-message teammate_id="system" summary="impl-t4 completed: T4 contract">\n[Framework Auto-Notification]\n</teammate-message>',
        1791000004000,
      ),
      assistantEntry("a-3", "Acknowledged.", 1791000005000),
      userEntry(
        "u-4",
        '<teammate-message teammate_id="impl-1" summary="First update">\nBody 1\n</teammate-message>\n<system-reminder>Internal note</system-reminder>',
        1791000006000,
      ),
      assistantEntry("a-4", "Done.", 1791000007000),
    ].join("\n"));

    writeFileSync(path.join(subagentsDir, "agent-teammate.jsonl"), [
      userEntry("sub-1", '<teammate-message teammate_id="lead" summary="brief">delegation brief</teammate-message>', 1791000008000),
      assistantEntry("sub-2", "Child completed.", 1791000009000),
    ].join("\n"));

    const sessions = readFixtureSessions(mainSessionFile);
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    assert.ok(parent);
    assert.equal(parent.turns.length, 3, "无锚点的 system 生命周期通知必须安全丢弃，不得另开系统/人类轮");

    assert.equal(parent.turns[0].prompt_kind, undefined);

    assert.equal(parent.turns[1].prompt_kind, "system");
    assert.equal(parent.turns[1].prompt_tag, "teammate-message");
    assert.equal(parent.turns[1].title, "explorer-389: Code map -> notes.md");

    assert.equal(parent.turns[2].prompt_kind, "system");
    assert.equal(parent.turns[2].prompt_tag, "teammate-message");
    assert.equal(parent.turns[2].title, "impl-1: First update");
    assert.equal(
      parent.turns.some((turn) => /impl-t4 completed/.test(String(turn.title ?? ""))),
      false,
      "无匹配锚点的 system 生命周期帧不得泄漏为独立轮次",
    );

    const child = sessions.find((entry) => entry.execution_origin === "subagent");
    assert.ok(child);
    assert.equal(child.turns[0].prompt_kind, undefined, "子代理委派 Prompt 永不为系统轮");
    assert.equal(child.turns[0].prompt_tag, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy compacts consecutive Read, Grep, and safe piped Bash into one ambient part while isolating failures", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-ambient-batch-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-ambient-batch.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "msg-u1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Inspect files and search" }],
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-1",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Read",
        callId: "cb-read-1",
        arguments: { path: "/project/src/a.ts", offset: 1, limit: 15 },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-1",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Read",
        callId: "cb-read-1",
        status: "completed",
        output: { type: "text", text: "const a = 1;" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-2",
        timestamp: 1791000003000,
        type: "function_call",
        name: "Grep",
        callId: "cb-grep-2",
        arguments: { pattern: "token", path: "/project/src" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-2",
        timestamp: 1791000004000,
        type: "function_call_result",
        name: "Grep",
        callId: "cb-grep-2",
        status: "completed",
        output: { type: "text", text: "src/a.ts:1" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-3",
        timestamp: 1791000005000,
        type: "function_call",
        name: "Bash",
        callId: "cb-bash-3",
        arguments: { command: 'rg -n "foo" src 2>/dev/null | head -n 40', description: "Search foo" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-3",
        timestamp: 1791000006000,
        type: "function_call_result",
        name: "Bash",
        callId: "cb-bash-3",
        status: "completed",
        output: { type: "text", text: "src/b.ts:1" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-fail",
        timestamp: 1791000007000,
        type: "function_call",
        name: "Read",
        callId: "cb-fail",
        arguments: { path: "/project/src/missing.ts" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-fail",
        timestamp: 1791000008000,
        type: "function_call_result",
        name: "Read",
        callId: "cb-fail",
        status: "failed",
        output: { type: "text", text: "ENOENT: missing" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-edit",
        timestamp: 1791000009000,
        type: "function_call",
        name: "Edit",
        callId: "cb-edit",
        arguments: { path: "/project/src/a.ts", old_string: "a", new_string: "b" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-edit",
        timestamp: 1791000010000,
        type: "function_call_result",
        name: "Edit",
        callId: "cb-edit",
        status: "completed",
        output: { type: "text", text: "Updated" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "call-4",
        timestamp: 1791000011000,
        type: "function_call",
        name: "Glob",
        callId: "cb-glob-4",
        arguments: { pattern: "*.ts", path: "/project/src" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "res-4",
        timestamp: 1791000012000,
        type: "function_call_result",
        name: "Glob",
        callId: "cb-glob-4",
        status: "completed",
        output: { type: "text", text: "src/a.ts" },
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    const parts = session.turns[0].parts;
    const ambientParts = parts.filter((part) => part.content_card?.kind === "codebuddy.ambient");
    assert.equal(ambientParts.length, 3);

    const firstBatch = ambientParts[0];
    assert.deepEqual(firstBatch.text.split("\n"), [
      "Read /project/src/a.ts#L1-15",
      'Search "token" @ /project/src',
      'Search "foo" @ /project/src',
    ]);
    assert.equal(JSON.parse(firstBatch.metadata_json).batch_count, 3);

    const failedCall = parts.find(
      (part) => part.source_execution_id === "cb-fail" && part.content_card?.kind === "codebuddy.ambient"
    );
    const failedResult = parts.find(
      (part) => part.source_execution_id === "cb-fail" && part.content_card?.kind === "codebuddy.result"
    );
    assert.ok(failedCall, "failed Read ambient call should stay isolated");
    assert.equal(failedCall.text, "Read /project/src/missing.ts");
    assert.ok(failedResult, "failed Read result must be preserved");
    assert.equal(failedResult.status, "failed");
    assert.equal(failedResult.text, "ENOENT: missing");

    assert.ok(parts.some((part) => part.content_card?.kind === "codebuddy.file-change"));
    assert.equal(ambientParts[2].text, "Find *.ts @ /project/src");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy supports file_path on Write/Edit, reverts optimistic diff on failure, merges compaction, and drops unsupported tools", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-filepath-compact-"));
  try {
    const sessionFile = path.join(fixtureRoot, "session-workbuddy.jsonl");
    writeFileSync(sessionFile, [
      JSON.stringify({
        id: "u1",
        timestamp: 1791000000000,
        type: "message",
        role: "user",
        content: "Implement changes with WorkBuddy fields",
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fc-toolsearch",
        timestamp: 1791000001000,
        type: "function_call",
        name: "ToolSearch",
        callId: "call_ts_1",
        arguments: { query: "select:mcp__t3-code__read_issue" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fr-toolsearch",
        timestamp: 1791000001500,
        type: "function_call_result",
        name: "ToolSearch",
        callId: "call_ts_1",
        status: "completed",
        output: { type: "text", text: "## mcp__t3-code__read_issue ..." },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fc-write",
        timestamp: 1791000002000,
        type: "function_call",
        name: "Write",
        callId: "call_w_1",
        arguments: { file_path: "/project/src/added.ts", content: "export const added = true;\n" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fr-write",
        timestamp: 1791000002500,
        type: "function_call_result",
        name: "Write",
        callId: "call_w_1",
        status: "completed",
        output: { type: "text", text: "File written" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fc-edit-ok",
        timestamp: 1791000003000,
        type: "function_call",
        name: "Edit",
        callId: "call_e_ok",
        arguments: { file_path: "/project/src/mod.ts", old_string: "const v = 1;", new_string: "const v = 2;" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fr-edit-ok",
        timestamp: 1791000003500,
        type: "function_call_result",
        name: "Edit",
        callId: "call_e_ok",
        status: "completed",
        output: { type: "text", text: "Edited" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fc-edit-fail",
        timestamp: 1791000004000,
        type: "function_call",
        name: "Edit",
        callId: "call_e_fail",
        arguments: { file_path: "/project/src/bad.ts", old_string: "missing", new_string: "fixed" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "fr-edit-fail",
        timestamp: 1791000004500,
        type: "function_call_result",
        name: "Edit",
        callId: "call_e_fail",
        status: "failed",
        output: { type: "text", text: "old_string not found" },
        cwd: "/project",
      }),
      JSON.stringify({
        id: "u-compact-summary",
        timestamp: 1791000005000,
        type: "message",
        role: "user",
        content: "<conversation_history_summary>Summary of work so far</conversation_history_summary>",
        cwd: "/project",
      }),
      JSON.stringify({
        id: "u-compact-continue",
        timestamp: 1791000005100,
        type: "message",
        role: "user",
        content: "Please continue with the conversation based on the summarized context above. Maintain the same level of detail.",
        cwd: "/project",
      }),
      JSON.stringify({
        id: "a-done",
        timestamp: 1791000006000,
        type: "message",
        role: "assistant",
        content: "Done implementing changes.",
        cwd: "/project",
      }),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1, "auto-compaction continuation must stay merged into active turn");
    const parts = session.turns[0].parts;
    assert.equal(parts.some((p) => p.content_card?.kind === "codebuddy.tool"), false);
    const diffs = parts.filter((p) => p.content_card?.kind === "codebuddy.file-change");
    assert.equal(diffs.length, 2, "only succeeded Write and Edit remain as file-change diffs");
    assert.match(diffs[0].text, /added\.ts[\s\S]*\+export const added = true;/);
    assert.match(diffs[1].text, /mod\.ts[\s\S]*-const v = 1;[\s\S]*\+const v = 2;/);

    const failedEditResult = parts.find((p) => p.source_execution_id === "call_e_fail");
    assert.ok(failedEditResult);
    assert.equal(failedEditResult.content_card?.kind, "codebuddy.result");
    assert.equal(failedEditResult.status, "failed");
    assert.match(failedEditResult.text, /old_string not found/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("WorkBuddy deduplicates migrated duplicate session and subagent copies by workbuddy.db cwd", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-workbuddy-dedup-"));
  try {
    const workbuddyRoot = path.join(fixtureRoot, ".workbuddy");
    const oldProjDir = path.join(workbuddyRoot, "projects", "Users-test-WorkBuddy-2026-10-02-19-26-33");
    const newProjDir = path.join(workbuddyRoot, "projects", "Users-test-Documents-blog-article");
    const sessionId = "925b4acb-2ffa-43d1-8757-38c2d707e495";
    const subagentFileStem = "agent-195bad77-601d-4a89-a416-bd48911b9cf5";
    const subagentInternalId = "01a1cdbf-e45e-71e2-b6b5-49e70de50549";

    for (const projDir of [oldProjDir, newProjDir]) {
      mkdirSync(path.join(projDir, sessionId, "subagents"), { recursive: true });
    }

    const parentLines = [
      JSON.stringify({
        type: "session-meta",
        sessionId,
        timestamp: 1790940395187,
      }),
      JSON.stringify({
        id: "u1",
        sessionId,
        timestamp: 1790940396000,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Check migrated session" }],
        cwd: "/Users/test/WorkBuddy/2026-10-02-19-26-33",
      }),
      JSON.stringify({
        id: "fc1",
        sessionId,
        timestamp: 1790940396500,
        type: "function_call",
        name: "Agent",
        callId: "call_agent_1",
        arguments: { description: "Inspect child", prompt: "Inspect child details", subagent_type: "researcher" },
      }),
      JSON.stringify({
        id: "fr1",
        sessionId,
        timestamp: 1790940397000,
        type: "function_call_result",
        name: "Agent",
        callId: "call_agent_1",
        status: "completed",
        output: { type: "text", text: "Child done" },
      }),
      JSON.stringify({
        id: "a1",
        sessionId,
        timestamp: 1790940398000,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "Parent done" }],
      }),
    ].join("\n");

    const subagentLines = [
      JSON.stringify({
        id: "su1",
        sessionId: subagentInternalId,
        timestamp: 1790940396600,
        type: "message",
        role: "user",
        content: [{ type: "input_text", text: "Inspect child details" }],
      }),
      JSON.stringify({
        id: "sa1",
        sessionId: subagentInternalId,
        timestamp: 1790940396900,
        type: "message",
        role: "assistant",
        content: [{ type: "output_text", text: "Child done" }],
      }),
    ].join("\n");

    const oldParentFile = path.join(oldProjDir, `${sessionId}.jsonl`);
    const newParentFile = path.join(newProjDir, `${sessionId}.jsonl`);
    const oldSubFile = path.join(oldProjDir, sessionId, "subagents", `${subagentFileStem}.jsonl`);
    const newSubFile = path.join(newProjDir, sessionId, "subagents", `${subagentFileStem}.jsonl`);

    writeFileSync(oldParentFile, parentLines);
    writeFileSync(newParentFile, parentLines);
    writeFileSync(oldSubFile, subagentLines);
    writeFileSync(newSubFile, subagentLines);

    // Intentionally give the old copies a newer mtime to verify workbuddy.db cwd match takes precedence.
    const olderTime = new Date("2026-10-03T14:18:00Z");
    const newerTime = new Date("2026-12-09T09:32:00Z");
    utimesSync(newParentFile, olderTime, olderTime);
    utimesSync(newSubFile, olderTime, olderTime);
    utimesSync(oldParentFile, newerTime, newerTime);
    utimesSync(oldSubFile, newerTime, newerTime);

    const db = new DatabaseSync(path.join(workbuddyRoot, "workbuddy.db"));
    try {
      db.exec("CREATE TABLE sessions (id TEXT, title TEXT, custom_title TEXT, cwd TEXT, deleted_at TEXT);");
      db.prepare("INSERT INTO sessions VALUES (?, ?, ?, ?, NULL)")
        .run(sessionId, "Migrated WorkBuddy Session", null, "/Users/test/Documents/blog-article");
    } finally {
      db.close();
    }

    const runAdapter = (payload) => {
      const result = spawnSync(process.execPath, [adapterPath], {
        encoding: "utf8",
        input: JSON.stringify(payload),
      });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    };

    const listEvents = runAdapter({ method: "list_sessions", source: { location: workbuddyRoot }, params: {} });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);

    assert.equal(descriptors.length, 2);
    const parentDesc = descriptors.find((d) => d.external_id === sessionId);
    const subDesc = descriptors.find((d) => d.external_id === subagentInternalId);
    assert.ok(parentDesc, "parent descriptor must be present once");
    assert.ok(subDesc, "subagent descriptor must be present once");
    assert.equal(parentDesc.source_locator, newParentFile);
    assert.equal(subDesc.source_locator, newSubFile);

    // read_session by session_id without source_locator must pick the same canonical copy
    const readByIdEvents = runAdapter({
      method: "read_session",
      source: { location: workbuddyRoot },
      params: { session_id: sessionId },
    });
    const readByIdSessions = readByIdEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    const readByIdParent = readByIdSessions.find((s) => s.external_id === sessionId);
    const readByIdSub = readByIdSessions.find((s) => s.external_id === subagentInternalId);
    assert.equal(readByIdParent?.source_locator, newParentFile);
    assert.equal(readByIdParent?.source_fingerprint, parentDesc.version_token);
    assert.equal(readByIdSub?.source_locator, newSubFile);
    assert.equal(readByIdSub?.source_fingerprint, subDesc.version_token);

    // Full-scan read_session without source_locator or session_id must also align
    const readAllEvents = runAdapter({
      method: "read_session",
      source: { location: workbuddyRoot },
      params: {},
    });
    const readAllSessions = readAllEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.equal(readAllSessions.length, 2);
    assert.equal(readAllSessions.find((s) => s.external_id === sessionId)?.source_locator, newParentFile);
    assert.equal(readAllSessions.find((s) => s.external_id === subagentInternalId)?.source_locator, newSubFile);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy duplicate sessions without workbuddy.db prefer larger size then newer mtimeMs", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-dedup-fallback-"));
  try {
    const workbuddyRoot = path.join(fixtureRoot, ".workbuddy");
    const projA = path.join(workbuddyRoot, "projects", "Users-test-proj-a");
    const projB = path.join(workbuddyRoot, "projects", "Users-test-proj-b");
    mkdirSync(projA, { recursive: true });
    mkdirSync(projB, { recursive: true });

    const sizeSessionId = "size-winner-session";
    const smallContent = [
      JSON.stringify({ id: "u1", sessionId: sizeSessionId, timestamp: 1791000000000, type: "message", role: "user", content: [{ type: "input_text", text: "Hi" }] }),
      JSON.stringify({ id: "a1", sessionId: sizeSessionId, timestamp: 1791000001000, type: "message", role: "assistant", content: [{ type: "output_text", text: "Ok" }] }),
    ].join("\n");
    const largeContent = [
      smallContent,
      JSON.stringify({ id: "u2", sessionId: sizeSessionId, timestamp: 1791000002000, type: "message", role: "user", content: [{ type: "input_text", text: "Follow up with much more detail" }] }),
      JSON.stringify({ id: "a2", sessionId: sizeSessionId, timestamp: 1791000003000, type: "message", role: "assistant", content: [{ type: "output_text", text: "Detailed response" }] }),
    ].join("\n");

    const smallFile = path.join(projA, `${sizeSessionId}.jsonl`);
    const largeFile = path.join(projB, `${sizeSessionId}.jsonl`);
    writeFileSync(smallFile, smallContent);
    writeFileSync(largeFile, largeContent);
    const oldTime = new Date("2026-10-01T00:00:00Z");
    const newTime = new Date("2026-12-01T00:00:00Z");
    utimesSync(largeFile, oldTime, oldTime);
    utimesSync(smallFile, newTime, newTime);

    const mtimeSessionId = "mtime-winner-session";
    const sameContent = [
      JSON.stringify({ id: "mu1", sessionId: mtimeSessionId, timestamp: 1791000010000, type: "message", role: "user", content: [{ type: "input_text", text: "Same size" }] }),
      JSON.stringify({ id: "ma1", sessionId: mtimeSessionId, timestamp: 1791000011000, type: "message", role: "assistant", content: [{ type: "output_text", text: "Same answer" }] }),
    ].join("\n");
    const olderSameFile = path.join(projA, `${mtimeSessionId}.jsonl`);
    const newerSameFile = path.join(projB, `${mtimeSessionId}.jsonl`);
    writeFileSync(olderSameFile, sameContent);
    writeFileSync(newerSameFile, sameContent);
    utimesSync(olderSameFile, oldTime, oldTime);
    utimesSync(newerSameFile, newTime, newTime);

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: workbuddyRoot }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const descriptors = result.stdout
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);

    assert.equal(descriptors.length, 2);
    assert.equal(descriptors.find((d) => d.external_id === sizeSessionId)?.source_locator, largeFile);
    assert.equal(descriptors.find((d) => d.external_id === mtimeSessionId)?.source_locator, newerSameFile);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy routes teammate-message system/res-* and Bash vs Agent task-notifications across three planes", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-planes-"));
  try {
    const parentSessionId = "session-plane-parent";
    const mainSessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, parentSessionId, "subagents"), { recursive: true });
    const userEntry = (id, text, extra = {}) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: 1791000000000 + Number(id.replace(/\D/g, "") || 0), type: "message", role: "user",
      content: [{ type: "input_text", text }], cwd: "/project", ...extra,
    });
    const assistantEntry = (id, text) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: 1791000000000 + Number(id.replace(/\D/g, "") || 0), type: "message", role: "assistant",
      content: [{ type: "text", text }], cwd: "/project",
    });
    const functionCall = (id, name, callId, args) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: 1791000000000 + Number(id.replace(/\D/g, "") || 0), type: "function_call",
      name, callId, arguments: args, cwd: "/project",
    });

    writeFileSync(mainSessionFile, [
      userEntry("u1", "开始并行审计"),
      assistantEntry("a1", "准备派发"),
      functionCall("fc1", "Agent", "call_agent_1", { description: "审计模块A", subagent_type: "res-1", prompt: "审计模块A" }),
      functionCall("fc2", "Bash", "call_bash_1", { command: "echo done" }),
      userEntry("u2", "<task-notification><tool-use-id>call_bash_1</tool-use-id><summary>Background task completed.</summary></task-notification>"),
      assistantEntry("a2", "已启动后台任务。"),
      userEntry("u3", '<teammate-message teammate_id="system" summary="res-1 completed: 审计完成">[Framework Auto-Notification]</teammate-message>'),
      userEntry("u4", '<teammate-message teammate_id="res-1" summary="审计发现两个问题">报告正文</teammate-message>'),
      assistantEntry("a3", "主代理总结：审计完成。"),
    ].join("\n"));

    const sessions = readFixtureSessions(mainSessionFile);
    const parent = sessions.find((entry) => entry.external_id === parentSessionId);
    assert.ok(parent, "parent session must exist");
    assert.equal(parent.turns.length, 2, "only human turn plus completed callback summary turn may remain");

    const parentTurn = parent.turns[0];
    const anchor = parentTurn.parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "Agent dispatch anchor must exist in parent turn");
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.status, "completed");
    assert.match(anchorMeta.report_summary ?? "", /审计发现两个问题/);

    const ambientParts = parentTurn.parts.filter((part) => part.content_card?.kind === "codebuddy.ambient");
    assert.ok(ambientParts.some((part) => /Background task completed/.test(part.text ?? "")),
      "Bash task-notification must degrade into ambient process card");
    assert.ok(ambientParts.some((part) => {
      try {
        const meta = JSON.parse(part.metadata_json);
        return meta.route === "subagent_anchor" && meta.plane === "subagent";
      } catch {
        return false;
      }
    }), "res-* report communication card must route on Subagent plane");

    const summaryTurn = parent.turns[1];
    assert.equal(summaryTurn.prompt_kind, "system");
    assert.equal(summaryTurn.prompt_tag, "subagent-report");
    assert.equal(summaryTurn.subagent_child_external_id, anchorMeta.child_external_id);
    assert.ok(summaryTurn.parts.some((part) => /主代理总结：审计完成/.test(part.text ?? "")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy honours startsNewUserRequest=false, drops skipRun, and backfills Agent anchors from task-notification", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-wire-flags-"));
  try {
    const makeHelpers = (parentSessionId) => ({
      userEntry: (id, text, extra = {}) => JSON.stringify({
        id, sessionId: parentSessionId, timestamp: 1791000100000 + Number(id.replace(/\D/g, "") || 0), type: "message", role: "user",
        content: [{ type: "input_text", text }], cwd: "/project", ...extra,
      }),
      assistantEntry: (id, text) => JSON.stringify({
        id, sessionId: parentSessionId, timestamp: 1791000100000 + Number(id.replace(/\D/g, "") || 0), type: "message", role: "assistant",
        content: [{ type: "text", text }], cwd: "/project",
      }),
      functionCall: (id, name, callId, args) => JSON.stringify({
        id, sessionId: parentSessionId, timestamp: 1791000100000 + Number(id.replace(/\D/g, "") || 0), type: "function_call",
        name, callId, arguments: args, cwd: "/project",
      }),
    });

    const flagsSessionId = "session-wire-flags";
    const flagsFile = path.join(fixtureRoot, `${flagsSessionId}.jsonl`);
    const flagsHelpers = makeHelpers(flagsSessionId);
    writeFileSync(flagsFile, [
      flagsHelpers.userEntry("u1", "原始问题"),
      flagsHelpers.userEntry("u2", "续写补充说明", { providerData: { startsNewUserRequest: false } }),
      flagsHelpers.userEntry("u3", "skip me please", { providerData: { skipRun: true } }),
      flagsHelpers.assistantEntry("a1", "最终回答。"),
    ].join("\n"));
    const flagsSession = readFixtureSession(flagsFile);
    assert.equal(flagsSession.turns.length, 1, "startsNewUserRequest=false and skipRun must never open new turns");
    assert.equal(flagsSession.turns[0].user_text, "原始问题");
    const continuation = flagsSession.turns[0].parts.find((part) => /续写补充说明/.test(part.text ?? ""));
    assert.ok(continuation, "continuation frame must be absorbed into active turn");
    assert.equal(JSON.parse(continuation.metadata_json).starts_new_user_request, false);
    assert.equal(flagsSession.turns[0].parts.some((part) => /skip me please/.test(part.text ?? "")), false);

    const agentSessionId = "session-agent-notification";
    const agentFile = path.join(fixtureRoot, `${agentSessionId}.jsonl`);
    const agentHelpers = makeHelpers(agentSessionId);
    writeFileSync(agentFile, [
      agentHelpers.userEntry("u1", "派发代理"),
      agentHelpers.functionCall("fc1", "Agent", "call_agent_2", { description: "审计模块B", subagent_type: "res-2", prompt: "审计模块B" }),
      agentHelpers.userEntry("u2", "<task-notification><tool-use-id>call_agent_2</tool-use-id><summary>子代理汇报完成</summary></task-notification>"),
      agentHelpers.assistantEntry("a1", "最终回答汇总。"),
    ].join("\n"));
    const agentSession = readFixtureSession(agentFile);
    assert.equal(agentSession.turns.length, 1, "Agent task-notification must backfill anchor inside active parent turn");
    const anchor = agentSession.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const meta = JSON.parse(anchor.metadata_json);
    assert.equal(meta.status, "completed");
    assert.match(meta.report_summary ?? "", /子代理汇报完成/);
    assert.ok(agentSession.turns[0].parts.some((part) => {
      try {
        const body = JSON.parse(part.metadata_json);
        return body.route === "subagent_anchor" && body.child_external_id === meta.child_external_id;
      } catch {
        return false;
      }
    }), "communication card must point to the same child_external_id");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy multi-anchor lifecycle updates every pending anchor and unanchored res-* reports never leak as human turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-multi-anchor-"));
  try {
    const parentSessionId = "session-multi-anchor";
    const sessionFile = path.join(fixtureRoot, `${parentSessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, parentSessionId, "subagents"), { recursive: true });
    const userEntry = (id, text, t) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: t, type: "message", role: "user",
      content: [{ type: "input_text", text }], cwd: "/project",
    });
    const assistantEntry = (id, text, t) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: t, type: "message", role: "assistant",
      content: [{ type: "text", text }], cwd: "/project",
    });
    const functionCall = (id, name, callId, args, t) => JSON.stringify({
      id, sessionId: parentSessionId, timestamp: t, type: "function_call", name, callId, arguments: args, cwd: "/project",
    });
    writeFileSync(sessionFile, [
      userEntry("u1", "开始并行审计", 1791000000000),
      assistantEntry("a1", "准备派发", 1791000001000),
      functionCall("fc1", "Agent", "call_agent_1", { description: "审计模块A", subagent_type: "res-1", prompt: "审计A" }, 1791000002000),
      functionCall("fc2", "Agent", "call_agent_2", { description: "审计模块B", subagent_type: "res-2", prompt: "审计B" }, 1791000003000),
      userEntry("u2", '<teammate-message teammate_id="system" summary="all workers completed">[Framework Auto-Notification]</teammate-message>', 1791000004000),
      userEntry("u3", '<teammate-message teammate_id="res-9" summary="ghost report">ghost report body</teammate-message>', 1791000005000),
      assistantEntry("a2", "最终汇总。", 1791000006000),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1, "multi-anchor lifecycle and unanchored report must not split or leak turns");
    assert.equal(session.turns[0].user_text, "开始并行审计");
    const anchors = anchorPartsOf(session);
    assert.equal(anchors.length, 2);
    for (const anchor of anchors) {
      const meta = JSON.parse(anchor.metadata_json);
      assert.equal(meta.status, "completed", "lifecycle with multiple pending anchors must update every anchor");
      assert.match(meta.report_summary ?? "", /all workers completed/);
    }
    const ghostCard = session.turns[0].parts.find((part) => part.content_card?.kind === "codebuddy.ambient"
      && /ghost report/.test(part.text ?? ""));
    assert.ok(ghostCard, "unanchored res-* report must degrade into an active-turn communication card");
    assert.equal(JSON.parse(ghostCard.metadata_json).route, "subagent_anchor");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy safely drops an idle unanchored res-* report and still keeps a trailing unanswered human question", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-idle-report-"));
  try {
    const idleSessionId = "session-idle-report";
    const idleFile = path.join(fixtureRoot, `${idleSessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, idleSessionId, "subagents"), { recursive: true });
    writeFileSync(idleFile, [
      JSON.stringify({ id: "ghost", sessionId: idleSessionId, timestamp: 1791000000000, type: "message", role: "user",
        content: [{ type: "input_text", text: '<teammate-message teammate_id="res-7" summary="stray report">stray body</teammate-message>' }], cwd: "/project" }),
      JSON.stringify({ id: "u1", sessionId: idleSessionId, timestamp: 1791000001000, type: "message", role: "user",
        content: [{ type: "input_text", text: "真实问题" }], cwd: "/project" }),
      JSON.stringify({ id: "a1", sessionId: idleSessionId, timestamp: 1791000002000, type: "message", role: "assistant",
        content: [{ type: "text", text: "真实回答" }], cwd: "/project" }),
    ].join("\n"));
    const idleSession = readFixtureSession(idleFile);
    assert.equal(idleSession.turns.length, 1);
    assert.equal(idleSession.turns[0].user_text, "真实问题");

    const trailingSessionId = "session-trailing-question";
    const trailingFile = path.join(fixtureRoot, `${trailingSessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, trailingSessionId, "subagents"), { recursive: true });
    writeFileSync(trailingFile, JSON.stringify({
      id: "u1", sessionId: trailingSessionId, timestamp: 1791000000000, type: "message", role: "user",
      content: [{ type: "input_text", text: "末尾未回答的人类提问" }], cwd: "/project",
    }));
    const trailingSession = readFixtureSession(trailingFile);
    assert.equal(trailingSession.turns.length, 1, "trailing real unanswered human question must be preserved");
    assert.equal(trailingSession.turns[0].user_text, "末尾未回答的人类提问");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy absorbs system-reminder-only context without creating an empty system turn or displacing the real question", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-envelope-only-"));
  try {
    const sessionId = "session-envelope-only";
    const sessionFile = path.join(fixtureRoot, `${sessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, sessionId, "subagents"), { recursive: true });
    const entry = (id, role, text, timestamp) => JSON.stringify({
      id, sessionId, timestamp, type: "message", role,
      content: [{ type: role === "user" ? "input_text" : "text", text }], cwd: "/project",
    });
    writeFileSync(sessionFile, [
      entry("u-1", "user", "真实首问", 1791000000000),
      entry("a-1", "assistant", "首答", 1791000001000),
      entry("u-ctx", "user", "<system-reminder>mid context only</system-reminder>", 1791000002000),
      entry("u-2", "user", "第二个问题", 1791000003000),
      entry("a-2", "assistant", "第二答", 1791000004000),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 2, "context-only system-reminder must not create an empty system turn");
    assert.equal(session.turns.some((turn) => turn.prompt_kind === "system"), false);
    assert.equal(session.turns[0].user_text, "真实首问");
    assert.ok(session.turns[0].parts.some((part) => part.content_card?.kind === "codebuddy.ambient"
      && /mid context only/.test(part.text ?? "")), "context-only frame must be absorbed into active turn");
    assert.equal(session.turns[1].user_text, "第二个问题");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy attaches leading harness frames and keeps pendingSummaryChildId across reasoning before summary turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-leading-summary-"));
  try {
    const sessionId = "session-leading-summary";
    const sessionFile = path.join(fixtureRoot, `${sessionId}.jsonl`);
    mkdirSync(path.join(fixtureRoot, sessionId, "subagents"), { recursive: true });
    const entry = (id, role, text, timestamp) => JSON.stringify({
      id, sessionId, timestamp, type: "message", role,
      content: [{ type: role === "user" ? "input_text" : "text", text }], cwd: "/project",
    });
    writeFileSync(sessionFile, [
      entry("u-lead", "user", "<system-reminder>leading harness frame</system-reminder>", 1791000000000),
      entry("u-1", "user", "启动审计", 1791000001000),
      JSON.stringify({
        id: "fc-1", sessionId, timestamp: 1791000002000, type: "function_call",
        name: "Agent", callId: "call_agent_x", arguments: { description: "审计X", subagent_type: "res-x", prompt: "审计X" }, cwd: "/project",
      }),
      entry("a-1", "assistant", "已派发子代理。", 1791000003000),
      entry("u-rep", "user", '<teammate-message teammate_id="res-x" summary="审计完成X">报告内容X</teammate-message>', 1791000004000),
      JSON.stringify({
        id: "r-1", sessionId, timestamp: 1791000005000, type: "reasoning",
        summary: [{ type: "summary_text", text: "整理子代理汇报" }], cwd: "/project",
      }),
      entry("a-2", "assistant", "最终总结X。", 1791000006000),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 2);
    assert.ok(session.turns[0].parts.some((p) => p.content_card?.kind === "codebuddy.ambient" && /leading harness frame/.test(p.text ?? "")));
    assert.equal(session.turns[1].prompt_kind, "system");
    assert.equal(session.turns[1].prompt_tag, "subagent-report");
    assert.ok(session.turns[1].parts.some((p) => /最终总结X/.test(p.text ?? "")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("CodeBuddy renders large multiline cb_summary as accordion capped at 64 KiB without merging into ambient batches", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-codebuddy-cb-summary-"));
  try {
    const sessionId = "session-cb-summary-accordion";
    const sessionFile = path.join(fixtureRoot, `${sessionId}.jsonl`);
    const summaryBody = Array.from({ length: 1800 }, (_, i) => `summary line ${i}: ${"x".repeat(60)}`).join("\n");
    const entry = (id, role, text, timestamp) => JSON.stringify({
      id, sessionId, timestamp, type: "message", role,
      content: [{ type: role === "user" ? "input_text" : "text", text }], cwd: "/project",
    });
    writeFileSync(sessionFile, [
      entry("u-1", "user", "继续重构", 1791000001000),
      JSON.stringify({
        id: "fc-r1", sessionId, timestamp: 1791000002000, type: "function_call",
        name: "Read", callId: "call_r1", arguments: { file_path: "/project/a.ts" }, cwd: "/project",
      }),
      entry("u-sum", "user", `<cb_summary>\n${summaryBody}\n</cb_summary>`, 1791000003000),
      JSON.stringify({
        id: "fc-r2", sessionId, timestamp: 1791000004000, type: "function_call",
        name: "Read", callId: "call_r2", arguments: { file_path: "/project/b.ts" }, cwd: "/project",
      }),
      entry("a-1", "assistant", "已完成。", 1791000005000),
    ].join("\n"));

    const session = readFixtureSession(sessionFile);
    assert.equal(session.turns.length, 1);
    const summaryPart = session.turns[0].parts.find((p) => {
      try {
        return JSON.parse(p.metadata_json || "{}").tag === "cb_summary";
      } catch {
        return false;
      }
    });
    assert.ok(summaryPart, "cb_summary part must exist inside active turn");
    assert.equal(summaryPart.content_card?.renderer, "accordion");
    assert.equal(summaryPart.text.length, 64 * 1024);
    assert.equal(JSON.parse(summaryPart.metadata_json).truncated, true);
    const compactAmbientParts = session.turns[0].parts.filter(
      (p) => p.content_card?.kind === "codebuddy.ambient" && p.content_card?.renderer === "compact_action",
    );
    assert.ok(compactAmbientParts.length >= 1, "Read actions remain compact_action ambient cards");
    for (const compactPart of compactAmbientParts) {
      assert.doesNotMatch(compactPart.text ?? "", /summary line 0:/);
    }
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});
