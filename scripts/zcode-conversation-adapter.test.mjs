import assert from "node:assert/strict";
import { PAYLOAD_POLICY_VERSION } from "../builtin-assets/adapters/zcode/payload-policy.mjs";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/zcode/adapter.mjs");

function runSqlite(dbPath, sql) {
  const result = spawnSync("sqlite3", [dbPath], { encoding: "utf8", input: sql });
  assert.equal(result.status, 0, result.stderr);
}

function sqlString(value) {
  return String(value).replaceAll("'", "''");
}

function runAdapter(dbPath, method, params = {}) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({
      protocol_version: 1,
      method,
      source: { location: dbPath },
      params,
    }),
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
  return messages;
}

test("ZCode adapter probe succeeds", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-probe-"));
  try {
    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        protocol_version: 1,
        method: "probe",
      }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").filter(Boolean).map((l) => JSON.parse(l));
    const complete = messages.find((m) => m.type === "complete");
    assert.ok(complete);
    assert.equal(complete.item.session_count, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter lists session descriptors", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-list-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('zcode-sess-1', 'Build API', 1761800000000, '/tmp/project', NULL);",
      "INSERT INTO session VALUES ('zcode-sess-2', 'Refactor UI', 1761805000000, '/tmp/project', NULL);",
    ].join("\n"));

    const messages = runAdapter(dbPath, "list_sessions");
    const descriptors = messages
      .filter((m) => m.type === "item" && m.item?.kind === "session_descriptor")
      .map((m) => m.item);
    const complete = messages.find((m) => m.type === "complete");

    assert.equal(descriptors.length, 2);
    const ids = new Set(descriptors.map((d) => d.external_id));
    assert.ok(ids.has("zcode-sess-1"));
    assert.ok(ids.has("zcode-sess-2"));
    assert.ok(descriptors[0].version_token);
    assert.equal(complete?.item?.session_count, 2);
    assert.equal(complete?.item?.snapshot_complete, true);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter reads session with user and assistant turns and parts", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-read-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const userPart = JSON.stringify({ type: "text", text: "How does async/await work in JS?" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    const assistantPart = JSON.stringify({ type: "text", text: "Async/await is syntactic sugar over Promises." });

    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-read-1', 'JS Async', 1761806000000, '/tmp/repo', NULL);",
      `INSERT INTO message VALUES ('msg-u1', 'sess-read-1', 1761806000000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('part-u1', 'msg-u1', 'sess-read-1', 1761806000000, '${sqlString(userPart)}');`,
      `INSERT INTO message VALUES ('msg-a1', 'sess-read-1', 1761806001000, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('part-a1', 'msg-a1', 'sess-read-1', 1761806001000, '${sqlString(assistantPart)}');`,
    ].join("\n"));

    const messages = runAdapter(dbPath, "read_session", { session_id: "sess-read-1" });
    const session = messages.find((m) => m.type === "item" && m.item?.kind === "session")?.item?.session;
    assert.ok(session);
    assert.equal(session.external_id, "sess-read-1");
    assert.equal(session.title, "JS Async");
    assert.equal(session.project_path, "/tmp/repo");
    assert.equal(session.turns.length, 1);
    assert.equal(session.turns[0].user_text, "How does async/await work in JS?");
    assert.ok(session.turns[0].parts.length >= 1);
    assert.equal(session.turns[0].parts[0].text, "Async/await is syntactic sugar over Promises.");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

function readFixtureSession(dbPath, params = {}) {
  const messages = runAdapter(dbPath, "read_session", params);
  const session = messages.find((m) => m.type === "item" && m.item?.kind === "session")?.item?.session;
  assert.ok(session, `session not found in messages: ${JSON.stringify(messages)}`);
  return session;
}

test("ZCode adapter attaches message tokens, provider and host cost to the enclosing turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-usage-col-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const userPart = JSON.stringify({ type: "text", text: "Summarize the release notes" });
    const assistantMsg = JSON.stringify({
      role: "assistant",
      modelID: "zcode-pro-preview",
      providerID: "zcode-cloud",
      cost: 0.005,
      currency: "usd",
      tokens: {
        input: 150,
        output: 60,
        reasoning: 20,
        cache: { read: 30, write: 10 },
        total: 270,
      },
    });
    const assistantPart = JSON.stringify({ type: "text", text: "Release notes summarized." });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-sess-1', 'Test', 1761807000000);",
      `INSERT INTO message VALUES ('msg-u1', 'z-sess-1', 1761807000000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('part-u1', 'msg-u1', 'z-sess-1', 1761807000000, '${sqlString(userPart)}');`,
      `INSERT INTO message VALUES ('msg-a1', 'z-sess-1', 1761807001000, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('part-a1', 'msg-a1', 'z-sess-1', 1761807001000, '${sqlString(assistantPart)}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "z-sess-1" });
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];
    assert.equal(turn.model, "zcode-pro-preview");
    assert.deepEqual(turn.usage, {
      input_tokens: 150,
      output_tokens: 60,
      cache_read_tokens: 30,
      cache_write_tokens: 10,
      reasoning_tokens: 20,
      provider: "zcode-cloud",
      host_reported_cost: 0.005,
      host_reported_currency: "USD",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter accumulates tokens from multiple assistant messages into one turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-usage-multi-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const userPart = JSON.stringify({ type: "text", text: "Walk through the migration" });
    const a1 = JSON.stringify({ role: "assistant", modelID: "zcode-pro", tokens: { input: 100, output: 20 } });
    const a2 = JSON.stringify({ role: "assistant", model: "zcode-pro", tokens: { input: 50, output: 30, cache: { read: 5, write: 1 }, reasoning: 4 } });
    const p1 = JSON.stringify({ type: "text", text: "Step 1" });
    const p2 = JSON.stringify({ type: "text", text: "Step 2" });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-sess-2', 'Test', 1761807000000);",
      `INSERT INTO message VALUES ('msg-u1', 'z-sess-2', 1761807000000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('part-u1', 'msg-u1', 'z-sess-2', 1761807000000, '${sqlString(userPart)}');`,
      `INSERT INTO message VALUES ('msg-a1', 'z-sess-2', 1761807001000, '${sqlString(a1)}');`,
      `INSERT INTO part VALUES ('part-a1', 'msg-a1', 'z-sess-2', 1761807001000, '${sqlString(p1)}');`,
      `INSERT INTO message VALUES ('msg-a2', 'z-sess-2', 1761807002000, '${sqlString(a2)}');`,
      `INSERT INTO part VALUES ('part-a2', 'msg-a2', 'z-sess-2', 1761807002000, '${sqlString(p2)}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "z-sess-2" });
    assert.equal(session.turns.length, 1);
    assert.deepEqual(session.turns[0].usage, {
      input_tokens: 150,
      output_tokens: 50,
      cache_read_tokens: 5,
      cache_write_tokens: 1,
      reasoning_tokens: 4,
      provider: "zcode",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter omits usage when every token counter is zero", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-usage-zero-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const userPart = JSON.stringify({ type: "text", text: "Zero token turn" });
    const assistantMsg = JSON.stringify({ role: "assistant", tokens: { input: 0, output: 0, total: 0 } });
    const assistantPart = JSON.stringify({ type: "text", text: "No usage" });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-sess-z', 'Test', 1761807000000);",
      `INSERT INTO message VALUES ('msg-u1', 'z-sess-z', 1761808000000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('part-u1', 'msg-u1', 'z-sess-z', 1761808000000, '${sqlString(userPart)}');`,
      `INSERT INTO message VALUES ('msg-a1', 'z-sess-z', 1761808001000, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('part-a1', 'msg-a1', 'z-sess-z', 1761808001000, '${sqlString(assistantPart)}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "z-sess-z" });
    assert.equal(session.turns.length, 1);
    assert.equal("usage" in session.turns[0], false);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter rejects the retired read_usage method", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-no-read-usage-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
    ].join("\n"));

    const messages = runAdapter(dbPath, "read_usage");
    const error = messages.find((entry) => entry.type === "error");
    assert.ok(error, "read_usage 应报不支持");
    assert.match(error.error.message, /unsupported method: read_usage/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter filters internal agent-runs sessions from list_sessions and read_session", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-internal-filter-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER, directory TEXT, path TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-internal', 'Internal', 1761800000000, '/Users/me/.assetiweave/agent-runs/run-1', NULL);",
      "INSERT INTO session VALUES ('z-user-lib', 'Library', 1761805000000, '/Users/me/.assetiweave/library/notes', NULL);",
      `INSERT INTO message VALUES ('m-int-1', 'z-internal', 1000, '${sqlString(userMsg)}');`,
      `INSERT INTO message VALUES ('m-int-2', 'z-internal', 1001, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('p-int-1', 'm-int-1', 'z-internal', 1000, '${sqlString(JSON.stringify({ type: "text", text: "internal" }))}');`,
      `INSERT INTO part VALUES ('p-int-2', 'm-int-2', 'z-internal', 1001, '${sqlString(JSON.stringify({ type: "text", text: "done" }))}');`,
      `INSERT INTO message VALUES ('m-usr-1', 'z-user-lib', 2000, '${sqlString(userMsg)}');`,
      `INSERT INTO message VALUES ('m-usr-2', 'z-user-lib', 2001, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('p-usr-1', 'm-usr-1', 'z-user-lib', 2000, '${sqlString(JSON.stringify({ type: "text", text: "整理笔记" }))}');`,
      `INSERT INTO part VALUES ('p-usr-2', 'm-usr-2', 'z-user-lib', 2001, '${sqlString(JSON.stringify({ type: "text", text: "已完成" }))}');`,
    ].join("\n"));

    const descriptors = runAdapter(dbPath, "list_sessions")
      .filter((m) => m.type === "item" && m.item?.kind === "session_descriptor")
      .map((m) => m.item);
    assert.deepEqual(descriptors.map((d) => d.external_id), ["z-user-lib"]);

    const sessions = runAdapter(dbPath, "read_session")
      .filter((m) => m.type === "item" && m.item?.kind === "session")
      .map((m) => m.item.session);
    assert.deepEqual(sessions.map((s) => s.external_id), ["z-user-lib"]);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode adapter is 100% self-contained when copied to an isolated temp directory", () => {
  const isolatedRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-isolated-"));
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-isolated-data-"));
  try {
    const isolatedAdapterDir = path.join(isolatedRoot, "zcode-plugin");
    cpSync(path.join(repositoryRoot, "builtin-assets/adapters/zcode"), isolatedAdapterDir, { recursive: true });
    const isolatedEntry = path.join(isolatedAdapterDir, "adapter.mjs");

    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({
      role: "assistant",
      modelID: "zcode-pro",
      providerID: "zcode-cloud",
      tokens: {
        input: 140,
        output: 55,
        reasoning: 15,
        cache: { read: 25, write: 5 },
      },
    });
    const userPart = JSON.stringify({ type: "text", text: "Update two files and check git status" });
    const cmdPart = JSON.stringify({
      type: "tool",
      callID: "call-iso-1",
      state: {
        input: { command: "cargo check", workdir: "/tmp/isolated-repo" },
        output: "Chunk ID: 1\nProcess exited with code 0\nOutput:\non branch main",
        status: "completed",
        exitCode: 0,
      },
    });
    const multiDiff = [
      "diff --git a/src/a.js b/src/a.js",
      "--- a/src/a.js",
      "+++ b/src/a.js",
      "@@ -1 +1 @@",
      "-const a = 1;",
      "+const a = 2;",
      "diff --git a/src/b.js b/src/b.js",
      "--- a/src/b.js",
      "+++ b/src/b.js",
      "@@ -1 +1 @@",
      "-const b = 1;",
      "+const b = 2;",
    ].join("\n");
    const patchPart = JSON.stringify({ type: "patch", patch: multiDiff });
    const answerPart = JSON.stringify({ type: "text", text: "Updated both files cleanly." });

    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, path TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('z-iso-internal', 'Internal', 1761800000000, '/Users/me/.assetiweave/agent-runs/run-1', NULL);",
      "INSERT INTO session VALUES ('z-iso-main', 'Isolated ZCode', 1761809000000, '/tmp/isolated-repo', NULL);",
      `INSERT INTO message VALUES ('m-int-u', 'z-iso-internal', 1000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('p-int-u', 'm-int-u', 'z-iso-internal', 1000, '${sqlString(JSON.stringify({ type: "text", text: "internal" }))}');`,
      `INSERT INTO message VALUES ('m-int-a', 'z-iso-internal', 1001, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('p-int-a', 'm-int-a', 'z-iso-internal', 1001, '${sqlString(JSON.stringify({ type: "text", text: "done" }))}');`,
      `INSERT INTO message VALUES ('m-u1', 'z-iso-main', 2000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('p-u1', 'm-u1', 'z-iso-main', 2000, '${sqlString(userPart)}');`,
      `INSERT INTO message VALUES ('m-a1', 'z-iso-main', 2001, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('p-a1', 'm-a1', 'z-iso-main', 2001, '${sqlString(cmdPart)}');`,
      `INSERT INTO part VALUES ('p-a2', 'm-a1', 'z-iso-main', 2002, '${sqlString(patchPart)}');`,
      `INSERT INTO part VALUES ('p-a3', 'm-a1', 'z-iso-main', 2003, '${sqlString(answerPart)}');`,
    ].join("\n"));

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
    const probeEvents = runIsolated({ protocol_version: 1, method: "probe" });
    const probeComplete = probeEvents.find((ev) => ev.type === "complete");
    assert.deepEqual(probeComplete?.item, { session_count: 0, turn_count: 0 });

    // 2. list_sessions (verifying internal execution path filtering)
    const listEvents = runIsolated({
      protocol_version: 1,
      method: "list_sessions",
      source: { location: dbPath },
      params: {},
    });
    const descriptorIds = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(descriptorIds, ["z-iso-main"]);
    const listComplete = listEvents.find((ev) => ev.type === "complete");
    assert.equal(listComplete?.item?.snapshot_complete, true);

    // 3. read_session (multi-file diff split, token usage, internal path filtering)
    const readEvents = runIsolated({
      protocol_version: 1,
      method: "read_session",
      source: { location: dbPath },
      params: {},
    });
    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.deepEqual(sessions.map((s) => s.external_id), ["z-iso-main"]);

    const turn = sessions[0].turns[0];
    assert.deepEqual(turn.usage, {
      input_tokens: 140,
      output_tokens: 55,
      cache_read_tokens: 25,
      cache_write_tokens: 5,
      reasoning_tokens: 15,
      provider: "zcode-cloud",
    });

    const commandPart = turn.parts.find((p) => p.content_card?.kind === "zcode.command");
    const resultPart = turn.parts.find((p) => p.content_card?.kind === "zcode.result");
    const diffParts = turn.parts.filter((p) => p.content_card?.kind === "zcode.file-change");
    const answerCardPart = turn.parts.find((p) => p.content_card?.kind === "zcode.answer");
    assert.ok(commandPart, "zcode.command part should exist");
    assert.equal(commandPart.command, "cargo check");
    assert.equal(commandPart.status, "completed");
    assert.equal(commandPart.exit_code, 0);
    assert.equal(
      JSON.parse(commandPart.metadata_json).payload_policy_version,
      PAYLOAD_POLICY_VERSION
    );
    assert.ok(resultPart, "zcode.result part should exist");
    assert.equal(resultPart.text, null);
    assert.equal(diffParts.length, 2, "multi-file diff should split into 2 file-change parts");
    assert.equal(JSON.parse(diffParts[0].metadata_json).file_path, "src/a.js");
    assert.equal(JSON.parse(diffParts[1].metadata_json).file_path, "src/b.js");
    assert.equal(JSON.parse(diffParts[0].metadata_json).file_change_count, 2);
    assert.ok(answerCardPart, "zcode.answer part should exist");

    // 4. project_command_parts
    const projEvents = runIsolated({
      protocol_version: 1,
      method: "project_command_parts",
      params: { parts: [{ id: "p1", command: "git status", cwd: "/tmp/isolated-repo" }] },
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

test("ZCode classifies system prompts, strips host envelopes, and keeps delegation briefs neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-system-prompts-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    const rows = [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-classify', 'Classify fixture', 1761807000000, '/tmp/repo', NULL);",
    ];
    const addTurn = (index, userText, assistantText) => {
      const t = 1761807000000 + index * 10000;
      rows.push(`INSERT INTO message VALUES ('msg-u${index}', 'sess-classify', ${t}, '${sqlString(userMsg)}');`);
      rows.push(`INSERT INTO part VALUES ('part-u${index}', 'msg-u${index}', 'sess-classify', ${t}, '${sqlString(JSON.stringify({ type: "text", text: userText }))}');`);
      rows.push(`INSERT INTO message VALUES ('msg-a${index}', 'sess-classify', ${t + 1000}, '${sqlString(assistantMsg)}');`);
      rows.push(`INSERT INTO part VALUES ('part-a${index}', 'msg-a${index}', 'sess-classify', ${t + 1000}, '${sqlString(JSON.stringify({ type: "text", text: assistantText }))}');`);
    };
    addTurn(1, "请解释 <div>example</div> 的语义", "它是块级元素。");
    addTurn(2, "<t3_code_instructions>host</t3_code_instructions>\n\n重构同步管线。", "同步管线已重构。");
    addTurn(3, "<task-notification>\n<summary>Rust tests passed</summary>\n</task-notification>", "收到通知。");
    addTurn(4, "逐行审查 src/main.ts 的变更", "审查完成。");
    runSqlite(dbPath, rows.join("\n"));

    const messages = runAdapter(dbPath, "read_session", { session_id: "sess-classify" });
    const session = messages.find((m) => m.type === "item" && m.item?.kind === "session")?.item?.session;
    assert.ok(session);
    assert.equal(session.turns.length, 4);
    assert.match(session.turns[0].user_text, /<div>example<\/div>/);
    assert.equal(session.turns[0].prompt_kind, undefined);
    assert.equal(session.turns[1].user_text, "重构同步管线。");
    assert.equal(session.turns[1].prompt_kind, undefined);
    assert.ok(session.turns[1].parts.some((part) => part.content_card?.kind === "prompt_envelope"));
    assert.equal(session.turns[2].prompt_kind, "system");
    assert.equal(session.turns[2].prompt_tag, "task-notification");
    assert.match(session.turns[2].title ?? "", /Rust tests passed/);
    assert.equal(session.turns[3].user_text, "逐行审查 src/main.ts 的变更");
    assert.equal(session.turns[3].prompt_kind, undefined, "普通委派 Brief 不得被判为系统轮");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode compacts consecutive read, glob, and safe piped bash into one ambient part while isolating failures", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-ambient-batch-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    const toolPart = (id, time, callID, payload) => `INSERT INTO part VALUES ('${id}', 'msg-a1', 'sess-ambient', ${time}, '${sqlString(JSON.stringify({ type: "tool", callID, ...payload }))}');`;
    const diffPatch = [
      "diff --git a/src/a.ts b/src/a.ts",
      "--- a/src/a.ts",
      "+++ b/src/a.ts",
      "@@ -1 +1 @@",
      "-const a = 1;",
      "+const a = 2;",
    ].join("\n");

    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-ambient', 'Ambient ZCode', 1761808000000, '/tmp/repo', NULL);",
      `INSERT INTO message VALUES ('msg-u1', 'sess-ambient', 1000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('part-u1', 'msg-u1', 'sess-ambient', 1000, '${sqlString(JSON.stringify({ type: "text", text: "探查代码" }))}');`,
      `INSERT INTO message VALUES ('msg-a1', 'sess-ambient', 2000, '${sqlString(assistantMsg)}');`,
      toolPart("p-1", 2001, "zc-1", {
        tool: "read",
        state: { status: "completed", input: { filePath: "/tmp/repo/src/a.ts", offset: 5, limit: 10 }, output: "line 5" },
      }),
      toolPart("p-2", 2002, "zc-2", {
        tool: "glob",
        state: { status: "completed", input: { pattern: "*.ts", path: "/tmp/repo/src" }, output: "src/a.ts" },
      }),
      toolPart("p-3", 2003, "zc-3", {
        tool: "bash",
        state: {
          status: "completed",
          exitCode: 0,
          input: { command: 'rg -n "foo" src 2>/dev/null | head -n 40', workdir: "/tmp/repo" },
          output: "Output:\nsrc/a.ts:1",
        },
      }),
      toolPart("p-4", 2004, "zc-fail", {
        tool: "read",
        state: { status: "error", input: { filePath: "/tmp/repo/src/missing.ts" }, output: "ENOENT: missing" },
      }),
      `INSERT INTO part VALUES ('p-5', 'msg-a1', 'sess-ambient', 2005, '${sqlString(JSON.stringify({ type: "patch", patch: diffPatch }))}');`,
      toolPart("p-6", 2006, "zc-4", {
        tool: "grep",
        state: { status: "completed", input: { pattern: "bar", path: "/tmp/repo/src" }, output: "src/b.ts:1" },
      }),
    ].join("\n"));

    const messages = runAdapter(dbPath, "read_session", { session_id: "sess-ambient" });
    const session = messages.find((m) => m.type === "item" && m.item?.kind === "session")?.item?.session;
    assert.ok(session);
    const parts = session.turns[0].parts;
    const ambientParts = parts.filter((part) => part.content_card?.kind === "zcode.ambient");
    assert.equal(ambientParts.length, 2);

    assert.deepEqual(ambientParts[0].text.split("\n"), [
      "Read /tmp/repo/src/a.ts#L5-14",
      "Find *.ts @ /tmp/repo/src",
      'Search "foo" @ /tmp/repo/src',
    ]);
    assert.equal(JSON.parse(ambientParts[0].metadata_json).batch_count, 3);

    const failedResult = parts.find((part) => part.source_execution_id === "zc-fail");
    assert.ok(failedResult);
    assert.equal(failedResult.content_card.kind, "zcode.result");
    assert.equal(failedResult.status, "error");
    assert.equal(failedResult.text, "ENOENT: missing");

    assert.ok(parts.some((part) => part.content_card?.kind === "zcode.file-change"));
    assert.equal(ambientParts[1].text, 'Search "bar" @ /tmp/repo/src');
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode routes synthetic and ignored wire parts and drops envelope-only shell turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-wire-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    const textPart = (text, extra = {}) => JSON.stringify({ type: "text", text, ...extra });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-wire', 'Wire ZCode', 1761900000000, '/tmp/repo', NULL);",
      `INSERT INTO message VALUES ('u-1', 'sess-wire', 1000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-1', 'u-1', 'sess-wire', 1000, '${sqlString(textPart("第一个问题"))}');`,
      `INSERT INTO message VALUES ('a-1', 'sess-wire', 1100, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('pa-1', 'a-1', 'sess-wire', 1100, '${sqlString(textPart("第一个回答"))}');`,
      `INSERT INTO message VALUES ('u-syn', 'sess-wire', 1200, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-syn', 'u-syn', 'sess-wire', 1200, '${sqlString(textPart("<internal>synthetic frame</internal>", { synthetic: true }))}');`,
      `INSERT INTO message VALUES ('u-ign', 'sess-wire', 1300, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-ign', 'u-ign', 'sess-wire', 1300, '${sqlString(textPart("ignored noise", { ignored: true }))}');`,
      `INSERT INTO message VALUES ('u-2', 'sess-wire', 1400, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-2', 'u-2', 'sess-wire', 1400, '${sqlString(textPart("第二个问题"))}');`,
      `INSERT INTO message VALUES ('a-2', 'sess-wire', 1500, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('pa-2a', 'a-2', 'sess-wire', 1500, '${sqlString(textPart("第二个回答"))}');`,
      `INSERT INTO part VALUES ('pa-2b', 'a-2', 'sess-wire', 1501, '${sqlString(textPart("<synthetic>assistant frame</synthetic>", { synthetic: true }))}');`,
      `INSERT INTO message VALUES ('u-sys', 'sess-wire', 1600, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-sys', 'u-sys', 'sess-wire', 1600, '${sqlString(textPart("<system-reminder>only context</system-reminder>"))}');`,
      `INSERT INTO message VALUES ('u-3', 'sess-wire', 1700, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('pu-3', 'u-3', 'sess-wire', 1700, '${sqlString(textPart("第三个问题"))}');`,
      `INSERT INTO message VALUES ('a-3', 'sess-wire', 1800, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('pa-3', 'a-3', 'sess-wire', 1800, '${sqlString(textPart("第三个回答"))}');`,
    ].join("\n"));

    const session = readFixtureSession(dbPath, { session_id: "sess-wire" });
    assert.equal(session.turns.length, 3, "envelope-only shell system turn must be dropped");
    assert.deepEqual(session.turns.map((turn) => turn.user_text), ["第一个问题", "第二个问题", "第三个问题"]);
    assert.ok(session.turns.every((turn) => turn.prompt_kind === undefined), "synthetic/ignored frames must never open human turns");

    const firstAmbient = session.turns[0].parts.find((part) => part.content_card?.kind === "zcode.ambient");
    assert.ok(firstAmbient, "synthetic frame must be absorbed into active turn");
    const firstMeta = JSON.parse(firstAmbient.metadata_json);
    assert.equal(firstMeta.plane, "agent_tool");
    assert.equal(firstMeta.synthetic, true);
    assert.match(firstAmbient.text, /synthetic frame/);

    const secondAmbient = session.turns[1].parts.find((part) => part.content_card?.kind === "zcode.ambient");
    assert.ok(secondAmbient, "assistant synthetic part must degrade into ambient protocol card");
    assert.match(secondAmbient.text, /assistant frame/);

    const allText = session.turns.flatMap((turn) => turn.parts.map((part) => String(part.text ?? ""))).join("\n");
    assert.equal(allText.includes("ignored noise"), false, "ignored wire part must be dropped");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode preserves human prompt in mixed synthetic user messages and reports post-merge turn_count", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-mixed-syn-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const userMsg = JSON.stringify({ role: "user" });
    const assistantMsg = JSON.stringify({ role: "assistant", model: "zcode-code-v1" });
    const textPart = (text, extra = {}) => JSON.stringify({ type: "text", text, ...extra });
    runSqlite(dbPath, [
      "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, time_updated INTEGER, directory TEXT, parent_id TEXT);",
      "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "INSERT INTO session VALUES ('sess-mix', 'Mixed synthetic', 1761809000000, '/tmp/p', NULL);",
      `INSERT INTO message VALUES ('u1', 'sess-mix', 1000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('p1s', 'u1', 'sess-mix', 1000, '${sqlString(textPart("inline file context", { synthetic: true }))}');`,
      `INSERT INTO part VALUES ('p1h', 'u1', 'sess-mix', 1001, '${sqlString(textPart("保留真实问题"))}');`,
      `INSERT INTO message VALUES ('u2', 'sess-mix', 2000, '${sqlString(userMsg)}');`,
      `INSERT INTO part VALUES ('p2', 'u2', 'sess-mix', 2000, '${sqlString(textPart("继续"))}');`,
      `INSERT INTO message VALUES ('a2', 'sess-mix', 3000, '${sqlString(assistantMsg)}');`,
      `INSERT INTO part VALUES ('pa2', 'a2', 'sess-mix', 3000, '${sqlString(textPart("处理完成"))}');`,
    ].join("\n"));

    const messages = runAdapter(dbPath, "read_session", { session_id: "sess-mix" });
    const session = messages.find((m) => m.type === "item" && m.item?.kind === "session")?.item?.session;
    const complete = messages.find((m) => m.type === "complete");
    assert.ok(session);
    assert.equal(session.turns.length, 1);
    assert.equal(complete.item.turn_count, 1);
    assert.equal(session.turns[0].user_text, "保留真实问题");
    assert.ok(session.turns[0].parts.some((p) => p.content_card?.kind === "zcode.ambient" && /inline file context/.test(p.text ?? "")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("ZCode removes silent default LIMIT 500 and detects in-place part updates and row deletions", async () => {
  const { configuredLimit } = await import("../builtin-assets/adapters/zcode/src/hosts/zcode/sqlite-sessions.mjs");
  assert.equal(configuredLimit({}), null);
  assert.equal(configuredLimit(null), null);
  assert.equal(configuredLimit({ max_sessions: 3 }), 3);

  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-zcode-stage2-"));
  try {
    const dbPath = path.join(fixtureRoot, "zcode.db");
    const inserts = [
      "CREATE TABLE session (id TEXT, title TEXT, time_updated INTEGER, path TEXT, directory TEXT);",
      "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
      "CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
    ];
    for (let i = 0; i < 505; i += 1) {
      inserts.push(`INSERT INTO session VALUES ('s-${i}', 'S${i}', ${1761800000000 + i}, '/tmp/project', NULL);`);
    }
    inserts.push("INSERT INTO message VALUES ('m-1', 's-504', 1000, '{\"role\":\"user\"}');");
    inserts.push("INSERT INTO part VALUES ('p-1', 'm-1', 's-504', 1000, '{\"type\":\"text\",\"text\":\"short\"}');");
    inserts.push("INSERT INTO part VALUES ('p-2', 'm-1', 's-504', 1000, '{\"type\":\"text\",\"text\":\"extra\"}');");
    runSqlite(dbPath, inserts.join("\n"));

    const listAll = runAdapter(dbPath, "list_sessions").filter((e) => e.type === "item" && e.item?.kind === "session_descriptor");
    assert.equal(listAll.length, 505, "all 505 sessions must be listed without silent LIMIT 500 truncation");

    const cappedRes = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        protocol_version: 1,
        method: "list_sessions",
        source: { location: dbPath, config: { max_sessions: 3 } },
        params: {},
      }),
    });
    assert.equal(cappedRes.status, 0, cappedRes.stderr);
    const capped = cappedRes.stdout.trim().split("\n").filter(Boolean).map((l) => JSON.parse(l))
      .filter((e) => e.type === "item" && e.item?.kind === "session_descriptor");
    assert.equal(capped.length, 3);

    const tokenBefore = listAll.find((e) => e.item.external_id === "s-504").item.version_token;
    runSqlite(dbPath, "UPDATE part SET data = '{\"type\":\"text\",\"text\":\"edited longer body\"}' WHERE id = 'p-1';");
    const listAfterEdit = runAdapter(dbPath, "list_sessions").filter((e) => e.type === "item" && e.item?.kind === "session_descriptor");
    const tokenAfterEdit = listAfterEdit.find((e) => e.item.external_id === "s-504").item.version_token;
    assert.notEqual(tokenAfterEdit, tokenBefore, "in-place part.data edit must change version_token");

    runSqlite(dbPath, "DELETE FROM part WHERE id = 'p-2';");
    const listAfterDelete = runAdapter(dbPath, "list_sessions").filter((e) => e.type === "item" && e.item?.kind === "session_descriptor");
    const tokenAfterDelete = listAfterDelete.find((e) => e.item.external_id === "s-504").item.version_token;
    assert.notEqual(tokenAfterDelete, tokenAfterEdit, "part deletion must change version_token");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});
