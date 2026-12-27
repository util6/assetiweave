import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");

function adapterPath(adapterId) {
  return path.join(repositoryRoot, "builtin-assets/adapters", adapterId, "adapter.mjs");
}

function sqlString(value) {
  return String(value).replaceAll("'", "''");
}

function runSqlite(dbPath, sql) {
  const result = spawnSync("sqlite3", [dbPath], { encoding: "utf8", input: sql });
  assert.equal(result.status, 0, result.stderr);
}

function runAdapter(adapterId, request, env) {
  const result = spawnSync(process.execPath, [adapterPath(adapterId)], {
    encoding: "utf8",
    input: JSON.stringify({ protocol_version: 1, ...request }),
    env: { ...process.env, ...env },
  });
  assert.equal(result.status, 0, `${adapterId}: ${result.stderr}`);
  return result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
}

function descriptorsOf(messages) {
  return messages
    .filter((message) => message.type === "item" && message.item?.kind === "session_descriptor")
    .map((message) => message.item);
}

function sessionsOf(messages) {
  return messages
    .filter((message) => message.type === "item" && message.item?.kind === "session")
    .map((message) => message.item.session);
}

function exerciseContinuation(adapterId, fixture, { env, listRequest, readRequest }) {
  const policyHome = path.join(fixture.root, "home");
  const overrideDir = path.join(policyHome, "adapter-rules");
  const overridePath = path.join(overrideDir, "turn-continuation.json");
  mkdirSync(overrideDir, { recursive: true });
  const runEnv = { HOME: policyHome, ASSETIWEAVE_HOME: policyHome, ...env };

  const readOnce = () => {
    const descriptor = descriptorsOf(runAdapter(adapterId, listRequest, runEnv))[0];
    assert.ok(descriptor, `${adapterId}: descriptor must exist`);
    const session = sessionsOf(runAdapter(adapterId, readRequest(descriptor), runEnv))[0];
    assert.ok(session, `${adapterId}: session must exist`);
    return { descriptor, session };
  };

  // 默认规则：无回答的 T0 + 精确续传短语 T1 合并成一个完整轮次，双端指纹一致且带策略版本。
  const baseline = readOnce();
  assert.equal(baseline.session.turns.length, 1, `${adapterId}: default rules must merge interrupted turns`);
  assert.equal(baseline.session.turns[0].user_text, "检查构建");
  assert.match(baseline.descriptor.version_token, /\|pp17:[0-9a-f]{12}$/);
  assert.equal(baseline.session.source_fingerprint, baseline.descriptor.version_token);

  // 修改本地规则关闭合并：双端指纹必须同时变化，且能无损恢复被合并的两个原始轮次。
  writeFileSync(overridePath, JSON.stringify({ schema_version: 1, enabled: false }));
  const disabled = readOnce();
  assert.notEqual(disabled.descriptor.version_token, baseline.descriptor.version_token);
  assert.notEqual(disabled.session.source_fingerprint, baseline.session.source_fingerprint);
  assert.equal(disabled.session.source_fingerprint, disabled.descriptor.version_token);
  assert.equal(disabled.session.turns.length, 2, `${adapterId}: disabling rules must restore both original turns`);
  assert.deepEqual(disabled.session.turns.map((turn) => turn.user_text), ["检查构建", "继续"]);

  // 撤销本地覆盖后指纹与合并结果恢复原状，证明规则变更可无损往返。
  rmSync(overridePath);
  const restored = readOnce();
  assert.equal(restored.descriptor.version_token, baseline.descriptor.version_token);
  assert.equal(restored.session.source_fingerprint, baseline.session.source_fingerprint);
  assert.equal(restored.session.turns.length, 1);
  assert.equal(restored.session.turns[0].user_text, "检查构建");
}

function withFixture(label, fn) {
  const root = mkdtempSync(path.join(tmpdir(), `assetiweave-continuation-${label}-`));
  try {
    fn({ root });
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
}

test("ZCode continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("zcode", ({ root }) => {
    const dbPath = path.join(root, "zcode.db");
    const userMessage = JSON.stringify({ role: "user" });
    const assistantMessage = JSON.stringify({ role: "assistant" });
    const textPart = (text) => JSON.stringify({ type: "text", text });
    const toolPart = JSON.stringify({
      type: "tool",
      tool: "read",
      state: { status: "completed", input: { filePath: "src/app.js" }, output: "source" },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('zcode-cont', 'ZCode Continuation', 1761806060000, '/tmp/project', NULL);",
      `INSERT INTO message VALUES ('m-u1', 'zcode-cont', 1761806000000, '${sqlString(userMessage)}');`,
      `INSERT INTO part VALUES ('p-u1', 'm-u1', 'zcode-cont', 1761806000000, '${sqlString(textPart("检查构建"))}');`,
      `INSERT INTO message VALUES ('m-a1', 'zcode-cont', 1761806001000, '${sqlString(assistantMessage)}');`,
      `INSERT INTO part VALUES ('p-a1', 'm-a1', 'zcode-cont', 1761806001000, '${sqlString(toolPart)}');`,
      `INSERT INTO message VALUES ('m-u2', 'zcode-cont', 1761806060000, '${sqlString(userMessage)}');`,
      `INSERT INTO part VALUES ('p-u2', 'm-u2', 'zcode-cont', 1761806060000, '${sqlString(textPart("继续"))}');`,
      `INSERT INTO message VALUES ('m-a2', 'zcode-cont', 1761806061000, '${sqlString(assistantMessage)}');`,
      `INSERT INTO part VALUES ('p-a2', 'm-a2', 'zcode-cont', 1761806061000, '${sqlString(textPart("构建通过。"))}');`,
    ].join("\n"));
    exerciseContinuation("zcode", { root }, {
      listRequest: { method: "list_sessions", source: { location: dbPath }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: dbPath },
        params: { session_id: descriptor.external_id },
      }),
    });
  });
});

test("Antigravity continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("antigravity", ({ root }) => {
    const sessionId = "11111111-1111-4111-8111-111111111111";
    const logsDir = path.join(root, "brain", sessionId, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    const transcriptPath = path.join(logsDir, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      { step_index: 0, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>检查构建</USER_REQUEST>" },
      { step_index: 1, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE", created_at: "2026-11-25T01:00:01Z", content: "", thinking: "分析构建步骤" },
      { step_index: 2, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE", created_at: "2026-11-25T01:00:02Z", content: "<USER_REQUEST>继续</USER_REQUEST>" },
      { step_index: 3, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE", created_at: "2026-11-25T01:00:03Z", content: "构建通过。" },
    ].map((step) => JSON.stringify(step)).join("\n"));
    exerciseContinuation("antigravity", { root }, {
      listRequest: { method: "list_sessions", source: { location: root }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: root },
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }),
    });
  });
});

test("Codex continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("codex", ({ root }) => {
    const rolloutPath = path.join(root, "rollout.jsonl");
    const event = (timestamp, type, payload) => JSON.stringify({ timestamp, type, payload });
    writeFileSync(rolloutPath, [
      event("2026-11-25T01:00:00Z", "response_item", {
        type: "message", role: "user", content: [{ type: "input_text", text: "检查构建" }],
      }),
      event("2026-11-25T01:00:01Z", "response_item", {
        type: "function_call", name: "update_plan", call_id: "call-plan-1",
        arguments: JSON.stringify({ plan: [{ step: "检查构建配置", status: "in_progress" }] }),
      }),
      event("2026-11-25T01:00:02Z", "response_item", {
        type: "function_call_output", call_id: "call-plan-1", output: "Plan updated",
      }),
      event("2026-11-25T01:00:03Z", "response_item", {
        type: "message", role: "user", content: [{ type: "input_text", text: "继续" }],
      }),
      event("2026-11-25T01:00:04Z", "response_item", {
        type: "message", role: "assistant", content: [{ type: "output_text", text: "构建通过。" }],
      }),
    ].join("\n"));
    runSqlite(path.join(root, "state_5.sqlite"), [
      "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);",
      `INSERT INTO threads VALUES ('codex-cont', '${sqlString(rolloutPath)}', 'Codex Continuation', '2026-11-25T01:00:04Z');`,
    ].join("\n"));
    exerciseContinuation("codex", { root }, {
      listRequest: { method: "list_sessions", source: { location: root }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: root },
        params: { session_id: descriptor.external_id },
      }),
    });
  });
});

test("Claude Code continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("claude-code", ({ root }) => {
    const sessionPath = path.join(root, "session-cont.jsonl");
    const line = (timestamp, type, message) => JSON.stringify({ timestamp, type, message });
    writeFileSync(sessionPath, [
      line("2026-11-25T01:00:00Z", "user", { role: "user", content: [{ type: "text", text: "检查构建" }] }),
      line("2026-11-25T01:00:01Z", "assistant", { role: "assistant", content: [{ type: "thinking", thinking: "分析构建步骤" }] }),
      line("2026-11-25T01:00:02Z", "user", { role: "user", content: [{ type: "text", text: "继续" }] }),
      line("2026-11-25T01:00:03Z", "assistant", { role: "assistant", content: [{ type: "text", text: "构建通过。" }] }),
    ].join("\n"));
    exerciseContinuation("claude-code", { root }, {
      listRequest: { method: "list_sessions", source: { location: root }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: root },
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }),
    });
  });
});

test("CodeBuddy continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("codebuddy", ({ root }) => {
    const sessionPath = path.join(root, "session-cont.jsonl");
    writeFileSync(sessionPath, [
      { id: "msg-u1", timestamp: 1791000000000, type: "message", role: "user", content: [{ type: "input_text", text: "检查构建" }], cwd: "/project" },
      { id: "reason-1", timestamp: 1791000001000, type: "reasoning", content: [], rawContent: [{ type: "reasoning_text", text: "分析构建步骤" }], cwd: "/project" },
      { id: "msg-u2", timestamp: 1791000002000, type: "message", role: "user", content: [{ type: "input_text", text: "继续" }], cwd: "/project" },
      { id: "msg-a2", timestamp: 1791000003000, type: "message", role: "assistant", content: [{ type: "output_text", text: "构建通过。" }], cwd: "/project" },
    ].map((entry) => JSON.stringify(entry)).join("\n"));
    exerciseContinuation("codebuddy", { root }, {
      listRequest: { method: "list_sessions", source: { location: root }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: root },
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }),
    });
  });
});

test("OpenCode continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  withFixture("opencode", ({ root }) => {
    const dbPath = path.join(root, "opencode.db");
    const message = (role, created) => JSON.stringify({ role, time: { created } });
    const textPart = (text) => JSON.stringify({ type: "text", text });
    const toolPart = JSON.stringify({
      type: "tool",
      tool: "read",
      callID: "read-1",
      state: { status: "completed", input: { filePath: "src/app.js" }, output: "source" },
    });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);",
      "INSERT INTO session VALUES ('opencode-cont', 'OpenCode Continuation', '/tmp/project', '2026-11-25T01:00:03Z', NULL);",
      `INSERT INTO message VALUES ('m-u1', 'opencode-cont', '${sqlString(message("user", "2026-11-25T01:00:00Z"))}');`,
      `INSERT INTO part VALUES ('p-u1', 'm-u1', 'opencode-cont', '${sqlString(textPart("检查构建"))}');`,
      `INSERT INTO message VALUES ('m-a1', 'opencode-cont', '${sqlString(message("assistant", "2026-11-25T01:00:01Z"))}');`,
      `INSERT INTO part VALUES ('p-a1', 'm-a1', 'opencode-cont', '${sqlString(toolPart)}');`,
      `INSERT INTO message VALUES ('m-u2', 'opencode-cont', '${sqlString(message("user", "2026-11-25T01:00:02Z"))}');`,
      `INSERT INTO part VALUES ('p-u2', 'm-u2', 'opencode-cont', '${sqlString(textPart("继续"))}');`,
      `INSERT INTO message VALUES ('m-a2', 'opencode-cont', '${sqlString(message("assistant", "2026-11-25T01:00:03Z"))}');`,
      `INSERT INTO part VALUES ('p-a2', 'm-a2', 'opencode-cont', '${sqlString(textPart("构建通过。"))}');`,
    ].join("\n"));
    exerciseContinuation("opencode", { root }, {
      listRequest: { method: "list_sessions", source: { location: dbPath }, params: {} },
      readRequest: (descriptor) => ({
        method: "read_session",
        source: { location: dbPath },
        params: { session_id: descriptor.external_id },
      }),
    });
  });
});

test("appendPolicyFingerprint returns null for empty tokens and tracks local override changes", async () => {
  const policyHome = mkdtempSync(path.join(tmpdir(), "assetiweave-policy-fingerprint-"));
  const previousHome = process.env.ASSETIWEAVE_HOME;
  process.env.ASSETIWEAVE_HOME = policyHome;
  try {
    const policyModule = await import("../builtin-assets/adapters/common/payload-policy.mjs");
    assert.equal(policyModule.PAYLOAD_POLICY_VERSION, 17);
    assert.equal(policyModule.appendPolicyFingerprint(null), null);
    assert.equal(policyModule.appendPolicyFingerprint(""), null);
    assert.equal(policyModule.appendPolicyFingerprint("   "), null);

    const first = policyModule.appendPolicyFingerprint("token-1");
    const second = policyModule.appendPolicyFingerprint("token-1");
    assert.equal(first, second, "policy fingerprint must be deterministic");
    assert.match(first, /^token-1\|pp17:[0-9a-f]{12}$/);

    const overrideDir = path.join(policyHome, "adapter-rules");
    mkdirSync(overrideDir, { recursive: true });
    const overridePath = path.join(overrideDir, "turn-continuation.json");
    writeFileSync(overridePath, JSON.stringify({ schema_version: 1, max_prompt_chars: 12 }));
    const changed = policyModule.appendPolicyFingerprint("token-1");
    assert.notEqual(changed, first, "local override must change the policy fingerprint");
    assert.match(changed, /^token-1\|pp17:[0-9a-f]{12}$/);
    assert.equal(policyModule.appendPolicyFingerprint("token-2"), `token-2${changed.slice("token-1".length)}`);

    rmSync(overridePath);
    assert.equal(policyModule.appendPolicyFingerprint("token-1"), first);
  } finally {
    if (previousHome === undefined) delete process.env.ASSETIWEAVE_HOME;
    else process.env.ASSETIWEAVE_HOME = previousHome;
    rmSync(policyHome, { force: true, recursive: true });
  }
});

test("Zero-output interrupted turns survive pre-merge filtering and fold into the original human prompt across hosts", () => {
  withFixture("zero-output-interrupt", ({ root }) => {
    const policyHome = path.join(root, "home");
    mkdirSync(policyHome, { recursive: true });
    const runEnv = { HOME: policyHome, ASSETIWEAVE_HOME: policyHome };

    // 1. Codex: turn_aborted on zero-output turn 0 + "继续" -> 1 merged turn keeping original prompt
    const codexDir = path.join(root, "codex");
    mkdirSync(codexDir, { recursive: true });
    const rolloutPath = path.join(codexDir, "rollout-abort.jsonl");
    const codexDb = path.join(codexDir, "state_5.sqlite");
    writeFileSync(rolloutPath, [
      JSON.stringify({ timestamp: "2026-12-20T00:00:00Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Refactor auth.rs into modular components" }] } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:01Z", type: "event_msg", payload: { type: "turn_aborted", reason: "user aborted" } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:05Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: "继续" }] } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:06Z", type: "response_item", payload: { type: "message", role: "assistant", content: [{ type: "output_text", text: "已完成拆分。" }] } }),
    ].join("\n"));
    runSqlite(codexDb, [
      "CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT, title TEXT, updated_at TEXT);",
      `INSERT INTO threads VALUES ('codex-abort', '${sqlString(rolloutPath)}', 'Abort', '2026-12-20T00:00:06Z');`,
    ].join("\n"));
    const codexSession = sessionsOf(runAdapter("codex", {
      method: "read_session",
      source: { location: codexDir },
      params: { session_id: "codex-abort" },
    }, runEnv))[0];
    assert.ok(codexSession);
    assert.equal(codexSession.turns.length, 1);
    assert.equal(codexSession.turns[0].user_text, "Refactor auth.rs into modular components");
    assert.ok(codexSession.turns[0].parts.some((p) => /已完成拆分/.test(p.text ?? "")));

    // 2. Claude Code: [Request interrupted by user] on zero-output turn 0 + "继续" -> 1 merged turn
    const claudeDir = path.join(root, "claude");
    mkdirSync(claudeDir, { recursive: true });
    writeFileSync(path.join(claudeDir, "claude-abort.jsonl"), [
      JSON.stringify({ timestamp: "2026-12-20T00:00:00Z", message: { role: "user", content: [{ type: "text", text: "Refactor auth.rs into modular components" }] } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:01Z", message: { role: "user", content: [{ type: "text", text: "[Request interrupted by user]" }] } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:05Z", message: { role: "user", content: [{ type: "text", text: "继续" }] } }),
      JSON.stringify({ timestamp: "2026-12-20T00:00:06Z", message: { role: "assistant", content: [{ type: "text", text: "已完成拆分。" }] } }),
    ].join("\n"));
    const claudeSession = sessionsOf(runAdapter("claude-code", {
      method: "read_session",
      source: { location: claudeDir },
      params: { session_id: "claude-abort" },
    }, runEnv))[0];
    assert.ok(claudeSession);
    assert.equal(claudeSession.turns.length, 1);
    assert.equal(claudeSession.turns[0].user_text, "Refactor auth.rs into modular components");
    assert.ok(claudeSession.turns[0].parts.some((p) => /已完成拆分/.test(p.text ?? "")));

    // 3. ZCode: zero-output turn 0 + "继续" -> 1 merged turn
    const zcodeDb = path.join(root, "zcode-empty.db");
    runSqlite(zcodeDb, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-abort', 'Abort', 1761806061000, '/tmp/p', NULL);",
      `INSERT INTO message VALUES ('u1', 'z-abort', 1761806000000, '${sqlString(JSON.stringify({ role: "user" }))}');`,
      `INSERT INTO part VALUES ('pu1', 'u1', 'z-abort', 1761806000000, '${sqlString(JSON.stringify({ type: "text", text: "重构登录模块" }))}');`,
      `INSERT INTO message VALUES ('u2', 'z-abort', 1761806060000, '${sqlString(JSON.stringify({ role: "user" }))}');`,
      `INSERT INTO part VALUES ('pu2', 'u2', 'z-abort', 1761806060000, '${sqlString(JSON.stringify({ type: "text", text: "继续" }))}');`,
      `INSERT INTO message VALUES ('a2', 'z-abort', 1761806061000, '${sqlString(JSON.stringify({ role: "assistant" }))}');`,
      `INSERT INTO part VALUES ('pa2', 'a2', 'z-abort', 1761806061000, '${sqlString(JSON.stringify({ type: "text", text: "重构完成。" }))}');`,
    ].join("\n"));
    const zcodeRes = runAdapter("zcode", {
      method: "read_session",
      source: { location: zcodeDb },
      params: { session_id: "z-abort" },
    }, runEnv);
    const zcodeSession = sessionsOf(zcodeRes)[0];
    const zcodeComplete = zcodeRes.find((m) => m.type === "complete");
    assert.ok(zcodeSession);
    assert.equal(zcodeSession.turns.length, 1);
    assert.equal(zcodeComplete.item.turn_count, 1, "complete.item.turn_count must reflect post-merge turn count");
    assert.equal(zcodeSession.turns[0].user_text, "重构登录模块");
  });
});
