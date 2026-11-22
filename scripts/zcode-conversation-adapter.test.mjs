import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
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
