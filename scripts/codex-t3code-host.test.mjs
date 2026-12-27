import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/codex/adapter.mjs");

function runAdapter(request, { homeDir = null, env = {} } = {}) {
  const result = spawnSync(process.execPath, [adapterPath], {
    input: JSON.stringify(request),
    encoding: "utf8",
    env: { ...process.env, ...(homeDir ? { HOME: homeDir } : {}), ...env },
  });
  assert.equal(result.status, 0, `adapter failed: ${result.stderr || result.stdout}`);
  return result.stdout
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

function descriptorIds(events) {
  return events
    .filter((event) => event.type === "item" && event.item?.kind === "session_descriptor")
    .map((event) => event.item.external_id);
}

function readSessions(events) {
  return events
    .filter((event) => event.type === "item" && event.item?.kind === "session")
    .map((event) => event.item.session);
}

function listSessions(source, options) {
  return runAdapter({ method: "list_sessions", source, params: {} }, options);
}

function readSession(source, sessionId, options) {
  return runAdapter({
    method: "read_session",
    source,
    params: sessionId == null ? {} : { session_id: sessionId },
  }, options);
}

function rolloutEvent(timestamp, role, text) {
  return JSON.stringify({
    timestamp,
    type: "response_item",
    payload: {
      type: "message",
      role,
      content: [{ type: role === "assistant" ? "output_text" : "input_text", text }],
    },
  });
}

function writeRollout(home, sessionId, userText, answer = "完成") {
  const sessionsDir = path.join(home, "sessions");
  mkdirSync(sessionsDir, { recursive: true });
  const filePath = path.join(sessionsDir, `rollout-2026-11-25T01-00-00-${sessionId}.jsonl`);
  writeFileSync(filePath, [
    rolloutEvent("2026-11-25T01:00:00Z", "user", userText),
    rolloutEvent("2026-11-25T01:00:01Z", "assistant", answer),
  ].join("\n"));
  return filePath;
}

function createNativeStateHome(home, rows, { spawnEdges = [] } = {}) {
  mkdirSync(home, { recursive: true });
  const dbPath = path.join(home, "state_5.sqlite");
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE threads (
      id TEXT PRIMARY KEY,
      rollout_path TEXT,
      title TEXT,
      updated_at TEXT,
      cwd TEXT,
      source TEXT,
      thread_source TEXT,
      model TEXT
    );
    CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
  `);
  const insert = db.prepare(
    "INSERT INTO threads (id, rollout_path, title, updated_at, cwd, source, thread_source, model) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
  );
  for (const row of rows) {
    insert.run(
      row.id,
      row.rolloutPath,
      row.title ?? null,
      row.updatedAt ?? "2026-11-25T01:00:01Z",
      row.cwd ?? "/tmp/project",
      row.source ?? null,
      row.threadSource ?? null,
      row.model ?? null,
    );
  }
  const edge = db.prepare("INSERT INTO thread_spawn_edges VALUES (?, ?)");
  for (const [parent, child] of spawnEdges) edge.run(parent, child);
  db.close();
  return dbPath;
}

function createT3Db(dbPath) {
  mkdirSync(path.dirname(dbPath), { recursive: true });
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE projection_projects (project_id TEXT PRIMARY KEY, title TEXT, workspace_root TEXT);
    CREATE TABLE orchestration_v2_projection_threads (
      thread_id TEXT PRIMARY KEY,
      project_id TEXT,
      title TEXT,
      default_provider TEXT,
      provider_instance_id TEXT,
      created_at TEXT,
      updated_at TEXT,
      archived_at TEXT,
      deleted_at TEXT,
      payload_json TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_threads (
      provider_thread_id TEXT PRIMARY KEY,
      thread_id TEXT,
      provider TEXT,
      driver TEXT,
      provider_instance_id TEXT,
      updated_at TEXT,
      payload_json TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_turns (
      provider_turn_id TEXT PRIMARY KEY,
      thread_id TEXT,
      provider_thread_id TEXT,
      node_id TEXT,
      run_attempt_id TEXT,
      ordinal INTEGER,
      started_at TEXT,
      completed_at TEXT,
      payload_json TEXT
    );
    CREATE TABLE orchestration_v2_projection_messages (
      message_id TEXT PRIMARY KEY,
      thread_id TEXT,
      run_id TEXT,
      node_id TEXT,
      role TEXT,
      created_at TEXT,
      updated_at TEXT,
      payload_json TEXT
    );
  `);
  db.prepare("INSERT INTO projection_projects VALUES (?, ?, ?)").run("proj-1", "project", "/tmp/project");
  return db;
}

function insertT3Thread(db, {
  tid,
  title = "T3 thread",
  payload = {},
  deletedAt = null,
  archivedAt = null,
  projectId = "proj-1",
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_threads
    (thread_id, project_id, title, default_provider, provider_instance_id, created_at, updated_at, archived_at, deleted_at, payload_json)
    VALUES (?, ?, ?, 'codex', 'codex', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?, ?, ?)`)
    .run(tid, projectId, title, archivedAt, deletedAt, JSON.stringify(payload));
}

function insertProviderThread(db, {
  tid,
  nativeId,
  driver = "codex",
  providerInstanceId = "codex",
}) {
  const ptId = `provider-thread:provider:${driver}:provider-instance:${providerInstanceId}:native-thread:${nativeId}`;
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, driver, provider_instance_id, updated_at, payload_json)
    VALUES (?, ?, ?, ?, ?, '2026-11-25T02:00:00Z', ?)`)
    .run(
      ptId,
      tid,
      driver,
      driver,
      providerInstanceId,
      JSON.stringify({ driver, providerInstanceId, nativeThreadRef: { driver, nativeId } }),
    );
  return ptId;
}

function insertTurn(db, {
  tid,
  ptId,
  nativeSessionId,
  ordinal = 1,
  driver = "codex",
  runId = null,
  nodeId = null,
}) {
  const providerTurnId = `provider-turn:provider:${driver}:native-turn:${nativeSessionId}:turn:${ordinal}`;
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, run_attempt_id, ordinal, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, NULL, ?, '2026-11-25T01:00:00Z', '2026-11-25T01:00:01Z', ?)`)
    .run(
      providerTurnId,
      tid,
      ptId,
      nodeId ?? `node:run:${tid}:${ordinal}`,
      ordinal,
      JSON.stringify({
        nativeTurnRef: { driver, nativeId: `${nativeSessionId}:turn:${ordinal}` },
        ...(runId ? { runId } : {}),
        ...(nodeId ? { nodeId } : {}),
      }),
    );
  return providerTurnId;
}

function insertMessage(db, { messageId, tid, text, runId = null, nodeId = null }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`)
    .run(messageId, tid, runId, nodeId, JSON.stringify({ text }));
}

function writeSettings(stateRoot, providerInstances) {
  writeFileSync(path.join(stateRoot, "settings.json"), JSON.stringify({ providerInstances }, null, 2));
}

function makeSandbox(prefix) {
  const root = mkdtempSync(path.join(tmpdir(), prefix));
  const home = path.join(root, "home");
  mkdirSync(home, { recursive: true });
  return { root, home, cleanup: () => rmSync(root, { force: true, recursive: true }) };
}

test("Codex T3 host claims non-import threads, hides deleted ones, and preserves imported native history", () => {
  const sandbox = makeSandbox("codex-t3-claim-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const activeNative = "aaaaaaaa-1111-4111-8111-111111111111";
    const deletedNative = "bbbbbbbb-2222-4222-8222-222222222222";
    const importNative = "cccccccc-3333-4333-8333-333333333333";
    const nativeOnly = "dddddddd-4444-4444-8444-444444444444";
    const archivedNative = "eeeeeeee-5555-4555-8555-666666666666";
    createNativeStateHome(codexHome, [
      { id: activeNative, rolloutPath: writeRollout(codexHome, activeNative, "T3 活跃提问") },
      { id: deletedNative, rolloutPath: writeRollout(codexHome, deletedNative, "已删除提问") },
      { id: importNative, rolloutPath: writeRollout(codexHome, importNative, "导入历史提问") },
      { id: nativeOnly, rolloutPath: writeRollout(codexHome, nativeOnly, "纯原生提问") },
      { id: archivedNative, rolloutPath: writeRollout(codexHome, archivedNative, "归档提问") },
    ]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const activeTid = "11111111-1111-4111-8111-111111111111";
    const deletedTid = "22222222-2222-4222-8222-222222222222";
    const archivedTid = "33333333-3333-4333-8333-333333333333";
    const importTid = `import:codex:${importNative}`;

    insertT3Thread(db, { tid: activeTid, title: "活跃 T3 线程", payload: { worktreePath: "/tmp/project" } });
    insertProviderThread(db, { tid: activeTid, nativeId: activeNative });
    insertTurn(db, { tid: activeTid, ptId: `provider-thread:provider:codex:provider-instance:codex:native-thread:${activeNative}`, nativeSessionId: activeNative });

    insertT3Thread(db, { tid: deletedTid, title: "已删除 T3 线程", deletedAt: "2026-11-25T03:00:00Z" });
    insertProviderThread(db, { tid: deletedTid, nativeId: deletedNative });

    insertT3Thread(db, { tid: archivedTid, title: "归档 T3 线程", archivedAt: "2026-11-25T03:00:00Z" });
    insertProviderThread(db, { tid: archivedTid, nativeId: archivedNative });
    insertTurn(db, { tid: archivedTid, ptId: `provider-thread:provider:codex:provider-instance:codex:native-thread:${archivedNative}`, nativeSessionId: archivedNative });

    insertT3Thread(db, {
      tid: importTid,
      title: "导入历史",
      payload: { historyOrigin: "v1_import", creationSource: "server" },
      deletedAt: "2026-11-25T03:00:00Z",
    });
    insertProviderThread(db, { tid: importTid, nativeId: importNative });
    db.close();

    const list = listSessions({}, { homeDir: sandbox.home });
    const ids = descriptorIds(list).sort();
    assert.deepEqual(ids, [`t3code:${activeTid}`, `t3code:${archivedTid}`, importNative, nativeOnly].sort());
    assert.equal(new Set(ids).size, ids.length, "claimed sessions must never be listed twice");
    assert.ok(!ids.includes(activeNative), "claimed native session must not be listed");
    assert.ok(!ids.includes(deletedNative), "deleted T3 thread must not revive its native session");
    assert.ok(!ids.includes(`t3code:${importTid}`), "imported history stays native-owned");
    assert.deepEqual(
      descriptorIds(listSessions({ location: "~/.codex" }, { homeDir: sandbox.home })).sort(),
      ids,
      "the built-in ~/.codex source must also be treated as the default native scope",
    );

    const t3Read = readSessions(readSession({}, `t3code:${activeTid}`, { homeDir: sandbox.home }));
    assert.equal(t3Read.length, 1);
    assert.equal(t3Read[0].external_id, `t3code:${activeTid}`);
    assert.equal(t3Read[0].execution_origin, "codex-t3code");
    assert.equal(t3Read[0].turns[0].user_text, "T3 活跃提问");

    assert.equal(readSessions(readSession({}, deletedNative, { homeDir: sandbox.home })).length, 0);
    assert.equal(readSessions(readSession({}, `t3code:${deletedTid}`, { homeDir: sandbox.home })).length, 0);
    const importRead = readSessions(readSession({}, importNative, { homeDir: sandbox.home }));
    assert.equal(importRead.length, 1);
    assert.equal(importRead[0].turns[0].user_text, "导入历史提问");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host deduplicates shadow homes that symlink the same state database", () => {
  const sandbox = makeSandbox("codex-t3-shadow-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeId = "eeeeeeee-5555-4555-8555-555555555555";
    createNativeStateHome(codexHome, [
      { id: nativeId, rolloutPath: writeRollout(codexHome, nativeId, "影子目录提问") },
    ]);
    const shadowHome = path.join(sandbox.home, ".codex-t3", "personal");
    mkdirSync(shadowHome, { recursive: true });
    symlinkSync(path.join(codexHome, "state_5.sqlite"), path.join(shadowHome, "state_5.sqlite"));

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    createT3Db(path.join(stateRoot, "statev2.sqlite")).close();
    writeSettings(stateRoot, {
      codex: { driver: "codex", enabled: true },
      codex_personal: {
        driver: "codex",
        enabled: true,
        config: { homePath: "~/.codex", shadowHomePath: shadowHome },
      },
    });

    const ids = descriptorIds(listSessions({}, { homeDir: sandbox.home }));
    assert.deepEqual(ids, [nativeId]);
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host aggregates multi-account homePath, shadowHomePath, and CODEX_HOME overrides", () => {
  const sandbox = makeSandbox("codex-t3-accounts-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const defaultNative = "11111111-aaaa-4aaa-8aaa-111111111111";
    const accountA = "22222222-bbbb-4bbb-8bbb-222222222222";
    const accountB = "33333333-cccc-4ccc-8ccc-333333333333";
    const accountC = "44444444-dddd-4ddd-8ddd-444444444444";
    createNativeStateHome(codexHome, [
      { id: defaultNative, rolloutPath: writeRollout(codexHome, defaultNative, "默认账号") },
    ]);
    const homeA = path.join(sandbox.root, "accounts", "a");
    createNativeStateHome(homeA, [{ id: accountA, rolloutPath: writeRollout(homeA, accountA, "账号 A") }]);
    const homeB = path.join(sandbox.root, "accounts", "b");
    createNativeStateHome(homeB, [{ id: accountB, rolloutPath: writeRollout(homeB, accountB, "账号 B") }]);
    const homeC = path.join(sandbox.root, "accounts", "c");
    createNativeStateHome(homeC, [{ id: accountC, rolloutPath: writeRollout(homeC, accountC, "账号 C") }]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    createT3Db(path.join(stateRoot, "statev2.sqlite")).close();
    writeSettings(stateRoot, {
      codex: { driver: "codex", enabled: true },
      codex_a: { driver: "codex", enabled: true, config: { homePath: homeA } },
      codex_b: { driver: "codex", enabled: true, config: { shadowHomePath: homeB } },
      codex_c: { driver: "codex", enabled: true, environment: [{ name: "CODEX_HOME", value: homeC }] },
      codex_disabled: { driver: "codex", enabled: false, config: { homePath: path.join(sandbox.root, "accounts", "off") } },
    });

    const ids = descriptorIds(listSessions({}, { homeDir: sandbox.home })).sort();
    assert.deepEqual(ids, [defaultNative, accountA, accountB, accountC].sort());
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host stitches multi-account segments by ordinal and aligns prompts by runId across providers", () => {
  const sandbox = makeSandbox("codex-t3-stitch-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const seg1 = "aaaaaaaa-6666-4666-8666-111111111111";
    const seg2 = "bbbbbbbb-7777-4777-8777-222222222222";
    createNativeStateHome(codexHome, [
      { id: seg1, rolloutPath: writeRollout(codexHome, seg1, "<t3_code_instructions>dirty</t3_code_instructions>\n<user_request>编排脏文本一</user_request>") },
      { id: seg2, rolloutPath: writeRollout(codexHome, seg2, "<t3_code_instructions>dirty</t3_code_instructions>\n<user_request>编排脏文本二</user_request>") },
    ]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "99999999-9999-4999-8999-999999999999";
    insertT3Thread(db, { tid, title: "切号缝合线程" });
    const pt1 = insertProviderThread(db, { tid, nativeId: seg1, providerInstanceId: "codex_a" });
    const pt2 = insertProviderThread(db, { tid, nativeId: seg2, providerInstanceId: "codex_b" });
    insertTurn(db, { tid, ptId: pt1, nativeSessionId: seg1, ordinal: 1, runId: `run:thread:${tid}:ordinal:1`, nodeId: `node:run:run%3Athread%3A${tid}%3Aordinal%3A1:root` });
    // 跨 Provider 换轮：claude 的轮次必须被驱动过滤掉，且不参与下标回填。
    const ptClaude = `provider-thread:provider:claude:provider-instance:claude:native-thread:claude-native-session`;
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, driver, provider_instance_id, updated_at, payload_json)
      VALUES (?, ?, 'claude', 'claude', 'claude', '2026-11-25T02:00:00Z', ?)`)
      .run(ptClaude, tid, JSON.stringify({ driver: "claude", providerInstanceId: "claude", nativeThreadRef: { driver: "claude", nativeId: "claude-native-session" } }));
    insertTurn(db, { tid, ptId: ptClaude, nativeSessionId: "claude-native-session", ordinal: 2, driver: "claude" });
    insertTurn(db, { tid, ptId: pt2, nativeSessionId: seg2, ordinal: 3, runId: `run:thread:${tid}:ordinal:3` });
    insertMessage(db, { messageId: "m1", tid, text: "第一问（干净）", runId: `run:thread:${tid}:ordinal:1`, nodeId: `node:run:run%3Athread%3A${tid}%3Aordinal%3A1:root` });
    insertMessage(db, { messageId: "m2", tid, text: "第二问（干净）", runId: `run:thread:${tid}:ordinal:3` });
    db.close();

    const sessions = readSessions(readSession({}, `t3code:${tid}`, { homeDir: sandbox.home }));
    assert.equal(sessions.length, 1);
    assert.deepEqual(sessions[0].turns.map((turn) => turn.user_text), ["第一问（干净）", "第二问（干净）"]);
    assert.deepEqual(sessions[0].turns.map((turn) => turn.turn_index), [0, 1]);
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host filters native subagent mirror rows and folds real subagents under the T3 thread", () => {
  const sandbox = makeSandbox("codex-t3-subagent-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const parentNative = "aaaaaaaa-8888-4888-8888-111111111111";
    const childNative = "bbbbbbbb-9999-4999-8999-222222222222";
    const parentRollout = writeRollout(codexHome, parentNative, "父线程提问");
    const childRollout = writeRollout(codexHome, childNative, "子代理任务");
    createNativeStateHome(codexHome, [
      { id: parentNative, rolloutPath: parentRollout, title: "父线程" },
      {
        id: childNative,
        rolloutPath: childRollout,
        title: "子代理",
        threadSource: "subagent",
        source: JSON.stringify({ subagent: { thread_spawn: { parent_thread_id: parentNative, agent_path: "/root/worker", agent_nickname: "Worker" } } }),
      },
    ], { spawnEdges: [[parentNative, childNative]] });

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "12121212-1212-4212-8212-121212121212";
    insertT3Thread(db, { tid, title: "带子代理的 T3 线程" });
    const pt = insertProviderThread(db, { tid, nativeId: parentNative });
    insertTurn(db, { tid, ptId: pt, nativeSessionId: parentNative });
    const mirrorTid = "thread:subagent:abcdefabcdefabcd";
    insertT3Thread(db, {
      tid: mirrorTid,
      title: "镜像行",
      payload: { creationSource: "provider", lineage: { relationshipToParent: "subagent" } },
    });
    insertProviderThread(db, { tid: mirrorTid, nativeId: "fedcba9876543210" });
    db.close();

    const listIds = descriptorIds(listSessions({}, { homeDir: sandbox.home }));
    assert.ok(listIds.includes(`t3code:${tid}`));
    assert.ok(listIds.includes(`t3code:${tid}:subagent:${childNative}`));
    assert.ok(!listIds.some((id) => id.includes("thread:subagent:")), "mirror rows must be excluded");
    assert.ok(!listIds.includes(parentNative), "claimed parent must not appear as native");

    const sessions = readSessions(readSession({}, `t3code:${tid}`, { homeDir: sandbox.home }));
    const main = sessions.find((session) => session.external_id === `t3code:${tid}`);
    const child = sessions.find((session) => session.external_id === `t3code:${tid}:subagent:${childNative}`);
    assert.ok(main, "main session should exist");
    assert.ok(child, "child session should be folded under the T3 thread");
    assert.equal(child.user_visible, false);
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.parent_external_id, `t3code:${tid}`);
    const anchor = main.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "parent turn should carry a subagent anchor");
    assert.equal(JSON.parse(anchor.metadata_json).child_external_id, `t3code:${tid}:subagent:${childNative}`);

    const childOnly = readSessions(readSession({}, `t3code:${tid}:subagent:${childNative}`, { homeDir: sandbox.home }));
    assert.equal(childOnly.length, 1);
    assert.equal(childOnly[0].external_id, `t3code:${tid}:subagent:${childNative}`);
    assert.equal(childOnly[0].user_visible, false);
    const childDesc = listSessions({}, { homeDir: sandbox.home })
      .filter((event) => event.type === "item" && event.item?.kind === "session_descriptor")
      .find((event) => event.item.external_id === `t3code:${tid}:subagent:${childNative}`)?.item;
    assert.ok(childDesc, "subagent descriptor must exist");
    assert.equal(childOnly[0].source_fingerprint, childDesc.version_token, "subagent source_fingerprint must match descriptor version_token");

    const tokenBefore = listSessions({}, { homeDir: sandbox.home })
      .filter((event) => event.type === "item" && event.item?.kind === "session_descriptor")
      .find((event) => event.item.external_id === `t3code:${tid}`).item.version_token;
    writeFileSync(childRollout, [
      rolloutEvent("2026-11-25T01:00:00Z", "user", "子代理任务"),
      rolloutEvent("2026-11-25T01:00:02Z", "assistant", "补充汇报"),
    ].join("\n"));
    utimesSync(childRollout, new Date(), new Date(Date.now() + 5000));
    const tokenAfter = listSessions({}, { homeDir: sandbox.home })
      .filter((event) => event.type === "item" && event.item?.kind === "session_descriptor")
      .find((event) => event.item.external_id === `t3code:${tid}`).item.version_token;
    assert.notEqual(tokenAfter, tokenBefore, "subagent file changes must invalidate the parent version token");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 delegate_task threads stay visible with the exact eight-key execution purpose", () => {
  const sandbox = makeSandbox("codex-t3-delegate-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeId = "aaaaaaaa-aaaa-4aaa-8aaa-333333333333";
    createNativeStateHome(codexHome, [
      { id: nativeId, rolloutPath: writeRollout(codexHome, nativeId, "委派任务") },
    ]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const parentTid = "13131313-1313-4313-8313-131313131313";
    const childTid = "14141414-1414-4414-8414-141414141414";
    insertT3Thread(db, {
      tid: childTid,
      title: "委派子线程",
      payload: {
        creationSource: "agent",
        lineage: { relationshipToParent: "subagent", parentThreadId: parentTid, delegatedFrom: "parent-run-1" },
      },
    });
    const pt = insertProviderThread(db, { tid: childTid, nativeId });
    insertTurn(db, { tid: childTid, ptId: pt, nativeSessionId: nativeId });
    db.close();

    const sessions = readSessions(readSession({}, `t3code:${childTid}`, { homeDir: sandbox.home }));
    assert.equal(sessions.length, 1);
    assert.equal(sessions[0].user_visible, true);
    const purpose = JSON.parse(sessions[0].execution_purpose);
    assert.deepEqual(Object.keys(purpose).sort(), [
      "agent_role",
      "delegated_from",
      "kind",
      "parent_external_id",
      "parent_thread_id",
      "parent_turn_index",
      "relationship_to_parent",
      "spawn_anchor",
    ]);
    assert.equal(purpose.kind, "delegate_task");
    assert.equal(purpose.parent_external_id, `t3code:${parentTid}`);
    assert.equal(purpose.parent_thread_id, parentTid);
    assert.equal(purpose.delegated_from, "parent-run-1");
    assert.equal(purpose.relationship_to_parent, "subagent");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host does not probe host T3 state for custom directories and supports explicit SQLite input", () => {
  const sandbox = makeSandbox("codex-t3-boundary-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeId = "aaaaaaaa-bbbb-4bbb-8bbb-444444444444";
    createNativeStateHome(codexHome, [
      { id: nativeId, rolloutPath: writeRollout(codexHome, nativeId, "默认原生") },
    ]);
    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const t3DbPath = path.join(stateRoot, "statev2.sqlite");
    const db = createT3Db(t3DbPath);
    const tid = "15151515-1515-4515-8515-151515151515";
    insertT3Thread(db, { tid, title: "T3 线程" });
    const pt = insertProviderThread(db, { tid, nativeId });
    insertTurn(db, { tid, ptId: pt, nativeSessionId: nativeId });
    db.close();

    const customDir = path.join(sandbox.root, "custom-native");
    const customNative = "eeeeeeee-ffff-4fff-8fff-555555555555";
    createNativeStateHome(customDir, [
      { id: customNative, rolloutPath: writeRollout(customDir, customNative, "自定义目录") },
    ]);

    const customIds = descriptorIds(listSessions({ location: customDir }, { homeDir: sandbox.home }));
    assert.deepEqual(customIds, [customNative]);
    assert.ok(!customIds.some((id) => id.startsWith("t3code:")), "custom dir must not probe host T3 state");
    assert.equal(readSessions(readSession({ location: customDir }, `t3code:${tid}`, { homeDir: sandbox.home })).length, 0);

    const explicitIds = descriptorIds(listSessions({ location: t3DbPath }, { homeDir: sandbox.home }));
    assert.deepEqual(explicitIds.sort(), [`t3code:${tid}`].sort());
    const explicitSessions = readSessions(readSession({ location: t3DbPath }, `t3code:${tid}`, { homeDir: sandbox.home }));
    assert.equal(explicitSessions.length, 1);
    assert.equal(explicitSessions[0].turns[0].user_text, "默认原生");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 list token ignores message bodies and read only queries the requested thread", () => {
  const sandbox = makeSandbox("codex-t3-lowmem-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeA = "aaaaaaaa-cccc-4ccc-8ccc-666666666666";
    const nativeB = "bbbbbbbb-dddd-4ddd-8ddd-777777777777";
    createNativeStateHome(codexHome, [
      { id: nativeA, rolloutPath: writeRollout(codexHome, nativeA, "线程 A") },
      { id: nativeB, rolloutPath: writeRollout(codexHome, nativeB, "线程 B") },
    ]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tidA = "16161616-1616-4616-8616-161616161616";
    const tidB = "17171717-1717-4717-8717-171717171717";
    for (const [tid, nativeId] of [[tidA, nativeA], [tidB, nativeB]]) {
      insertT3Thread(db, { tid, title: `会话 ${nativeId.slice(0, 4)}` });
      const pt = insertProviderThread(db, { tid, nativeId });
      insertTurn(db, { tid, ptId: pt, nativeSessionId: nativeId });
    }
    insertMessage(db, { messageId: "a1", tid: tidA, text: "A 的真实提问" });
    insertMessage(db, { messageId: "b1", tid: tidB, text: "B 的真实提问" });
    insertMessage(db, { messageId: "huge", tid: tidB, text: "x".repeat(2 * 1024 * 1024) });

    const before = descriptorIds(listSessions({}, { homeDir: sandbox.home })).sort();
    db.prepare("UPDATE orchestration_v2_projection_messages SET payload_json = ? WHERE message_id = 'b1'")
      .run(JSON.stringify({ text: "B 的另一段正文" }));
    db.close();
    const after = descriptorIds(listSessions({}, { homeDir: sandbox.home })).sort();
    assert.deepEqual(after, before, "message bodies must not affect list descriptors");

    const readA = readSessions(readSession({}, `t3code:${tidA}`, { homeDir: sandbox.home }));
    assert.equal(readA.length, 1);
    assert.deepEqual(readA[0].turns.map((turn) => turn.user_text), ["A 的真实提问"]);
    assert.ok(!JSON.stringify(readA).includes("B 的真实提问"), "read must not load other threads' messages");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex adapter manifest declares sqlite and directory inputs with a shared SemVer bump", () => {
  const manifest = JSON.parse(readFileSync(
    path.join(repositoryRoot, "builtin-assets/adapters/codex/conversation-adapter.json"),
    "utf8",
  ));
  const packageManifest = JSON.parse(readFileSync(
    path.join(repositoryRoot, "builtin-assets/adapters/codex/conversation-adapter-package.json"),
    "utf8",
  ));
  assert.ok(manifest.input_kinds.includes("sqlite"));
  assert.ok(manifest.input_kinds.includes("directory"));
  assert.equal(manifest.version, packageManifest.version);
});

test("Codex T3 host does not claim non-namespace provider subagent mirror rows", () => {
  const sandbox = makeSandbox("codex-t3-mirror-fields-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const normalNative = "abababab-1111-4111-8111-111111111111";
    const mirrorNative = "abababab-2222-4222-8222-222222222222";
    createNativeStateHome(codexHome, [
      { id: normalNative, rolloutPath: writeRollout(codexHome, normalNative, "普通提问") },
      { id: mirrorNative, rolloutPath: writeRollout(codexHome, mirrorNative, "镜像原生提问") },
    ]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const normalTid = "cdcdcdcd-1111-4111-8111-111111111111";
    const mirrorTid = "cdcdcdcd-2222-4222-8222-222222222222";

    insertT3Thread(db, { tid: normalTid, title: "普通 T3 线程" });
    const ptId = insertProviderThread(db, { tid: normalTid, nativeId: normalNative });
    insertTurn(db, { tid: normalTid, ptId, nativeSessionId: normalNative });

    // 双 JSON 字段命中，但线程标识不带 thread:subagent: 命名空间。
    insertT3Thread(db, {
      tid: mirrorTid,
      title: "无命名空间镜像行",
      payload: { createdBy: "agent", creationSource: "provider", lineage: { relationshipToParent: "subagent", parentThreadId: normalTid } },
    });
    insertProviderThread(db, { tid: mirrorTid, nativeId: mirrorNative });
    db.close();

    const ids = descriptorIds(listSessions({}, { homeDir: sandbox.home }));
    assert.ok(ids.includes(`t3code:${normalTid}`), "normal T3 thread must still be claimed");
    assert.ok(!ids.includes(normalNative), "claimed normal native session must be masked");
    assert.ok(ids.includes(mirrorNative), "non-namespace mirror rows must not over-mask native sessions");
    assert.ok(!ids.includes(`t3code:${mirrorTid}`), "mirror rows must never be emitted as top-level T3 sessions");
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  const sandbox = makeSandbox("codex-t3-continuation-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeId = "0c000000-0000-4000-8000-000000000001";
    const sessionsDir = path.join(codexHome, "sessions");
    mkdirSync(sessionsDir, { recursive: true });
    const rolloutPath = path.join(sessionsDir, `rollout-2026-11-25T01-00-00-${nativeId}.jsonl`);
    const event = (timestamp, payload) => JSON.stringify({ timestamp, type: "response_item", payload });
    writeFileSync(rolloutPath, [
      event("2026-11-25T01:00:00Z", { type: "message", role: "user", content: [{ type: "input_text", text: "检查构建" }] }),
      event("2026-11-25T01:00:01Z", {
        type: "function_call", name: "update_plan", call_id: "call-plan-1",
        arguments: JSON.stringify({ plan: [{ step: "检查构建配置", status: "in_progress" }] }),
      }),
      event("2026-11-25T01:00:02Z", { type: "function_call_output", call_id: "call-plan-1", output: "Plan updated" }),
      event("2026-11-25T01:00:03Z", { type: "message", role: "user", content: [{ type: "input_text", text: "继续" }] }),
      event("2026-11-25T01:00:04Z", { type: "message", role: "assistant", content: [{ type: "output_text", text: "构建通过。" }] }),
    ].join("\n"));
    createNativeStateHome(codexHome, [{
      id: nativeId,
      rolloutPath,
      title: "Codex Continuation",
      updatedAt: "2026-11-25T01:00:04Z",
      cwd: "/tmp/project",
    }]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "0c100000-0000-4000-8000-000000000001";
    insertT3Thread(db, { tid, title: "Codex T3 Continuation", payload: { worktreePath: "/tmp/project" } });
    const ptId = insertProviderThread(db, { tid, nativeId });
    insertTurn(db, { tid, ptId, nativeSessionId: nativeId, ordinal: 1 });
    db.close();

    const policyHome = path.join(sandbox.root, "policy-home");
    const overridePath = path.join(policyHome, "adapter-rules", "turn-continuation.json");
    mkdirSync(path.dirname(overridePath), { recursive: true });
    const options = { homeDir: sandbox.home, env: { ASSETIWEAVE_HOME: policyHome } };
    const readOnce = () => {
      const descriptor = listSessions({}, options)
        .filter((entry) => entry.type === "item" && entry.item?.kind === "session_descriptor")
        .map((entry) => entry.item)
        .find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(descriptor);
      const session = readSessions(readSession({}, descriptor.external_id, options))
        .find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(session);
      return { descriptor, session };
    };

    const baseline = readOnce();
    assert.equal(baseline.session.turns.length, 1);
    assert.equal(baseline.session.turns[0].user_text, "检查构建");
    assert.match(baseline.descriptor.version_token, /\|pp17:[0-9a-f]{12}$/);
    assert.equal(baseline.session.source_fingerprint, baseline.descriptor.version_token);

    writeFileSync(overridePath, JSON.stringify({ schema_version: 1, enabled: false }));
    const disabled = readOnce();
    assert.notEqual(disabled.descriptor.version_token, baseline.descriptor.version_token);
    assert.notEqual(disabled.session.source_fingerprint, baseline.session.source_fingerprint);
    assert.equal(disabled.session.source_fingerprint, disabled.descriptor.version_token);
    assert.deepEqual(disabled.session.turns.map((turn) => turn.user_text), ["检查构建", "继续"]);

    rmSync(overridePath);
    const restored = readOnce();
    assert.equal(restored.descriptor.version_token, baseline.descriptor.version_token);
    assert.equal(restored.session.source_fingerprint, baseline.session.source_fingerprint);
    assert.equal(restored.session.turns.length, 1);
  } finally {
    sandbox.cleanup();
  }
});

test("Codex T3 host computes skill_mentions UTF-16 offsets after alignCleanUserMessages rewrites prompt", () => {
  const sandbox = makeSandbox("codex-t3-skill-offsets-");
  try {
    const codexHome = path.join(sandbox.home, ".codex");
    const nativeId = "0d000000-0000-4000-8000-000000000001";
    const skillPath = "/Users/test/.codex/skills/session-exporter/SKILL.md";
    const rawUserText = `[$session-exporter](${skillPath}) 归档会话`;
    const cleanT3Text = "前置中文 😀 请用 $session-exporter 归档会话。";
    const rolloutPath = writeRollout(codexHome, nativeId, rawUserText, "归档完成");
    createNativeStateHome(codexHome, [{ id: nativeId, rolloutPath, title: "Codex T3 Skill" }]);

    const stateRoot = path.join(sandbox.home, ".t3", "userdata");
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "0d100000-0000-4000-8000-000000000001";
    insertT3Thread(db, { tid, title: "Codex T3 Skill Offsets", payload: { worktreePath: "/tmp/project" } });
    const ptId = insertProviderThread(db, { tid, nativeId });
    insertTurn(db, { tid, ptId, nativeSessionId: nativeId, ordinal: 1, runId: `run:thread:${tid}:ordinal:1` });
    insertMessage(db, {
      messageId: `turn-item:message:${tid}:1`,
      tid,
      text: cleanT3Text,
      runId: `run:thread:${tid}:ordinal:1`,
    });
    db.close();

    const session = readSessions(readSession({}, `t3code:${tid}`, { homeDir: sandbox.home }))
      .find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(session);
    assert.equal(session.turns[0].user_text, cleanT3Text);
    const expectedStart = cleanT3Text.indexOf("$session-exporter");
    assert.deepEqual(session.turns[0].skill_mentions, [
      {
        slug: "session-exporter",
        syntax_kind: "codex_link",
        raw_token: "$session-exporter",
        char_start: expectedStart,
        char_end: expectedStart + "$session-exporter".length,
        explicit_path: skillPath,
      },
    ]);
    assert.equal(
      cleanT3Text.slice(
        session.turns[0].skill_mentions[0].char_start,
        session.turns[0].skill_mentions[0].char_end,
      ),
      "$session-exporter",
    );
    assert.ok(
      session.turns[0].parts.every((part) => part.content_card?.kind !== "codex.skill"),
      "Codex adapter must not emit legacy codex.skill cards",
    );
  } finally {
    sandbox.cleanup();
  }
});
