import assert from "node:assert/strict";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/opencode/adapter.mjs");

test("OpenCode stores message summary diffs once in the existing patch Part", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-diff-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const summary = JSON.stringify({
      role: "user",
      time: { created: "2026-08-06T00:00:00Z" },
      summary: {
        diffs: [{
          file: "src/main.ts",
          additions: 1,
          deletions: 1,
          status: "modified",
          patch: "@@ -1 +1 @@\n-old\n+new",
        }],
      },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-1', 'Fixture', '/tmp/project', '2026-08-06T00:00:02Z');",
      `INSERT INTO message VALUES ('message-user', 'session-1', '${sqlString(summary)}');`,
      `INSERT INTO part VALUES ('part-user', 'message-user', 'session-1', '${sqlString(JSON.stringify({ type: "text", text: "修改入口文件" }))}');`,
      `INSERT INTO message VALUES ('message-assistant', 'session-1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-todo', 'message-assistant', 'session-1', '${sqlString(JSON.stringify({ type: "tool", tool: "todowrite", callID: "todo-1", state: { status: "completed", output: "更新任务列表", title: "1 todos" } }))}');`,
      `INSERT INTO part VALUES ('part-patch', 'message-assistant', 'session-1', '${sqlString(JSON.stringify({ type: "patch", hash: "patch-hash", files: ["src/main.ts"] }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 2);
    assert.equal(parts[0].kind, "tool");
    assert.equal(parts[0].content_card.renderer, "terminal_output");
    assert.equal(JSON.parse(parts[0].metadata_json).execution_kind, "unclassified");
    assert.equal(parts[1].kind, "file_change");
    assert.equal(parts[1].content_card.kind, "opencode.file-change");
    assert.equal(parts[1].content_card.renderer, "diff");
    assert.match(parts[1].text, /^diff --git a\/src\/main\.ts b\/src\/main\.ts/m);
    assert.match(parts[1].text, /@@ -1 \+1 @@\n-old\n\+new/);
    assert.equal(parts.filter((part) => part.kind === "file_change").length, 1);
    assert.equal(parts.filter((part) => part.text?.includes("diff --git")).length, 1);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps an aggregated shell Part without persisted display projection", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-shell-projection-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const command = [
      "printf '%s\\n' '--- inspect ---'",
      "rg 'quoted && value' ./src | sed 's/;/|/'",
      "git status --short > /tmp/status.txt",
    ].join(" && ");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-shell', 'Shell fixture', '/tmp/project', '2026-08-06T00:00:02Z');",
      `INSERT INTO message VALUES ('message-user', 'session-shell', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-user', 'message-user', 'session-shell', '${sqlString(JSON.stringify({ type: "text", text: "检查工作区" }))}');`,
      `INSERT INTO message VALUES ('message-assistant', 'session-shell', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-shell', 'message-assistant', 'session-shell', '${sqlString(JSON.stringify({ type: "tool", command, output: "Error: failed", callID: "opencode-shell-projection", status: "failed", exit_code: 1 }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 2);
    assert.deepEqual(parts.map((part) => part.source_execution_id), [
      "opencode-shell-projection",
      "opencode-shell-projection",
    ]);
    assert.equal(parts[0].command, command);
    assert.equal(parts[1].text, "Error: failed");
    assert.equal(JSON.parse(parts[0].metadata_json).shell_execution_projection, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps a simple shell Part without a persisted projection", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-simple-shell-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-simple', 'Simple shell fixture', '/tmp/project', '2026-08-06T00:00:02Z');",
      `INSERT INTO message VALUES ('message-user', 'session-simple', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-user', 'message-user', 'session-simple', '${sqlString(JSON.stringify({ type: "text", text: "查看状态" }))}');`,
      `INSERT INTO message VALUES ('message-assistant', 'session-simple', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-shell', 'message-assistant', 'session-simple', '${sqlString(JSON.stringify({ type: "tool", tool: "Bash", command: "cargo check", output: "clean", callID: "opencode-simple-shell" }))}');`,
    ].join("\n"));

    const parts = readFixtureSession(dbPath).turns[0].parts;
    assert.equal(parts.length, 2);
    assert.equal(parts[0].command, "cargo check");
    assert.deepEqual(parts.map((part) => part.source_execution_id), [
      "opencode-simple-shell",
      "opencode-simple-shell",
    ]);
    assert.equal(JSON.parse(parts[0].metadata_json).shell_execution_projection, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode skips large before/after fields with no patch and keeps valid patch entries", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-large-diff-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const hugeBefore = "A".repeat(200000);
    const hugeAfter = "B".repeat(200000);
    const summary = JSON.stringify({
      role: "user",
      time: { created: "2026-08-06T00:00:00Z" },
      summary: {
        diffs: [
          {
            file: "large-unused.ts",
            before: hugeBefore,
            after: hugeAfter,
            status: "modified",
          },
          {
            file: "src/valid.ts",
            before: hugeBefore,
            after: hugeAfter,
            status: "modified",
            patch: "@@ -1 +1 @@\n-old line\n+new line",
          },
          {
            file: "empty-patch.ts",
            status: "modified",
            patch: "   ",
          },
          {
            file: "src/second.ts",
            status: "added",
            patch: "@@ -0,0 +1 @@\n+added line",
          },
        ],
      },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-large', 'Large fixture', '/tmp/project', '2026-08-06T00:00:02Z');",
      `INSERT INTO message VALUES ('message-user', 'session-large', '${sqlString(summary)}');`,
      `INSERT INTO part VALUES ('part-user', 'message-user', 'session-large', '${sqlString(JSON.stringify({ type: "text", text: "测试超大摘要" }))}');`,
      `INSERT INTO message VALUES ('message-assistant', 'session-large', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-patch', 'message-assistant', 'session-large', '${sqlString(JSON.stringify({ type: "patch", hash: "patch-hash", files: ["src/valid.ts", "src/second.ts"] }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    const parts = session.turns[0].parts;
    const fileChanges = parts.filter((part) => part.kind === "file_change");
    assert.ok(fileChanges.length > 0);
    for (const part of parts) {
      assert.ok(!part.text?.includes("AAAAAA"), "Unused before data must not appear in output");
      assert.ok(!part.text?.includes("BBBBBB"), "Unused after data must not appear in output");
    }
    const allDiffText = fileChanges.map((p) => p.text).join("\n");
    assert.match(allDiffText, /diff --git a\/src\/valid\.ts b\/src\/valid\.ts/);
    assert.match(allDiffText, /diff --git a\/src\/second\.ts b\/src\/second\.ts/);
    assert.ok(!allDiffText.includes("large-unused.ts"));
    assert.ok(!allDiffText.includes("empty-patch.ts"));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode degrades oversized patch payloads exceeding budget to file paths, statistics, and warnings", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-budget-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const patchContent = "@@ -1 +1 @@\n" + "+line\n".repeat(200);
    const summary = JSON.stringify({
      role: "user",
      time: { created: "2026-08-06T00:00:00Z" },
      summary: {
        diffs: [
          { file: "src/a.ts", status: "modified", patch: patchContent },
          { file: "src/b.ts", status: "modified", patch: patchContent },
        ],
      },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-budget', 'Budget fixture', '/tmp/project', '2026-08-06T00:00:02Z');",
      `INSERT INTO message VALUES ('message-user', 'session-budget', '${sqlString(summary)}');`,
      `INSERT INTO part VALUES ('part-user', 'message-user', 'session-budget', '${sqlString(JSON.stringify({ type: "text", text: "测试超载降级" }))}');`,
      `INSERT INTO message VALUES ('message-assistant', 'session-budget', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-patch', 'message-assistant', 'session-budget', '${sqlString(JSON.stringify({ type: "patch", hash: "patch-hash", files: ["src/a.ts", "src/b.ts"] }))}');`,
    ].join("\n"));

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      env: { ...process.env, ASSETIWEAVE_PATCH_BUDGET_BYTES: "500" },
      input: JSON.stringify({ method: "read_session", source: { location: dbPath }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
    const warnings = messages.filter((entry) => entry.type === "warning");
    assert.ok(warnings.length > 0, "Must emit structured warning on truncation");
    assert.match(warnings[0].message, /OpenCode summary diff content reduced/);

    const session = messages.find((entry) => entry.type === "item")?.item?.session;
    assert.ok(session);
    const part = session.turns[0].parts.find((p) => p.kind === "file_change");
    assert.ok(part);
    assert.match(part.text, /# File changes reduced: patch payload exceeded safety budget/);
    assert.match(part.text, /- src\/a\.ts/);
    assert.match(part.text, /- src\/b\.ts/);
    assert.match(part.text, /\[Content truncated\]/);

    const meta = JSON.parse(part.metadata_json);
    assert.equal(meta.truncated, true);
    assert.equal(meta.content_reduced, true);
    assert.equal(meta.original_file_count, 2);
    assert.ok(meta.original_bytes > 500);
    assert.equal(meta.retained_representation, "file_paths_and_statistics");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode models a dispatched subagent as an anchor Part plus a hidden child session", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-subagent-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-parent-1', '主任务会话', '/tmp/project', '2026-08-06T00:00:10Z', NULL);",
      "INSERT INTO session VALUES ('session-sub-1', '代码审查子代理 (@general subagent)', '/tmp/project', '2026-08-06T00:00:04Z', 'session-parent-1');",
      `INSERT INTO message VALUES ('message-p1', 'session-parent-1', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p1', 'message-p1', 'session-parent-1', '${sqlString(JSON.stringify({ type: "text", text: "派发子任务审查代码" }))}');`,
      `INSERT INTO message VALUES ('message-p2', 'session-parent-1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p2', 'message-p2', 'session-parent-1', '${sqlString(JSON.stringify({ type: "text", text: "正在派发子代理。" }))}');`,
      `INSERT INTO message VALUES ('message-p3', 'session-parent-1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:02Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p3', 'message-p3', 'session-parent-1', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-task-1",
        state: {
          status: "completed",
          input: { description: "代码审查子代理", prompt: "逐行审查 src/main.ts 的变更", subagent_type: "general" },
          output: "子代理已完成。",
          metadata: { sessionId: "session-sub-1" },
        },
      }))}');`,
      `INSERT INTO message VALUES ('message-p4', 'session-parent-1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:05Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p4', 'message-p4', 'session-parent-1', '${sqlString(JSON.stringify({ type: "text", text: "主智能体继续：综合子任务审查，PR符合规范。" }))}');`,
      `INSERT INTO message VALUES ('message-s1', 'session-sub-1', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      `INSERT INTO part VALUES ('part-s1', 'message-s1', 'session-sub-1', '${sqlString(JSON.stringify({ type: "text", text: "逐行审查 src/main.ts 的变更" }))}');`,
      `INSERT INTO message VALUES ('message-s2', 'session-sub-1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:03Z" } }))}');`,
      `INSERT INTO part VALUES ('part-s2a', 'message-s2', 'session-sub-1', '${sqlString(JSON.stringify({ type: "tool", tool: "read", callID: "read-1", state: { status: "completed", input: { filePath: "src/main.ts" }, output: "file body" } }))}');`,
      `INSERT INTO part VALUES ('part-s2b', 'message-s2', 'session-sub-1', '${sqlString(JSON.stringify({ type: "text", text: "审查完成：没有发现类型安全问题。" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    assert.equal(sessions.length, 2, "父会话只产出一份 bundle：父会话 + 直接子会话");
    const parent = sessions.find((session) => session.external_id === "session-parent-1");
    const child = sessions.find((session) => session.external_id === "session-sub-1");
    assert.ok(parent, "父会话必须存在");
    assert.ok(child, "子代理必须产出独立子会话");

    // 父会话：1 次人类提问 = 1 个真实轮次，子代理只留锚点。
    assert.equal(parent.user_visible, true);
    assert.equal(parent.execution_origin, "opencode");
    assert.equal(parent.turns.length, 1);
    const [turn] = parent.turns;
    assert.equal(turn.turn_index, 0);
    assert.equal(turn.user_text, "派发子任务审查代码");
    assert.equal(turn.turn_kind, undefined);
    assert.equal(turn.parent_turn_id, undefined);
    assert.deepEqual(turn.parts.map((part) => part.kind), ["text", "subagent", "text"]);
    assert.equal(turn.parts.at(-1).text, "主智能体继续：综合子任务审查，PR符合规范。");

    const anchor = turn.parts[1];
    assert.equal(anchor.role, "assistant");
    assert.equal(anchor.status, "completed");
    assert.equal(anchor.language, null);
    assert.equal(anchor.command, null);
    assert.equal(anchor.cwd, null);
    assert.equal(anchor.exit_code, null);
    assert.equal(anchor.source_execution_id, "call-task-1");
    assert.equal(anchor.content_card, undefined, "锚点不得自带 content_card");
    assert.equal(
      anchor.text,
      "[委派任务] 代码审查子代理\n[汇报结论] 审查完成：没有发现类型安全问题。",
    );
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.child_external_id, child.external_id);
    assert.equal(anchorMeta.child_external_id, "session-sub-1");
    assert.equal(anchorMeta.agent_role, "general");
    assert.equal(anchorMeta.title, "代码审查子代理");
    assert.equal(anchorMeta.status, "completed");
    assert.equal(anchorMeta.step_count, 1);
    assert.equal(anchorMeta.spawn_anchor, "call-task-1");
    assert.equal(anchorMeta.report_summary, "审查完成：没有发现类型安全问题。");
    assert.equal(anchorMeta.content_card, undefined);

    // 子会话：隐藏、独立从属、#T1 承载全量委派 Prompt。
    assert.equal(child.user_visible, false);
    assert.equal(child.execution_origin, "subagent");
    assert.equal(child.title, "代码审查子代理");
    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].turn_index, 0);
    assert.equal(child.turns[0].turn_kind, undefined);
    assert.equal(child.turns[0].user_text, "逐行审查 src/main.ts 的变更");
    assert.ok(child.turns[0].parts.some((part) => part.text?.includes("没有发现类型安全问题")));
    assert.deepEqual(JSON.parse(child.execution_purpose), {
      parent_external_id: "session-parent-1",
      parent_turn_index: 0,
      agent_role: "general",
      spawn_anchor: "call-task-1",
    });

    // list_sessions 必须同时给出父/子描述符（顶层过滤交给后端 user_visible）。
    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: dbPath }, params: {} }),
    });
    assert.equal(listResult.status, 0, listResult.stderr);
    const listMessages = listResult.stdout.trim().split("\n").map((line) => JSON.parse(line));
    const listedIds = listMessages
      .filter((entry) => entry.type === "item")
      .map((entry) => entry.item.external_id)
      .sort();
    assert.deepEqual(listedIds, ["session-parent-1", "session-sub-1"]);

    // 直接读取子会话：返回子会话本身，溯源信息与打包时一致。
    const directSessions = readFixtureSessions(dbPath, { session_id: "session-sub-1" });
    assert.equal(directSessions.length, 1);
    const direct = directSessions[0];
    assert.equal(direct.external_id, "session-sub-1");
    assert.equal(direct.user_visible, false);
    assert.equal(direct.execution_origin, "subagent");
    assert.deepEqual(JSON.parse(direct.execution_purpose), JSON.parse(child.execution_purpose));
    assert.equal(direct.turns.length, 1);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps subsequent questions as standard turns after a subagent dispatch", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-multiturn-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-multi.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-multi', 'Multi-turn session', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-child', 'Subtask worker (@reviewer subagent)', '/tmp/project', '2026-08-06T00:01:00Z', 'session-multi');",
      `INSERT INTO message VALUES ('msg-q1', 'session-multi', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-q1', 'msg-q1', 'session-multi', '${sqlString(JSON.stringify({ type: "text", text: "Question 1: Fix bug" }))}');`,
      `INSERT INTO message VALUES ('msg-t1', 'session-multi', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:20Z" } }))}');`,
      `INSERT INTO part VALUES ('part-t1', 'msg-t1', 'session-multi', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-task-q1",
        state: {
          status: "completed",
          input: { description: "Subtask worker", prompt: "Subtask execution details", subagent_type: "reviewer" },
          output: "Subtask finished",
          metadata: { sessionId: "session-child" },
        },
      }))}');`,
      `INSERT INTO message VALUES ('msg-c1', 'session-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c1', 'msg-c1', 'session-child', '${sqlString(JSON.stringify({ type: "text", text: "Subtask execution details" }))}');`,
      `INSERT INTO message VALUES ('msg-c2', 'session-child', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:50Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c2', 'msg-c2', 'session-child', '${sqlString(JSON.stringify({ type: "text", text: "Subtask finished" }))}');`,
      `INSERT INTO message VALUES ('msg-a1', 'session-multi', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:01:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-a1', 'msg-a1', 'session-multi', '${sqlString(JSON.stringify({ type: "text", text: "Question 1 resolved" }))}');`,
      `INSERT INTO message VALUES ('msg-q2', 'session-multi', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:05:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-q2', 'msg-q2', 'session-multi', '${sqlString(JSON.stringify({ type: "text", text: "Question 2: What is the weather today in Tokyo?" }))}');`,
      `INSERT INTO message VALUES ('msg-a2', 'session-multi', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:05:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-a2', 'msg-a2', 'session-multi', '${sqlString(JSON.stringify({ type: "text", text: "Tokyo is sunny." }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    assert.equal(session.external_id, "session-multi");
    assert.equal(session.turns.length, 2, "两次人类提问只能产生两个真实轮次");

    const [q1Turn, q2Turn] = session.turns;
    assert.equal(q1Turn.user_text, "Question 1: Fix bug");
    assert.deepEqual(q1Turn.parts.map((part) => part.kind), ["subagent", "text"]);
    assert.equal(JSON.parse(q1Turn.parts[0].metadata_json).child_external_id, "session-child");
    assert.equal(q1Turn.parts.at(-1).text, "Question 1 resolved");

    assert.equal(q2Turn.turn_index, 1);
    assert.equal(q2Turn.user_text, "Question 2: What is the weather today in Tokyo?");
    assert.equal(q2Turn.turn_kind, undefined);
    assert.equal(q2Turn.parent_turn_id, undefined);
    assert.deepEqual(q2Turn.parts.map((part) => part.kind), ["text"]);

    const child = readFixtureSessions(dbPath).find((entry) => entry.external_id === "session-child");
    assert.ok(child);
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.parent_turn_index, 0);
    assert.equal(purpose.spawn_anchor, "call-task-q1");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps child #T1 prompt non-empty when the delegation prompt is whitespace-only", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-ws-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-ws.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-ws-parent', 'Parent session', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-ws-child', '   ', '/tmp/project', '2026-08-06T00:01:00Z', 'session-ws-parent');",
      `INSERT INTO message VALUES ('msg-p1', 'session-ws-parent', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p1', 'msg-p1', 'session-ws-parent', '${sqlString(JSON.stringify({ type: "text", text: "Parent task" }))}');`,
      `INSERT INTO message VALUES ('msg-p2', 'session-ws-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:10Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p2', 'msg-p2', 'session-ws-parent', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-ws",
        state: { status: "completed", input: { description: "   ", prompt: "   \t\n  " }, output: "子代理已结束。", metadata: { sessionId: "session-ws-child" } },
      }))}');`,
      `INSERT INTO message VALUES ('msg-c1', 'session-ws-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c1', 'msg-c1', 'session-ws-child', '${sqlString(JSON.stringify({ type: "text", text: "   \t\n  " }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-ws-parent");
    const child = sessions.find((entry) => entry.external_id === "session-ws-child");
    assert.ok(parent);
    assert.ok(child);
    const anchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "派发步必须留下锚点");
    assert.equal(anchor.source_execution_id, "call-ws");
    assert.equal(JSON.parse(anchor.metadata_json).child_external_id, "session-ws-child");
    assert.ok(child.turns.length > 0);
    assert.ok(child.turns[0].user_text && child.turns[0].user_text.trim().length > 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode derives agent role from the subagent title suffix and keeps the task description as title", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-role-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-role.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-role-parent', 'Parent session', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-role-child', '查找PDF中的医保代码 (@general subagent)', '/tmp/project', '2026-08-06T00:01:00Z', 'session-role-parent');",
      `INSERT INTO message VALUES ('msg-rp', 'session-role-parent', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-rp', 'msg-rp', 'session-role-parent', '${sqlString(JSON.stringify({ type: "text", text: "Parent task" }))}');`,
      `INSERT INTO message VALUES ('msg-rt', 'session-role-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:10Z" } }))}');`,
      `INSERT INTO part VALUES ('part-rt', 'msg-rt', 'session-role-parent', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-role",
        state: { status: "completed", input: { description: "查找PDF中的医保代码", prompt: "查找PDF中的医保代码" }, output: "找到 3 处", metadata: { sessionId: "session-role-child" } },
      }))}');`,
      `INSERT INTO message VALUES ('msg-rc', 'session-role-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-rc', 'msg-rc', 'session-role-child', '${sqlString(JSON.stringify({ type: "text", text: "查找PDF中的医保代码" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-role-parent");
    const child = sessions.find((entry) => entry.external_id === "session-role-child");
    const anchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.agent_role, "general", "角色来自标题里的 (@type subagent)");
    assert.equal(anchorMeta.title, "查找PDF中的医保代码");
    assert.equal(child.title, "查找PDF中的医保代码");
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.agent_role, "general");
    assert.equal(purpose.parent_external_id, "session-role-parent");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode leaves agent role empty when subagent title carries no type suffix", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-notype-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-notype.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-nt-parent', 'Parent session', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-nt-child', '自由命名的子任务', '/tmp/project', '2026-08-06T00:01:00Z', 'session-nt-parent');",
      `INSERT INTO message VALUES ('msg-ntp', 'session-nt-parent', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ntp', 'msg-ntp', 'session-nt-parent', '${sqlString(JSON.stringify({ type: "text", text: "Parent task" }))}');`,
      `INSERT INTO message VALUES ('msg-ntt', 'session-nt-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:10Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ntt', 'msg-ntt', 'session-nt-parent', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-notype",
        state: { status: "completed", input: { description: "自由命名的子任务", prompt: "自由命名的子任务" }, output: "已完成", metadata: { sessionId: "session-nt-child" } },
      }))}');`,
      `INSERT INTO message VALUES ('msg-ntc', 'session-nt-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ntc', 'msg-ntc', 'session-nt-child', '${sqlString(JSON.stringify({ type: "text", text: "自由命名的子任务" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-nt-parent");
    const child = sessions.find((entry) => entry.external_id === "session-nt-child");
    const anchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.agent_role, undefined, "取不到角色时必须留空，不能伪造常量角色");
    assert.equal(anchorMeta.title, "自由命名的子任务");
    assert.equal(child.title, "自由命名的子任务");
    assert.equal(JSON.parse(child.execution_purpose).agent_role, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps every child round as a real turn inside the hidden child session", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-merge-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-merge.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-merge-parent', '主任务', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-merge-child', '核对迁移脚本 (@reviewer subagent)', '/tmp/project', '2026-08-06T00:05:00Z', 'session-merge-parent');",
      `INSERT INTO message VALUES ('msg-p1', 'session-merge-parent', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p1', 'msg-p1', 'session-merge-parent', '${sqlString(JSON.stringify({ type: "text", text: "派发子代理核对迁移脚本" }))}');`,
      `INSERT INTO message VALUES ('msg-p2', 'session-merge-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:10Z" } }))}');`,
      `INSERT INTO part VALUES ('part-p2', 'msg-p2', 'session-merge-parent', '${sqlString(JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-merge",
        state: { status: "completed", input: { description: "核对迁移脚本", prompt: "先核对索引", subagent_type: "reviewer" }, output: "已启动", metadata: { sessionId: "session-merge-child" } },
      }))}');`,
      `INSERT INTO message VALUES ('msg-c1', 'session-merge-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:01:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c1', 'msg-c1', 'session-merge-child', '${sqlString(JSON.stringify({ type: "text", text: "先核对索引" }))}');`,
      `INSERT INTO message VALUES ('msg-c2', 'session-merge-child', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:02:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c2', 'msg-c2', 'session-merge-child', '${sqlString(JSON.stringify({ type: "text", text: "索引核对完成。" }))}');`,
      `INSERT INTO message VALUES ('msg-c3', 'session-merge-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:03:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c3', 'msg-c3', 'session-merge-child', '${sqlString(JSON.stringify({ type: "text", text: "再核对外键" }))}');`,
      `INSERT INTO message VALUES ('msg-c4', 'session-merge-child', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:04:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c4', 'msg-c4', 'session-merge-child', '${sqlString(JSON.stringify({ type: "text", text: "外键核对完成：无违规。" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-merge-parent");
    const child = sessions.find((entry) => entry.external_id === "session-merge-child");
    assert.equal(parent.turns.length, 1, "子会话的多轮不能外溢成父会话的伪轮次");
    assert.equal(parent.turns[0].parts.filter((part) => part.kind === "subagent").length, 1);

    assert.deepEqual(
      child.turns.map((turn) => turn.user_text),
      ["先核对索引", "再核对外键"],
      "子会话内部保持真实轮次，不折叠成 subagent Turn",
    );
    assert.deepEqual(
      child.turns.map((turn) => turn.turn_index),
      [0, 1],
    );
    for (const turn of child.turns) {
      assert.equal(turn.turn_kind, undefined);
      assert.equal(turn.parent_turn_id, undefined);
    }

    const anchorMeta = JSON.parse(parent.turns[0].parts.find((part) => part.kind === "subagent").metadata_json);
    assert.equal(anchorMeta.agent_role, "reviewer");
    assert.equal(anchorMeta.report_summary, "外键核对完成：无违规。");
    assert.equal(anchorMeta.step_count, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode pairs task steps with child sessions in dispatch order when session id metadata is absent", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-order-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode-order.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-order-parent', '顺序派发', '/tmp/project', '2026-08-06T00:10:00Z', NULL);",
      "INSERT INTO session VALUES ('session-order-a', '第一个子任务 (@general subagent)', '/tmp/project', '2026-08-06T00:02:00Z', 'session-order-parent');",
      "INSERT INTO session VALUES ('session-order-b', '第二个子任务 (@general subagent)', '/tmp/project', '2026-08-06T00:04:00Z', 'session-order-parent');",
      `INSERT INTO message VALUES ('msg-op', 'session-order-parent', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-op', 'msg-op', 'session-order-parent', '${sqlString(JSON.stringify({ type: "text", text: "并行派发两个子任务" }))}');`,
      `INSERT INTO message VALUES ('msg-ot1', 'session-order-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:10Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ot1', 'msg-ot1', 'session-order-parent', '${sqlString(JSON.stringify({ type: "tool", tool: "task", callID: "call-first", state: { status: "completed", input: { description: "第一个子任务", prompt: "任务一" }, output: "完成一" } }))}');`,
      `INSERT INTO message VALUES ('msg-ot2', 'session-order-parent', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:20Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ot2', 'msg-ot2', 'session-order-parent', '${sqlString(JSON.stringify({ type: "tool", tool: "task", callID: "call-second", state: { status: "completed", input: { description: "第二个子任务", prompt: "任务二" }, output: "完成二" } }))}');`,
      `INSERT INTO message VALUES ('msg-oa1', 'session-order-a', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:01:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-oa1', 'msg-oa1', 'session-order-a', '${sqlString(JSON.stringify({ type: "text", text: "任务一" }))}');`,
      `INSERT INTO message VALUES ('msg-oa2', 'session-order-a', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:01:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-oa2', 'msg-oa2', 'session-order-a', '${sqlString(JSON.stringify({ type: "text", text: "结果一" }))}');`,
      `INSERT INTO message VALUES ('msg-ob1', 'session-order-b', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:03:00Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ob1', 'msg-ob1', 'session-order-b', '${sqlString(JSON.stringify({ type: "text", text: "任务二" }))}');`,
      `INSERT INTO message VALUES ('msg-ob2', 'session-order-b', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:03:30Z" } }))}');`,
      `INSERT INTO part VALUES ('part-ob2', 'msg-ob2', 'session-order-b', '${sqlString(JSON.stringify({ type: "text", text: "结果二" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-order-parent");
    const anchors = parent.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(anchors.length, 2, "两个派发步必须各留一个锚点");

    const firstMeta = JSON.parse(anchors[0].metadata_json);
    const secondMeta = JSON.parse(anchors[1].metadata_json);
    assert.equal(firstMeta.child_external_id, "session-order-a");
    assert.equal(firstMeta.spawn_anchor, "call-first");
    assert.equal(firstMeta.report_summary, "结果一");
    assert.equal(secondMeta.child_external_id, "session-order-b");
    assert.equal(secondMeta.spawn_anchor, "call-second");
    assert.equal(secondMeta.report_summary, "结果二");

    const childA = sessions.find((entry) => entry.external_id === "session-order-a");
    const childB = sessions.find((entry) => entry.external_id === "session-order-b");
    assert.equal(firstMeta.child_external_id, childA.external_id);
    assert.equal(secondMeta.child_external_id, childB.external_id);
    assert.equal(JSON.parse(childA.execution_purpose).spawn_anchor, "call-first");
    assert.equal(JSON.parse(childB.execution_purpose).spawn_anchor, "call-second");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode attaches message tokens, provider and host cost to the enclosing turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-usage-col-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const userData = JSON.stringify({ role: "user" });
    const assistantData = JSON.stringify({
      role: "assistant",
      modelID: "claude-3-7-sonnet",
      providerID: "anthropic",
      cost: 0.0035,
      currency: "USD",
      tokens: {
        input: 100,
        output: 50,
        reasoning: 10,
        cache: { read: 20, write: 5 },
        total: 185,
      },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-100', 'Test Session', '/tmp/proj', '2026-10-30T04:00:00Z');",
      `INSERT INTO message VALUES ('msg-u1', 'sess-100', 1761806300000, '${sqlString(userData)}');`,
      `INSERT INTO part VALUES ('p-u1', 'msg-u1', 'sess-100', 1761806300000, '${sqlString(JSON.stringify({ type: "text", text: "Explain the caching layer" }))}');`,
      `INSERT INTO message VALUES ('msg-42', 'sess-100', 1761806400000, '${sqlString(assistantData)}');`,
      `INSERT INTO part VALUES ('p-a1', 'msg-42', 'sess-100', 1761806400000, '${sqlString(JSON.stringify({ type: "text", text: "It caches parsed parts." }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];
    assert.equal(turn.model, "claude-3-7-sonnet");
    assert.deepEqual(turn.usage, {
      input_tokens: 100,
      output_tokens: 50,
      cache_read_tokens: 20,
      cache_write_tokens: 5,
      reasoning_tokens: 10,
      provider: "anthropic",
      host_reported_cost: 0.0035,
      host_reported_currency: "USD",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode accumulates tokens from multiple assistant messages into one turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-usage-multi-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const userData = JSON.stringify({ role: "user" });
    const a1 = JSON.stringify({ role: "assistant", modelID: "gpt-4o", tokens: { input: 40, output: 10 } });
    const a2 = JSON.stringify({ role: "assistant", tokens: { input: 60, output: 20, reasoning: 5, cache: { read: 7, write: 3 } } });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-200', 'Test', '/tmp', '2026-10-30T04:10:00Z');",
      `INSERT INTO message VALUES ('msg-u1', 'sess-200', 1761807000000, '${sqlString(userData)}');`,
      `INSERT INTO part VALUES ('p-u1', 'msg-u1', 'sess-200', 1761807000000, '${sqlString(JSON.stringify({ type: "text", text: "Two steps please" }))}');`,
      `INSERT INTO message VALUES ('msg-a1', 'sess-200', 1761807001000, '${sqlString(a1)}');`,
      `INSERT INTO part VALUES ('p-a1', 'msg-a1', 'sess-200', 1761807001000, '${sqlString(JSON.stringify({ type: "text", text: "Step one" }))}');`,
      `INSERT INTO message VALUES ('msg-a2', 'sess-200', 1761807002000, '${sqlString(a2)}');`,
      `INSERT INTO part VALUES ('p-a2', 'msg-a2', 'sess-200', 1761807002000, '${sqlString(JSON.stringify({ type: "text", text: "Step two" }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    assert.equal(session.turns.length, 1);
    assert.deepEqual(session.turns[0].usage, {
      input_tokens: 100,
      output_tokens: 30,
      cache_read_tokens: 7,
      cache_write_tokens: 3,
      reasoning_tokens: 5,
      provider: "opencode",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode omits usage when every token counter is zero", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-usage-zero-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const userData = JSON.stringify({ role: "user" });
    const assistantData = JSON.stringify({ role: "assistant", tokens: { input: 0, output: 0, total: 0 } });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-z', 'Test', '/tmp', '2026-10-30T04:20:00Z');",
      `INSERT INTO message VALUES ('msg-u1', 'sess-z', 1761808000000, '${sqlString(userData)}');`,
      `INSERT INTO part VALUES ('p-u1', 'msg-u1', 'sess-z', 1761808000000, '${sqlString(JSON.stringify({ type: "text", text: "Zero token turn" }))}');`,
      `INSERT INTO message VALUES ('msg-a1', 'sess-z', 1761808001000, '${sqlString(assistantData)}');`,
      `INSERT INTO part VALUES ('p-a1', 'msg-a1', 'sess-z', 1761808001000, '${sqlString(JSON.stringify({ type: "text", text: "No usage" }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    assert.equal(session.turns.length, 1);
    assert.equal("usage" in session.turns[0], false);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode no longer dispatches the retired read_usage method", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-no-read-usage-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
    ].join("\n"));

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_usage", source: { location: dbPath }, params: {} }),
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

test("OpenCode adapter is 100% self-contained when copied to an isolated temp directory", () => {
  const isolatedRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-isolated-"));
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-isolated-data-"));
  try {
    const isolatedAdapterDir = path.join(isolatedRoot, "opencode-plugin");
    cpSync(path.join(repositoryRoot, "builtin-assets/adapters/opencode"), isolatedAdapterDir, { recursive: true });
    const isolatedEntry = path.join(isolatedAdapterDir, "adapter.mjs");

    const dbPath = path.join(fixtureRoot, "opencode.db");
    const parentSummary = JSON.stringify({
      role: "user",
      time: { created: "2026-11-26T00:00:00Z" },
      summary: {
        diffs: [{
          file: "src/large.ts",
          status: "modified",
          patch: `@@ -1 +1 @@\n-old\n+${"x".repeat(4096)}`,
        }],
      },
    });
    const parentAssistantData = JSON.stringify({
      role: "assistant",
      modelID: "claude-3-7-sonnet",
      providerID: "anthropic",
      cost: 0.0025,
      currency: "USD",
      time: { created: "2026-11-26T00:00:01Z" },
      tokens: {
        input: 120,
        output: 45,
        reasoning: 10,
        cache: { read: 20, write: 5 },
      },
    });
    const childAssistantData = JSON.stringify({
      role: "assistant",
      modelID: "claude-3-7-sonnet",
      time: { created: "2026-11-26T00:00:03Z" },
    });

    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('iso-parent', 'Isolated Parent', '/tmp/isolated-proj', '2026-11-26T00:00:05Z', NULL);",
      "INSERT INTO session VALUES ('iso-child', 'Inspect subagent (@explore subagent)', '/tmp/isolated-proj', '2026-11-26T00:00:03Z', 'iso-parent');",
      `INSERT INTO message VALUES ('msg-p-u', 'iso-parent', '${sqlString(parentSummary)}');`,
      `INSERT INTO part VALUES ('part-p-u', 'msg-p-u', 'iso-parent', '${sqlString(JSON.stringify({ type: "text", text: "Run isolated checks" }))}');`,
      `INSERT INTO message VALUES ('msg-p-a', 'iso-parent', '${sqlString(parentAssistantData)}');`,
      `INSERT INTO part VALUES ('part-p-cmd', 'msg-p-a', 'iso-parent', '${sqlString(JSON.stringify({ type: "tool", command: "cargo check", output: "clean", callID: "call-cmd-1", status: "completed", exit_code: 0 }))}');`,
      `INSERT INTO part VALUES ('part-p-patch', 'msg-p-a', 'iso-parent', '${sqlString(JSON.stringify({ type: "patch", hash: "patch-iso", files: ["src/large.ts"] }))}');`,
      `INSERT INTO part VALUES ('part-p-task', 'msg-p-a', 'iso-parent', '${sqlString(JSON.stringify({ type: "tool", tool: "task", callID: "call-sub-1", state: { status: "completed", input: { description: "Inspect subagent", subagent_type: "explore", prompt: "Inspect isolated child" }, metadata: { sessionId: "iso-child" }, output: "Child output" } }))}');`,
      `INSERT INTO part VALUES ('part-p-ans', 'msg-p-a', 'iso-parent', '${sqlString(JSON.stringify({ type: "text", text: "Isolated summary complete." }))}');`,
      `INSERT INTO message VALUES ('msg-c-u', 'iso-child', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-11-26T00:00:02Z" } }))}');`,
      `INSERT INTO part VALUES ('part-c-u', 'msg-c-u', 'iso-child', '${sqlString(JSON.stringify({ type: "text", text: "Inspect isolated child" }))}');`,
      `INSERT INTO message VALUES ('msg-c-a', 'iso-child', '${sqlString(childAssistantData)}');`,
      `INSERT INTO part VALUES ('part-c-a', 'msg-c-a', 'iso-child', '${sqlString(JSON.stringify({ type: "text", text: "Child check complete." }))}');`,
    ].join("\n"));

    const runIsolated = (payload, extraEnv = {}) => {
      const result = spawnSync(process.execPath, [isolatedEntry], {
        cwd: isolatedRoot,
        encoding: "utf8",
        input: JSON.stringify(payload),
        env: { ...process.env, ...extraEnv },
      });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    };

    // 1. probe
    const probeEvents = runIsolated({ method: "probe", source: { location: dbPath }, params: {} });
    assert.equal(probeEvents.find((ev) => ev.type === "complete")?.item?.session_count, 0);

    // 2. list_sessions
    const listEvents = runIsolated({ method: "list_sessions", source: { location: dbPath }, params: {} });
    const descriptorIds = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(descriptorIds.sort(), ["iso-child", "iso-parent"]);
    assert.equal(listEvents.find((ev) => ev.type === "complete")?.item?.snapshot_complete, true);

    // 3. read_session (subagents + summary diff budget degradation + turn usage)
    const readEvents = runIsolated(
      { method: "read_session", source: { location: dbPath }, params: {} },
      { ASSETIWEAVE_PATCH_BUDGET_BYTES: "512" },
    );
    const warnings = readEvents.filter((ev) => ev.type === "warning");
    assert.equal(warnings.length, 1);
    assert.match(warnings[0].message, /exceeded safety budget/);

    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    const parentSession = sessions.find((s) => s.external_id === "iso-parent");
    const childSession = sessions.find((s) => s.external_id === "iso-child");
    assert.ok(parentSession, "parent session should be emitted");
    assert.ok(childSession, "child session should be emitted");
    assert.equal(childSession.execution_origin, "subagent");

    const turn = parentSession.turns[0];
    assert.equal(turn.model, "claude-3-7-sonnet");
    assert.deepEqual(turn.usage, {
      input_tokens: 120,
      output_tokens: 45,
      cache_read_tokens: 20,
      cache_write_tokens: 5,
      reasoning_tokens: 10,
      provider: "anthropic",
      host_reported_cost: 0.0025,
      host_reported_currency: "USD",
    });

    const commandPart = turn.parts.find((p) => p.content_card?.kind === "opencode.command");
    const diffPart = turn.parts.find((p) => p.content_card?.kind === "opencode.file-change");
    const subagentPart = turn.parts.find((p) => p.kind === "subagent");
    const answerPart = turn.parts.find((p) => p.content_card?.kind === "opencode.answer");
    assert.ok(commandPart, "opencode.command part should exist");
    assert.ok(diffPart, "opencode.file-change part should exist");
    assert.ok(subagentPart, "subagent anchor part should exist");
    assert.ok(answerPart, "opencode.answer part should exist");
    assert.equal(JSON.parse(subagentPart.metadata_json).child_external_id, "iso-child");
    assert.equal(JSON.parse(diffPart.metadata_json).content_reduced, true);

    // 4. project_command_parts
    const projEvents = runIsolated({
      method: "project_command_parts",
      params: { parts: [{ id: "p1", command: "git status", cwd: "/tmp/proj" }] },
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

function readFixtureSessions(dbPath, params = {}) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({ method: "read_session", source: { location: dbPath }, params }),
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
  return messages.filter((entry) => entry.type === "item").map((entry) => entry.item.session);
}

function readFixtureSession(dbPath, params = {}) {
  const sessions = readFixtureSessions(dbPath, params);
  const session = sessions[0];
  assert.ok(session);
  return session;
}

function runSqlite(dbPath, sql) {
  const result = spawnSync("sqlite3", [dbPath], { encoding: "utf8", input: sql });
  assert.equal(result.status, 0, result.stderr);
}

function sqlString(value) {
  return value.replaceAll("'", "''");
}


test("OpenCode classifies system prompts, strips host envelopes, and keeps subagent briefs neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-system-prompts-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const userMessage = (id, created) => `INSERT INTO message VALUES ('${id}', 'session-classify', '${sqlString(JSON.stringify({ role: "user", time: { created } }))}');`;
    const userPart = (id, messageId, text) => `INSERT INTO part VALUES ('${id}', '${messageId}', 'session-classify', '${sqlString(JSON.stringify({ type: "text", text }))}');`;
    const assistantMessage = (id, created) => `INSERT INTO message VALUES ('${id}', 'session-classify', '${sqlString(JSON.stringify({ role: "assistant", time: { created } }))}');`;
    const assistantPart = (id, messageId, text) => `INSERT INTO part VALUES ('${id}', '${messageId}', 'session-classify', '${sqlString(JSON.stringify({ type: "text", text }))}');`;

    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-classify', 'Classify fixture', '/tmp/project', '2026-08-06T00:00:06Z', NULL);",
      userMessage("m1", "2026-08-06T00:00:00Z"),
      userPart("p1", "m1", "请解释 <div>example</div> 的语义"),
      assistantMessage("m2", "2026-08-06T00:00:01Z"),
      assistantPart("p2", "m2", "它是块级元素。"),
      userMessage("m3", "2026-08-06T00:00:02Z"),
      userPart("p3", "m3", "<t3_code_instructions>host</t3_code_instructions>\n\n重构同步管线。"),
      assistantMessage("m4", "2026-08-06T00:00:03Z"),
      assistantPart("p4", "m4", "同步管线已重构。"),
      userMessage("m5", "2026-08-06T00:00:04Z"),
      userPart("p5", "m5", "<task-notification>\n<summary>Rust tests passed</summary>\n</task-notification>"),
      assistantMessage("m6", "2026-08-06T00:00:05Z"),
      assistantPart("p6", "m6", "收到通知。"),
      "INSERT INTO session VALUES ('session-child-classify', 'Child (@worker subagent)', '/tmp/project', '2026-08-06T00:00:08Z', 'session-classify');",
      `INSERT INTO message VALUES ('cm1', 'session-child-classify', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:07Z" } }))}');`,
      `INSERT INTO part VALUES ('cp1', 'cm1', 'session-child-classify', '${sqlString(JSON.stringify({ type: "text", text: "<task-notification>delegation brief</task-notification>" }))}');`,
      `INSERT INTO message VALUES ('cm2', 'session-child-classify', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:08Z" } }))}');`,
      `INSERT INTO part VALUES ('cp2', 'cm2', 'session-child-classify', '${sqlString(JSON.stringify({ type: "text", text: "子代理完成。" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    const parent = sessions.find((entry) => entry.external_id === "session-classify");
    assert.ok(parent);
    assert.equal(parent.turns.length, 3);
    assert.match(parent.turns[0].user_text, /<div>example<\/div>/);
    assert.equal(parent.turns[0].prompt_kind, undefined);
    assert.equal(parent.turns[1].user_text, "重构同步管线。");
    assert.equal(parent.turns[1].prompt_kind, undefined);
    assert.ok(parent.turns[1].parts.some((part) => part.content_card?.kind === "prompt_envelope"));
    assert.equal(parent.turns[2].prompt_kind, "system");
    assert.equal(parent.turns[2].prompt_tag, "task-notification");
    assert.match(parent.turns[2].title ?? "", /Rust tests passed/);

    const child = sessions.find((entry) => entry.external_id === "session-child-classify");
    assert.ok(child);
    assert.equal(child.execution_origin, "subagent");
    assert.equal(child.turns[0].prompt_kind, undefined, "子代理委派 Prompt 永不为系统轮");
    assert.equal(child.turns[0].prompt_tag, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode compacts consecutive read, grep, and safe piped bash into one ambient part while isolating failures", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-ambient-batch-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const toolPart = (id, msgId, payload) => `INSERT INTO part VALUES ('${id}', '${msgId}', 'session-ambient', '${sqlString(JSON.stringify(payload))}');`;
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-ambient', 'Ambient fixture', '/tmp/project', '2026-08-06T00:00:05Z');",
      `INSERT INTO message VALUES ('m-u1', 'session-ambient', '${sqlString(JSON.stringify({ role: "user", time: { created: "2026-08-06T00:00:00Z" } }))}');`,
      `INSERT INTO part VALUES ('p-u1', 'm-u1', 'session-ambient', '${sqlString(JSON.stringify({ type: "text", text: "探查代码" }))}');`,
      `INSERT INTO message VALUES ('m-a1', 'session-ambient', '${sqlString(JSON.stringify({ role: "assistant", time: { created: "2026-08-06T00:00:01Z" } }))}');`,
      toolPart("p-1", "m-a1", {
        type: "tool",
        tool: "read",
        callID: "oc-read-1",
        state: { status: "completed", input: { filePath: "/tmp/project/src/a.ts", offset: 1, limit: 25 }, output: "const a = 1;" },
      }),
      toolPart("p-2", "m-a1", {
        type: "tool",
        tool: "grep",
        callID: "oc-grep-2",
        state: { status: "completed", input: { pattern: "auth", path: "/tmp/project/src" }, output: "src/a.ts:1" },
      }),
      toolPart("p-3", "m-a1", {
        type: "tool",
        tool: "bash",
        callID: "oc-bash-3",
        state: {
          status: "completed",
          input: { command: 'rg -n "foo" src 2>/dev/null | head -n 40', cwd: "/tmp/project" },
          output: "src/b.ts:2",
          metadata: { exit: 0 },
        },
      }),
      toolPart("p-4", "m-a1", {
        type: "tool",
        tool: "read",
        callID: "oc-fail",
        text: "ENOENT: missing",
        state: { status: "error", input: { filePath: "/tmp/project/src/missing.ts" }, output: "ENOENT: missing" },
      }),
      toolPart("p-5", "m-a1", {
        type: "tool",
        tool: "glob",
        callID: "oc-glob-4",
        state: { status: "completed", input: { pattern: "*.rs", path: "/tmp/project/src" }, output: "src/main.rs" },
      }),
    ].join("\n"));

    const session = readFixtureSession(dbPath);
    const parts = session.turns[0].parts;
    const ambientParts = parts.filter((part) => part.content_card?.kind === "opencode.ambient");
    assert.equal(ambientParts.length, 2);

    assert.deepEqual(ambientParts[0].text.split("\n"), [
      "Read /tmp/project/src/a.ts#L1-25",
      'Search "auth" @ /tmp/project/src',
      'Search "foo" @ /tmp/project/src',
    ]);
    assert.equal(JSON.parse(ambientParts[0].metadata_json).batch_count, 3);

    const failedResult = parts.find((part) => part.source_execution_id === "oc-fail");
    assert.ok(failedResult);
    assert.equal(failedResult.content_card.kind, "opencode.result");
    assert.equal(failedResult.status, "error");
    assert.equal(failedResult.text, "ENOENT: missing");

    assert.equal(ambientParts[1].text, "Find *.rs @ /tmp/project/src");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode reads v2 session_v2/session_message/session_part schema with ISO timestamps, tools, and edit diffs", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-v2-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const hugeBase64 = "A".repeat(4096);
    const createdMs = Date.parse("2026-12-15T01:30:00.000Z");
    const completedMs = Date.parse("2026-12-15T01:36:47.442Z");
    runSqlite(dbPath, [
      "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);",
      "CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);",
      "CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT, PRIMARY KEY (message_id, ordinal));",
      `INSERT INTO session_v2 VALUES ('ses_v2_only', 'p1', NULL, 'OpenCode v2 会话', '/tmp/v2-proj', ${createdMs}, ${completedMs});`,
      `INSERT INTO session_message VALUES ('m-u1', 'ses_v2_only', 'user', 1, ${createdMs}, ${createdMs}, '${sqlString(JSON.stringify({
        time: { created: createdMs },
        text: "请检查并更新入口文件",
        files: [{ data: hugeBase64, mime: "image/png" }],
      }))}');`,
      `INSERT INTO session_message VALUES ('m-a1', 'ses_v2_only', 'assistant', 2, ${createdMs + 1000}, ${completedMs}, '${sqlString(JSON.stringify({
        time: { created: createdMs + 1000, completed: completedMs },
        model: { id: "deepseek-v4.1-flash-free", providerID: "opencode" },
        tokens: { input: 120, output: 45, reasoning: 10, cache: { read: 300, write: 0 } },
        content: [],
      }))}');`,
      `INSERT INTO session_message VALUES ('m-idle', 'ses_v2_only', 'idle', 3, ${completedMs}, ${completedMs}, '${sqlString(JSON.stringify({ outcome: "succeeded" }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 0, 'reasoning', NULL, ${createdMs + 1100}, ${createdMs + 1200}, '${sqlString(JSON.stringify({ type: "reasoning", text: "internal thought" }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 1, 'tool', 'call-read', ${createdMs + 1300}, ${createdMs + 1400}, '${sqlString(JSON.stringify({
        type: "tool",
        id: "call-read",
        name: "read",
        state: { status: "completed", input: { path: "/tmp/v2-proj/src/index.ts", limit: 50 }, content: [{ type: "text", text: "console.log(1);" }] },
      }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 2, 'tool', 'call-shell', ${createdMs + 1500}, ${createdMs + 1600}, '${sqlString(JSON.stringify({
        type: "tool",
        id: "call-shell",
        name: "shell",
        state: {
          status: "completed",
          input: { command: "pnpm test", workdir: "/tmp/v2-proj" },
          content: [{ type: "text", text: "all tests passed" }],
          metadata: { exit: 0 },
        },
      }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 3, 'tool', 'call-edit', ${createdMs + 1700}, ${createdMs + 1800}, '${sqlString(JSON.stringify({
        type: "tool",
        id: "call-edit",
        name: "edit",
        state: {
          status: "completed",
          input: { path: "/tmp/v2-proj/src/index.ts", oldString: "1", newString: "2" },
          content: [{ type: "text", text: "Edited src/index.ts" }],
          metadata: {
            files: [{
              file: "src/index.ts",
              status: "modified",
              patch: "Index: src/index.ts\n===================================================================\n--- src/index.ts\n+++ src/index.ts\n@@ -1 +1 @@\n-console.log(1);\n+console.log(2);\n",
            }],
          },
        },
      }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 4, 'tool', 'call-err', ${createdMs + 1900}, ${createdMs + 2000}, '${sqlString(JSON.stringify({
        type: "tool",
        id: "call-err",
        name: "question",
        state: { status: "error", input: { questions: [] }, error: { type: "aborted", message: "Tool execution interrupted" } },
      }))}');`,
      `INSERT INTO session_part VALUES ('m-a1', 'ses_v2_only', 5, 'text', NULL, ${createdMs + 2100}, ${completedMs}, '${sqlString(JSON.stringify({
        type: "text",
        text: "已完成更新。",
      }))}');`,
    ].join("\n"));

    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: dbPath }, params: {} }),
    });
    assert.equal(listResult.status, 0, listResult.stderr);
    const descriptors = listResult.stdout.trim().split("\n")
      .map((line) => JSON.parse(line))
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    assert.equal(descriptors.length, 1);
    assert.equal(descriptors[0].external_id, "ses_v2_only");
    assert.equal(descriptors[0].updated_at, "2026-12-15T01:36:47.442Z");

    const session = readFixtureSession(dbPath, { session_id: "ses_v2_only" });
    assert.equal(session.external_id, "ses_v2_only");
    assert.equal(session.project_path, "/tmp/v2-proj");
    assert.equal(session.started_at, "2026-12-15T01:30:00.000Z");
    assert.equal(session.updated_at, "2026-12-15T01:36:47.442Z");
    assert.equal(session.turns.length, 1);

    const [turn] = session.turns;
    assert.equal(turn.user_text, "请检查并更新入口文件");
    assert.equal(turn.model, "deepseek-v4.1-flash-free");
    assert.deepEqual(turn.usage, {
      input_tokens: 120,
      output_tokens: 45,
      cache_read_tokens: 300,
      cache_write_tokens: 0,
      reasoning_tokens: 10,
      provider: "opencode",
    });
    const ambient = turn.parts.find((p) => p.content_card?.kind === "opencode.ambient");
    assert.ok(ambient, "v2 read tool must project to opencode.ambient");
    assert.equal(ambient.text, "Read /tmp/v2-proj/src/index.ts");

    const cmd = turn.parts.find((p) => p.kind === "command");
    assert.ok(cmd);
    assert.equal(cmd.command, "pnpm test");
    assert.equal(cmd.cwd, "/tmp/v2-proj");

    const fileChange = turn.parts.find((p) => p.kind === "file_change");
    assert.ok(fileChange, "v2 edit tool must produce opencode.file-change");
    assert.equal(fileChange.content_card?.kind, "opencode.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/src\/index\.ts b\/src\/index\.ts/m);
    assert.ok(!fileChange.text.includes("Index: src/index.ts"), "redundant jsdiff Index header should be stripped");

    const errPart = turn.parts.find((p) => p.source_execution_id === "call-err");
    assert.ok(errPart);
    assert.equal(errPart.status, "error");
    assert.equal(errPart.text, "Tool execution interrupted");

    const answer = turn.parts.find((p) => p.content_card?.kind === "opencode.answer");
    assert.equal(answer?.text, "已完成更新。");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode merges mixed v1 and v2 tables without regressing untouched v1 sessions", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-mixed-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);",
      "CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);",
      "CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT, PRIMARY KEY (message_id, ordinal));",

      // 1. only_v1
      "INSERT INTO session VALUES ('ses_only_v1', 'Only V1', '/tmp/p', '1796000000000', NULL);",
      `INSERT INTO message VALUES ('m-v1-u', 'ses_only_v1', '${sqlString(JSON.stringify({ role: "user", time: { created: 1796000000000 } }))}');`,
      `INSERT INTO part VALUES ('p-v1-u', 'm-v1-u', 'ses_only_v1', '${sqlString(JSON.stringify({ type: "text", text: "v1 question" }))}');`,
      `INSERT INTO message VALUES ('m-v1-a', 'ses_only_v1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: 1796000005000 } }))}');`,
      `INSERT INTO part VALUES ('p-v1-a', 'm-v1-a', 'ses_only_v1', '${sqlString(JSON.stringify({ type: "text", text: "v1 answer" }))}');`,

      // 2. untouched in_both (same updated_at, 0 session_part -> must preserve v1 parts)
      "INSERT INTO session VALUES ('ses_both_v1', 'Untouched Both', '/tmp/p', '1796100000000', NULL);",
      `INSERT INTO message VALUES ('m-b1-u', 'ses_both_v1', '${sqlString(JSON.stringify({ role: "user", time: { created: 1796100000000 } }))}');`,
      `INSERT INTO part VALUES ('p-b1-u', 'm-b1-u', 'ses_both_v1', '${sqlString(JSON.stringify({ type: "text", text: "both v1 question" }))}');`,
      `INSERT INTO message VALUES ('m-b1-a', 'ses_both_v1', '${sqlString(JSON.stringify({ role: "assistant", time: { created: 1796100005000 } }))}');`,
      `INSERT INTO part VALUES ('p-b1-a', 'm-b1-a', 'ses_both_v1', '${sqlString(JSON.stringify({ type: "text", text: "both v1 rich part answer" }))}');`,
      "INSERT INTO session_v2 VALUES ('ses_both_v1', 'p1', NULL, 'Untouched Both', '/tmp/p', 1796100000000, 1796100000000);",
      `INSERT INTO session_message VALUES ('m-b1-u', 'ses_both_v1', 'user', 1, 1796100000000, 1796100000000, '${sqlString(JSON.stringify({ text: "both v1 question" }))}');`,
      `INSERT INTO session_message VALUES ('m-b1-a', 'ses_both_v1', 'assistant', 2, 1796100005000, 1796100005000, '${sqlString(JSON.stringify({ content: [] }))}');`,

      // 3. resumed in_both (v2 newer + has session_part -> must prefer v2)
      "INSERT INTO session VALUES ('ses_both_v2', 'Resumed Both', '/tmp/p', '1796200000000', NULL);",
      `INSERT INTO message VALUES ('m-r1-u', 'ses_both_v2', '${sqlString(JSON.stringify({ role: "user", time: { created: 1796200000000 } }))}');`,
      `INSERT INTO part VALUES ('p-r1-u', 'm-r1-u', 'ses_both_v2', '${sqlString(JSON.stringify({ type: "text", text: "stale v1" }))}');`,
      "INSERT INTO session_v2 VALUES ('ses_both_v2', 'p1', NULL, 'Resumed Both', '/tmp/p', 1796200000000, 1796300000000);",
      `INSERT INTO session_message VALUES ('m-r2-u', 'ses_both_v2', 'user', 1, 1796300000000, 1796300000000, '${sqlString(JSON.stringify({ text: "resumed v2 prompt" }))}');`,
      `INSERT INTO session_message VALUES ('m-r2-a', 'ses_both_v2', 'assistant', 2, 1796300001000, 1796300005000, '${sqlString(JSON.stringify({ content: [] }))}');`,
      `INSERT INTO session_part VALUES ('m-r2-a', 'ses_both_v2', 0, 'text', NULL, 1796300001000, 1796300005000, '${sqlString(JSON.stringify({ type: "text", text: "resumed v2 answer" }))}');`,

      // 4. only_v2
      "INSERT INTO session_v2 VALUES ('ses_only_v2', 'p1', NULL, 'Only V2', '/tmp/p', 1796400000000, 1796400005000);",
      `INSERT INTO session_message VALUES ('m-v2-u', 'ses_only_v2', 'user', 1, 1796400000000, 1796400000000, '${sqlString(JSON.stringify({ text: "only v2 prompt" }))}');`,
      `INSERT INTO session_message VALUES ('m-v2-a', 'ses_only_v2', 'assistant', 2, 1796400001000, 1796400005000, '${sqlString(JSON.stringify({ content: [] }))}');`,
      `INSERT INTO session_part VALUES ('m-v2-a', 'ses_only_v2', 0, 'text', NULL, 1796400001000, 1796400005000, '${sqlString(JSON.stringify({ type: "text", text: "only v2 answer" }))}');`,
    ].join("\n"));

    const sessions = readFixtureSessions(dbPath);
    assert.deepEqual(sessions.map((s) => s.external_id), [
      "ses_only_v2",
      "ses_both_v2",
      "ses_both_v1",
      "ses_only_v1",
    ]);
    assert.equal(sessions[0].turns[0].parts[0].text, "only v2 answer");
    assert.equal(sessions[1].turns[0].user_text, "resumed v2 prompt");
    assert.equal(sessions[1].turns[0].parts[0].text, "resumed v2 answer");
    assert.equal(sessions[2].turns[0].parts[0].text, "both v1 rich part answer");
    assert.equal(sessions[3].turns[0].parts[0].text, "v1 answer");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode marks explicit final answers before question/interrupted tools and routes synthetic, ignored and OMO frames", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-final-answer-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const message = (id, role) => `INSERT INTO message VALUES ('${id}', 'session-pf', '${sqlString(JSON.stringify({ role }))}');`;
    const part = (id, messageId, payload) => `INSERT INTO part VALUES ('${id}', '${messageId}', 'session-pf', '${sqlString(JSON.stringify(payload))}');`;
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-pf', 'Final answer fixture', '/tmp/project', '2026-08-06T00:00:20Z', NULL);",
      message("m1", "user"),
      part("p1", "m1", { type: "text", text: "请确认配置" }),
      message("m2", "assistant"),
      part("p2", "m2", { type: "text", text: "配置已确认，请选择下一步。" }),
      message("m3", "assistant"),
      part("p3", "m3", { type: "tool", tool: "question", callID: "q-1", state: { status: "pending", input: { questions: [{ question: "继续吗" }] } } }),
      message("m5", "user"),
      part("p5", "m5", { type: "text", text: "执行后台任务" }),
      message("m6", "assistant"),
      part("p6", "m6", { type: "text", text: "任务已完成，结果如下。" }),
      part("p7", "m6", { type: "tool", tool: "bash", callID: "call-bg", state: { status: "error", input: { command: "sleep 1" }, output: "Tool execution interrupted", error: { message: "Tool execution interrupted" } } }),
      message("m-ign", "user"),
      part("p-ign", "m-ign", { type: "text", text: "ignored noise", ignored: true }),
      message("m-syn", "user"),
      part("p-syn", "m-syn", { type: "text", text: "synthetic continuation", synthetic: true }),
      message("m-omo", "user"),
      part("p-omo", "m-omo", { type: "text", text: "<!-- OMO_INTERNAL_INITIATOR -->\nTodo continuation" }),
      message("m10", "user"),
      part("p10", "m10", { type: "text", text: "派发子代理" }),
      message("m11", "assistant"),
      part("p11", "m11", { type: "tool", tool: "task", callID: "call-sub", state: { status: "running", input: { prompt: "审计模块", subagent_type: "res-1" } } }),
      message("m12", "user"),
      part("p12", "m12", { type: "text", text: "<!-- OMO_INTERNAL_INITIATOR -->\nSubagent task completed: 审计完成" }),
      message("m13", "assistant"),
      part("p13", "m13", { type: "text", text: "收到子代理汇报。" }),
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "session-pf" });
    assert.equal(session.turns.length, 3, "synthetic/ignored/OMO frames must never open human turns");

    const questionTurn = session.turns.find((turn) => turn.user_text === "请确认配置");
    assert.ok(questionTurn);
    const firstAnswer = questionTurn.parts.find((part) => /配置已确认/.test(part.text ?? ""));
    assert.ok(firstAnswer);
    assert.equal(JSON.parse(firstAnswer.metadata_json).is_final_answer, true, "answer before question tool must be marked explicit final answer");

    const interruptedTurn = session.turns.find((turn) => turn.user_text === "执行后台任务");
    assert.ok(interruptedTurn);
    const secondAnswer = interruptedTurn.parts.find((part) => /任务已完成/.test(part.text ?? ""));
    assert.ok(secondAnswer);
    assert.equal(JSON.parse(secondAnswer.metadata_json).is_final_answer, true, "answer before interrupted tool result must be marked explicit final answer");
    const ambientText = interruptedTurn.parts
      .filter((part) => part.content_card?.semantic_role === "ambient" || part.content_card?.kind === "opencode.ambient")
      .map((part) => part.text ?? "")
      .join("\n");
    assert.match(ambientText, /synthetic continuation/);
    assert.match(ambientText, /Todo continuation/);
    assert.equal(interruptedTurn.parts.some((part) => /ignored noise/.test(part.text ?? "")), false);

    const subagentTurn = session.turns.find((turn) => turn.user_text === "派发子代理");
    assert.ok(subagentTurn);
    const anchor = subagentTurn.parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const anchorMeta = JSON.parse(anchor.metadata_json);
    assert.equal(anchorMeta.status, "completed");
    assert.match(anchorMeta.report_summary ?? "", /Subagent task completed/);
    assert.ok(subagentTurn.parts.some((part) => /收到子代理汇报/.test(part.text ?? "")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode v2 marks explicit final answers before trailing question tools", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-v2-final-answer-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const createdMs = Date.parse("2026-12-15T02:00:00.000Z");
    const completedMs = Date.parse("2026-12-15T02:00:05.000Z");
    runSqlite(dbPath, [
      "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);",
      "CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);",
      "CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT, PRIMARY KEY (message_id, ordinal));",
      `INSERT INTO session_v2 VALUES ('ses_v2_pf', 'p1', NULL, 'v2 final answer', '/tmp/v2', ${createdMs}, ${completedMs});`,
      `INSERT INTO session_message VALUES ('m-u', 'ses_v2_pf', 'user', 1, ${createdMs}, ${createdMs}, '${sqlString(JSON.stringify({ time: { created: createdMs }, text: "请确认 v2 配置" }))}');`,
      `INSERT INTO session_message VALUES ('m-a', 'ses_v2_pf', 'assistant', 2, ${createdMs + 1000}, ${completedMs}, '${sqlString(JSON.stringify({ time: { created: createdMs + 1000, completed: completedMs }, content: [] }))}');`,
      `INSERT INTO session_part VALUES ('m-a', 'ses_v2_pf', 0, 'text', NULL, ${createdMs + 1100}, ${createdMs + 1200}, '${sqlString(JSON.stringify({ type: "text", text: "v2 配置已确认，请选择。" }))}');`,
      `INSERT INTO session_part VALUES ('m-a', 'ses_v2_pf', 1, 'tool', 'call-q', ${createdMs + 1300}, ${createdMs + 1400}, '${sqlString(JSON.stringify({ type: "tool", id: "call-q", name: "ask_question", state: { status: "pending", input: { questions: [] } } }))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "ses_v2_pf" });
    assert.equal(session.turns.length, 1);
    const answer = session.turns[0].parts.find((part) => /v2 配置已确认/.test(part.text ?? ""));
    assert.ok(answer);
    assert.equal(JSON.parse(answer.metadata_json).is_final_answer, true);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("OpenCode keeps mixed synthetic user prompts, retains standalone OMO turns with answers, and matches subagent anchors by identity", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-opencode-mixed-synthetic-"));
  try {
    const dbPath = path.join(fixtureRoot, "opencode.db");
    const message = (id, role) => `INSERT INTO message VALUES ('${id}', 'session-mix', '${sqlString(JSON.stringify({ role }))}');`;
    const part = (id, messageId, payload) => `INSERT INTO part VALUES ('${id}', '${messageId}', 'session-mix', '${sqlString(JSON.stringify(payload))}');`;
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('session-mix', 'Mixed synthetic', '/tmp/project', '2026-08-06T00:00:30Z', NULL);",
      message("m0-omo", "user"),
      part("p0-omo", "m0-omo", { type: "text", text: "<!-- OMO_INTERNAL_INITIATOR -->\nStandalone bootstrap" }),
      message("m0-ans", "assistant"),
      part("p0-ans", "m0-ans", { type: "text", text: "Bootstrap answer" }),
      message("m1", "user"),
      part("p1-syn", "m1", { type: "text", text: "attached file context", synthetic: true }),
      part("p1-human", "m1", { type: "text", text: "请分析这段代码" }),
      message("m2", "assistant"),
      part("p2-sub1", "m2", { type: "tool", tool: "task", callID: "call-alpha", state: { status: "running", input: { prompt: "audit alpha", subagent_type: "alpha-agent" }, metadata: { sessionId: "child-alpha" } } }),
      part("p2-sub2", "m2", { type: "tool", tool: "task", callID: "call-beta", state: { status: "running", input: { prompt: "audit beta", subagent_type: "beta-agent" }, metadata: { sessionId: "child-beta" } } }),
      message("m3", "user"),
      part("p3-omo", "m3", { type: "text", text: "<!-- OMO_INTERNAL_INITIATOR -->\nSubagent task completed for child-alpha: alpha report ready" }),
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "session-mix" });
    assert.equal(session.turns.length, 2);
    assert.equal(session.turns[0].prompt_kind, "system");
    assert.ok(session.turns[0].parts.some((p) => /Bootstrap answer/.test(p.text ?? "")));
    assert.equal(session.turns[1].user_text, "请分析这段代码");
    assert.ok(session.turns[1].parts.some((p) => p.content_card?.kind === "opencode.ambient" && /attached file context/.test(p.text ?? "")));
    const subagents = session.turns[1].parts.filter((p) => p.kind === "subagent");
    assert.equal(subagents.length, 2);
    const alphaMeta = JSON.parse(subagents[0].metadata_json);
    const betaMeta = JSON.parse(subagents[1].metadata_json);
    assert.equal(alphaMeta.status, "completed");
    assert.match(alphaMeta.report_summary ?? "", /alpha report ready/);
    assert.equal(betaMeta.status, "running");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});
