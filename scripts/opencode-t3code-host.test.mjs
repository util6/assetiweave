import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/opencode/adapter.mjs");

const NATIVE_A = "ses_452226c30ffenrO2EUn9ydN6MW";
const NATIVE_B = "ses_34e5a131fffe9fIixkEol2KpRa";
const NATIVE_C = "ses_7aa11c30fffex9QwerTy12UiOp";
const NATIVE_D = "ses_9bb22d40fffenr7AsDfGh56JkL";
const NATIVE_E = "ses_0cc33e50fffeb6DeletedImp09Zx";

function runAdapter(request, { homeDir = null, env = {}, entryPath = adapterPath } = {}) {
  const result = spawnSync(process.execPath, [entryPath], {
    input: JSON.stringify(request),
    encoding: "utf8",
    env: {
      ...process.env,
      ...(homeDir ? { HOME: homeDir } : {}),
      ...env,
    },
  });
  assert.equal(result.status, 0, `adapter failed: ${result.stderr || result.stdout}`);
  return result.stdout
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

function descriptorsOf(events) {
  return events
    .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
    .map((ev) => ev.item);
}

function sessionsOf(events) {
  return events
    .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
    .map((ev) => ev.item.session);
}

function createT3Db(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE projection_projects (
      project_id TEXT PRIMARY KEY,
      title TEXT NOT NULL,
      workspace_root TEXT NOT NULL,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      deleted_at TEXT
    );
    CREATE TABLE orchestration_v2_projection_threads (
      thread_id TEXT PRIMARY KEY,
      project_id TEXT NOT NULL,
      title TEXT NOT NULL,
      default_provider TEXT NOT NULL,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      archived_at TEXT,
      deleted_at TEXT,
      payload_json TEXT NOT NULL,
      provider_instance_id TEXT,
      worktree_path TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_threads (
      provider_thread_id TEXT PRIMARY KEY,
      thread_id TEXT,
      provider TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      payload_json TEXT NOT NULL,
      driver TEXT,
      provider_instance_id TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_turns (
      provider_turn_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      provider_thread_id TEXT NOT NULL,
      node_id TEXT NOT NULL,
      ordinal INTEGER NOT NULL,
      status TEXT NOT NULL,
      started_at TEXT,
      completed_at TEXT,
      payload_json TEXT NOT NULL
    );
    CREATE TABLE orchestration_v2_projection_messages (
      message_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      run_id TEXT,
      node_id TEXT,
      role TEXT NOT NULL,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      payload_json TEXT NOT NULL
    );
  `);
  return db;
}

function insertThread(db, {
  threadId,
  title,
  providerInstanceId = null,
  worktreePath = null,
  createdAt = "2026-11-25T01:00:00Z",
  updatedAt = "2026-11-25T02:00:00Z",
  archivedAt = null,
  deletedAt = null,
  payload = {},
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_threads
    (thread_id, project_id, title, default_provider, created_at, updated_at, archived_at, deleted_at, payload_json, provider_instance_id, worktree_path)
    VALUES (?, 'proj-1', ?, 'opencode', ?, ?, ?, ?, ?, ?, ?)`).run(
    threadId,
    title,
    createdAt,
    updatedAt,
    archivedAt,
    deletedAt,
    JSON.stringify({ id: threadId, title, archivedAt, deletedAt, worktreePath, providerInstanceId, ...payload }),
    providerInstanceId,
    worktreePath,
  );
}

function insertOpencodeProviderThread(db, {
  threadId,
  instanceId,
  nativeId,
  providerThreadId = `provider-thread:provider:opencode:provider-instance:${instanceId}:native-thread:${nativeId}`,
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, 'opencode', '2026-11-25T02:00:00Z', ?, 'opencode', ?)`).run(
    providerThreadId,
    threadId,
    JSON.stringify({
      id: providerThreadId,
      driver: "opencode",
      providerInstanceId: instanceId,
      nativeThreadRef: { nativeId },
    }),
    instanceId,
  );
  return providerThreadId;
}

function insertOpencodeTurn(db, {
  threadId,
  providerThreadId,
  nativeId,
  instanceId,
  ordinal,
  turnNumber = 1,
  nodeId = null,
  startedAt = "2026-11-25T01:00:00Z",
  completedAt = "2026-11-25T01:01:00Z",
}) {
  const providerTurnId = `provider-turn:provider:opencode:native-turn:provider-instance:${instanceId}:${nativeId}:turn:${turnNumber}`;
  const resolvedNode = nodeId ?? `node:run:run%3Athread%3A${threadId}%3Aordinal%3A${ordinal}:root`;
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, ?, 'completed', ?, ?, ?)`).run(
    providerTurnId,
    threadId,
    providerThreadId,
    resolvedNode,
    ordinal,
    startedAt,
    completedAt,
    JSON.stringify({
      nativeTurnRef: { driver: "opencode", nativeId: `${nativeId}:turn:${turnNumber}` },
      nodeId: resolvedNode,
      runId: `run:thread:${threadId}:ordinal:${ordinal}`,
    }),
  );
  return resolvedNode;
}

function insertForeignTurn(db, { threadId, ordinal, uuid }) {
  const providerThreadId = `provider-thread:provider:codex:provider-instance:codex:native-thread:${uuid}`;
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, 'codex', '2026-11-25T02:00:00Z', ?, 'codex', 'codex')`).run(
    providerThreadId,
    threadId,
    JSON.stringify({ driver: "codex", nativeThreadRef: { nativeId: uuid } }),
  );
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, ?, 'completed', '2026-11-25T01:05:00Z', '2026-11-25T01:06:00Z', ?)`).run(
    `provider-turn:provider:codex:native-turn:${uuid}:turn:1`,
    threadId,
    providerThreadId,
    `node:run:run%3Athread%3A${threadId}%3Aordinal%3A${ordinal}:root`,
    ordinal,
    JSON.stringify({ nativeTurnRef: { driver: "codex", nativeId: uuid }, runId: `run:thread:${threadId}:ordinal:${ordinal}` }),
  );
}

function insertUserMessage(db, { messageId, threadId, ordinal, nodeId, text, role = "user" }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?)`).run(
    messageId,
    threadId,
    `run:thread:${threadId}:ordinal:${ordinal}`,
    nodeId,
    role,
    "2026-11-25T01:00:00Z",
    "2026-11-25T01:00:00Z",
    JSON.stringify({ text, createdBy: "user", creationSource: "web" }),
  );
}

function writeSettings(stateRoot, instances) {
  writeFileSync(
    path.join(stateRoot, "settings.json"),
    JSON.stringify({
      providerInstances: Object.fromEntries(instances.map((inst) => [inst.instanceId, {
        driver: inst.driver ?? "opencode",
        enabled: inst.enabled ?? true,
        environment: inst.environment ?? [],
      }])),
    }),
  );
}

function createNativeDb(dbPath) {
  mkdirSync(path.dirname(dbPath), { recursive: true });
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE session (
      id TEXT PRIMARY KEY,
      project_id TEXT,
      parent_id TEXT,
      title TEXT,
      project TEXT,
      updated_at TEXT
    );
    CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, data TEXT);
    CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, data TEXT);
  `);
  return db;
}

function insertNativeSession(db, {
  sessionId,
  title,
  project,
  parentId = null,
  updatedAt = "2026-11-25T02:00:00Z",
}) {
  db.prepare("INSERT INTO session (id, project_id, parent_id, title, project, updated_at) VALUES (?, 'p1', ?, ?, ?, ?)").run(
    sessionId,
    parentId,
    title,
    project,
    updatedAt,
  );
}

function insertNativeTurn(db, {
  sessionId,
  suffix,
  userText,
  assistantText = "answer",
  userCreated = "2026-11-25T01:00:00Z",
  assistantCreated = "2026-11-25T01:01:00Z",
  usage = null,
  model = null,
}) {
  const userId = `${sessionId}-user-${suffix}`;
  const assistantId = `${sessionId}-assistant-${suffix}`;
  db.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run(
    userId,
    sessionId,
    JSON.stringify({ role: "user", time: { created: userCreated } }),
  );
  db.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run(
    `${userId}-part`,
    userId,
    sessionId,
    JSON.stringify({ type: "text", text: userText }),
  );
  const assistantData = {
    role: "assistant",
    time: { created: assistantCreated },
    ...(model ? { modelID: model } : {}),
    ...(usage ? { tokens: usage, providerID: "opencode-zen" } : {}),
  };
  db.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run(
    assistantId,
    sessionId,
    JSON.stringify(assistantData),
  );
  db.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run(
    `${assistantId}-part`,
    assistantId,
    sessionId,
    JSON.stringify({ type: "text", text: assistantText }),
  );
}

function defaultNativeDbPath(home) {
  return path.join(home, ".local", "share", "opencode", "opencode.db");
}

function writeOpencodeInstanceEnv(stateRoot, instanceId, xdgDataHome) {
  writeSettings(stateRoot, [
    { instanceId: "opencode", environment: [] },
    { instanceId, environment: [{ name: "XDG_DATA_HOME", value: xdgDataHome }] },
  ]);
}

test("opencode T3 host claims opaque ses_ ids, hides deleted threads, keeps import history, and filters mirror rows", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-claim-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "claim-app");
    mkdirSync(repo, { recursive: true });

    const activeTid = "11111111-aaaa-4aaa-8aaa-111111111111";
    const deletedTid = "22222222-bbbb-4bbb-8bbb-222222222222";
    const importTid = "import:opencode:7cc33e50fffeab12CdEf34GhIj";
    const deletedImportTid = "import:opencode:8dd44f60fffef5DeletedImportKl";
    const delegateTid = "33333333-cccc-4ccc-8ccc-333333333333";
    const mirrorTid = "thread:subagent:abcdef0123456789";

    insertThread(t3db, { threadId: activeTid, title: "Active OpenCode Thread", providerInstanceId: "opencode", worktreePath: repo });
    const activePt = insertOpencodeProviderThread(t3db, { threadId: activeTid, instanceId: "opencode", nativeId: NATIVE_A });
    const activeNode = insertOpencodeTurn(t3db, { threadId: activeTid, providerThreadId: activePt, nativeId: NATIVE_A, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "m-active", threadId: activeTid, ordinal: 1, nodeId: activeNode, text: "Clean active prompt" });

    // Deleted after creation: native session still exists on disk but must never resurface.
    insertThread(t3db, {
      threadId: deletedTid,
      title: "Deleted OpenCode Thread",
      providerInstanceId: "opencode",
      worktreePath: repo,
      deletedAt: "2026-11-25T03:00:00Z",
    });
    const deletedPt = insertOpencodeProviderThread(t3db, { threadId: deletedTid, instanceId: "opencode", nativeId: NATIVE_B });
    insertOpencodeTurn(t3db, { threadId: deletedTid, providerThreadId: deletedPt, nativeId: NATIVE_B, instanceId: "opencode", ordinal: 1 });

    // External import: native session must stay visible even though the T3 thread is not ours to own.
    insertThread(t3db, {
      threadId: importTid,
      title: "Imported History",
      providerInstanceId: "opencode",
      worktreePath: repo,
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    const importPt = insertOpencodeProviderThread(t3db, { threadId: importTid, instanceId: "opencode", nativeId: NATIVE_C });
    insertOpencodeTurn(t3db, { threadId: importTid, providerThreadId: importPt, nativeId: NATIVE_C, instanceId: "opencode", ordinal: 1 });

    // Deleting an imported T3 thread must never hide the original CLI history.
    insertThread(t3db, {
      threadId: deletedImportTid,
      title: "Deleted Import",
      providerInstanceId: "opencode",
      worktreePath: repo,
      deletedAt: "2026-11-25T03:00:00Z",
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    const deletedImportPt = insertOpencodeProviderThread(t3db, { threadId: deletedImportTid, instanceId: "opencode", nativeId: NATIVE_E });
    insertOpencodeTurn(t3db, { threadId: deletedImportTid, providerThreadId: deletedImportPt, nativeId: NATIVE_E, instanceId: "opencode", ordinal: 1 });

    // Delegated subthread: stays visible and carries delegate lineage.
    insertThread(t3db, {
      threadId: delegateTid,
      title: "Delegated OpenCode Work",
      providerInstanceId: "opencode",
      worktreePath: repo,
      payload: { creationSource: "web", lineage: { relationshipToParent: "subagent", parentThreadId: activeTid, delegatedFrom: "agent:orchestrator" } },
    });
    const delegatePt = insertOpencodeProviderThread(t3db, { threadId: delegateTid, instanceId: "opencode", nativeId: NATIVE_D });
    insertOpencodeTurn(t3db, { threadId: delegateTid, providerThreadId: delegatePt, nativeId: NATIVE_D, instanceId: "opencode", ordinal: 1 });

    // Provider-created native subagent mirror: excluded from top-level and from claims.
    insertThread(t3db, {
      threadId: mirrorTid,
      title: "Mirror Subagent",
      providerInstanceId: "opencode",
      payload: { creationSource: "provider", lineage: { relationshipToParent: "subagent", parentThreadId: activeTid } },
    });
    insertOpencodeProviderThread(t3db, {
      threadId: mirrorTid,
      instanceId: "opencode",
      nativeId: NATIVE_A,
      providerThreadId: "provider-thread:provider:opencode:mirror-subagent",
    });
    t3db.close();

    const nativeDb = createNativeDb(defaultNativeDbPath(sandbox));
    for (const [sessionId, title, text] of [
      [NATIVE_A, "Active native session", "wrapped active"],
      [NATIVE_B, "Deleted native session", "wrapped deleted"],
      [NATIVE_C, "Imported native session", "imported original"],
      [NATIVE_D, "Delegated native session", "delegated prompt"],
      [NATIVE_E, "Deleted import native session", "deleted import original"],
    ]) {
      insertNativeSession(nativeDb, { sessionId, title, project: repo });
      insertNativeTurn(nativeDb, { sessionId, suffix: "1", userText: text });
    }
    const unrelatedId = "ses_5ee66f60fffeg7Unrelated99XyZ";
    insertNativeSession(nativeDb, { sessionId: unrelatedId, title: "Unrelated native", project: repo });
    insertNativeTurn(nativeDb, { sessionId: unrelatedId, suffix: "1", userText: "unrelated native prompt" });
    nativeDb.close();

    const list = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    ));
    const ids = list.map((d) => d.external_id).sort();
    assert.deepEqual(ids, [
      NATIVE_C,
      NATIVE_E,
      unrelatedId,
      `t3code:${activeTid}`,
      `t3code:${delegateTid}`,
    ].sort());
    assert.equal(new Set(ids).size, ids.length, "claimedNativeIds must prevent duplicate emission");
    assert.ok(!ids.includes(NATIVE_A), "claimed active native session must be skipped");
    assert.ok(!ids.includes(NATIVE_B), "deleted T3 thread must not resurface through native scan");
    assert.ok(!ids.includes(NATIVE_D), "delegated native session must be claimed by its T3 thread");
    assert.ok(!ids.some((id) => id.includes("thread:subagent:")), "mirror rows must be filtered");

    const activeDesc = list.find((d) => d.external_id === `t3code:${activeTid}`);
    assert.equal(activeDesc.title, "Active OpenCode Thread");
    assert.ok(activeDesc.version_token);
    assert.ok(activeDesc.source_locator.startsWith("t3code://"));

    const activeRead = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: activeDesc.external_id, source_locator: activeDesc.source_locator },
    }, { homeDir: sandbox }));
    const active = activeRead.find((s) => s.external_id === `t3code:${activeTid}`);
    assert.ok(active);
    assert.equal(active.execution_origin, "opencode-t3code");
    assert.equal(active.project_path, repo);
    assert.equal(active.source_fingerprint, activeDesc.version_token);
    assert.equal(active.turns.length, 1);
    assert.equal(active.turns[0].user_text, "Clean active prompt");

    // The imported native session remains readable through the native route.
    const imported = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: NATIVE_C },
    }, { homeDir: sandbox })).find((s) => s.external_id === NATIVE_C);
    assert.ok(imported, "imported native history must stay visible");
    assert.equal(imported.turns[0].user_text, "imported original");

    // Delegated thread is top-level visible with the exact cross-adapter key set.
    const delegateDesc = list.find((d) => d.external_id === `t3code:${delegateTid}`);
    const delegated = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: delegateDesc.external_id, source_locator: delegateDesc.source_locator },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${delegateTid}`);
    assert.ok(delegated);
    assert.equal(delegated.user_visible, true);
    const purpose = JSON.parse(delegated.execution_purpose);
    assert.equal(purpose.kind, "delegate_task");
    assert.equal(purpose.parent_thread_id, activeTid);
    assert.equal(purpose.parent_external_id, `t3code:${activeTid}`);
    assert.equal(purpose.delegated_from, "agent:orchestrator");
    assert.deepEqual(
      Object.keys(purpose).sort(),
      [
        "agent_role",
        "delegated_from",
        "kind",
        "parent_external_id",
        "parent_thread_id",
        "parent_turn_index",
        "relationship_to_parent",
        "spawn_anchor",
      ],
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host aggregates XDG_DATA_HOME account databases and falls back to the default single database", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-aggregate-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const altData = path.join(sandbox, "accounts", "alt-data");
    // The first instance repeats the default XDG_DATA_HOME: dedupe must keep one physical database.
    writeSettings(stateRoot, [
      { instanceId: "opencode", environment: [{ name: "XDG_DATA_HOME", value: path.join(sandbox, ".local", "share") }] },
      { instanceId: "opencode_alt", environment: [{ name: "XDG_DATA_HOME", value: altData }] },
    ]);

    const altSession = "ses_1aa22b30fffez9AltAccount01Ab";
    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "alt-app");
    mkdirSync(repo, { recursive: true });
    const tid = "44444444-dddd-4ddd-8ddd-444444444444";
    insertThread(t3db, { threadId: tid, title: "Alt Account Thread", providerInstanceId: "opencode_alt", worktreePath: repo });
    const pt = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode_alt", nativeId: altSession });
    const node = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: pt, nativeId: altSession, instanceId: "opencode_alt", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "m-alt", threadId: tid, ordinal: 1, nodeId: node, text: "Alt clean prompt" });
    t3db.close();

    const defaultDb = createNativeDb(defaultNativeDbPath(sandbox));
    const defaultSession = "ses_2bb33c40fffey8Default01CdEf";
    insertNativeSession(defaultDb, { sessionId: defaultSession, title: "Default session", project: repo });
    insertNativeTurn(defaultDb, { sessionId: defaultSession, suffix: "1", userText: "default prompt" });
    defaultDb.close();

    const altDb = createNativeDb(path.join(altData, "opencode", "opencode.db"));
    insertNativeSession(altDb, { sessionId: altSession, title: "Alt session", project: repo });
    insertNativeTurn(altDb, { sessionId: altSession, suffix: "1", userText: "alt wrapped prompt", usage: { input: 10, output: 5 } });
    altDb.close();

    const list = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    ));
    const ids = list.map((d) => d.external_id);
    assert.deepEqual(ids.sort(), [defaultSession, `t3code:${tid}`].sort());
    assert.equal(ids.filter((id) => id === defaultSession).length, 1, "repeated XDG_DATA_HOME must not duplicate native rows");

    const desc = list.find((d) => d.external_id === `t3code:${tid}`);
    const main = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: desc.external_id, source_locator: desc.source_locator },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(main);
    assert.equal(main.turns.length, 1);
    assert.equal(main.turns[0].user_text, "Alt clean prompt");
    assert.equal(main.turns[0].usage.input_tokens, 10);

    // An instance without environment overrides keeps the default database only.
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);
    const fallbackIds = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.deepEqual(fallbackIds.sort(), [defaultSession, `t3code:${tid}`].sort());
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host stitches account switches, isolates cross-provider turns, and aligns clean prompts by run id", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-stitch-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const accountA = path.join(sandbox, "accounts", "a");
    const accountB = path.join(sandbox, "accounts", "b");
    writeSettings(stateRoot, [
      { instanceId: "opencode_a", environment: [{ name: "XDG_DATA_HOME", value: accountA }] },
      { instanceId: "opencode_b", environment: [{ name: "XDG_DATA_HOME", value: accountB }] },
    ]);

    const segmentA = "ses_3cc44d50fffex7SwitchA001Gh";
    const segmentB = "ses_4dd55e60fffew6SwitchB002Ij";
    const tid = "55555555-eeee-4eee-8eee-555555555555";
    const repo = path.join(sandbox, "repos", "switch-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Switched Accounts", providerInstanceId: "opencode_a", worktreePath: repo });
    const ptA = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode_a", nativeId: segmentA });
    const ptB = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode_b", nativeId: segmentB });
    const node1 = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptA, nativeId: segmentA, instanceId: "opencode_a", ordinal: 1, turnNumber: 1 });
    insertForeignTurn(t3db, { threadId: tid, ordinal: 2, uuid: "88888888-ffff-4fff-8fff-888888888888" });
    const node3 = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptB, nativeId: segmentB, instanceId: "opencode_b", ordinal: 3, turnNumber: 1 });
    insertUserMessage(t3db, { messageId: "m1", threadId: tid, ordinal: 1, nodeId: node1, text: "Clean first prompt" });
    insertUserMessage(t3db, { messageId: "m2", threadId: tid, ordinal: 2, nodeId: "node-foreign", text: "Codex-only prompt" });
    insertUserMessage(t3db, { messageId: "m3", threadId: tid, ordinal: 3, nodeId: node3, text: "Clean third prompt" });
    t3db.close();

    const dbA = createNativeDb(path.join(accountA, "opencode", "opencode.db"));
    insertNativeSession(dbA, { sessionId: segmentA, title: "Segment A", project: repo, updatedAt: "2026-11-25T01:10:00Z" });
    insertNativeTurn(dbA, {
      sessionId: segmentA,
      suffix: "1",
      userText: "<t3_code_instructions>noise</t3_code_instructions>\nwrapped first",
      usage: { input: 100, output: 10 },
      model: "glm-5",
    });
    dbA.close();

    const dbB = createNativeDb(path.join(accountB, "opencode", "opencode.db"));
    insertNativeSession(dbB, { sessionId: segmentB, title: "Segment B", project: repo, updatedAt: "2026-11-25T01:30:00Z" });
    insertNativeTurn(dbB, {
      sessionId: segmentB,
      suffix: "1",
      userText: "<t3_code_orchestration_instructions>noise</t3_code_orchestration_instructions>\n<user_request>\nwrapped third\n</user_request>",
      usage: { input: 200, output: 20 },
      model: "glm-5",
    });
    dbB.close();

    const desc = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    )).find((d) => d.external_id === `t3code:${tid}`);
    assert.ok(desc);

    const main = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: desc.external_id, source_locator: desc.source_locator },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(main);
    assert.equal(main.turns.length, 2, "foreign provider turns must not be claimed");
    assert.deepEqual(main.turns.map((t) => t.turn_index), [0, 1]);
    assert.deepEqual(main.turns.map((t) => t.user_text), ["Clean first prompt", "Clean third prompt"]);
    assert.equal(main.turns[0].usage.input_tokens, 100);
    assert.equal(main.turns[1].usage.input_tokens, 200);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host unwraps wrapper shells when the database has no clean user message", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-unwrap-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const nativeId = "ses_6ff77a80fffev5Unwrap003Kl";
    const tid = "66666666-ffff-4fff-8fff-666666666666";
    const repo = path.join(sandbox, "repos", "unwrap-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Unwrap Thread", providerInstanceId: "opencode", worktreePath: repo });
    const pt = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "opencode", ordinal: 1 });
    t3db.close();

    const db = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(db, { sessionId: nativeId, title: "Unwrap native", project: repo });
    insertNativeTurn(db, {
      sessionId: nativeId,
      suffix: "1",
      userText: "<t3_code_instructions>\nMode instructions\n</t3_code_instructions>\n<user_request>\nReal user ask\n</user_request><runtime_info>hidden</runtime_info>",
    });
    db.close();

    const main = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: `t3code:${tid}` },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(main);
    assert.equal(main.turns[0].user_text, "Real user ask");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host folds native child sessions under the stitched thread and remaps their parent", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-subagent-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const nativeId = "ses_7aa88b90fffet4Child004Mn";
    const childId = "ses_8bb99ca0fffes3Child005Op";
    const tid = "77777777-aaaa-4aaa-8aaa-777777777777";
    const repo = path.join(sandbox, "repos", "child-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Child Thread", providerInstanceId: "opencode", worktreePath: repo });
    const pt = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    const node = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "m-child", threadId: tid, ordinal: 1, nodeId: node, text: "Parent clean prompt" });
    t3db.close();

    const db = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(db, { sessionId: nativeId, title: "Parent native", project: repo });
    insertNativeSession(db, { sessionId: childId, title: "Inspect child (@explore subagent)", project: repo, parentId: nativeId });
    insertNativeTurn(db, { sessionId: nativeId, suffix: "1", userText: "Parent clean prompt" });
    db.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run(
      `${nativeId}-assistant-task`,
      nativeId,
      JSON.stringify({ role: "assistant", time: { created: "2026-11-25T01:00:30Z" } }),
    );
    db.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run(
      `${nativeId}-part-task`,
      `${nativeId}-assistant-task`,
      nativeId,
      JSON.stringify({
        type: "tool",
        tool: "task",
        callID: "call-child-1",
        state: { status: "completed", input: { description: "Inspect child", subagent_type: "explore", prompt: "Inspect child" }, metadata: { sessionId: childId }, output: "Child complete" },
      }),
    );
    insertNativeTurn(db, { sessionId: childId, suffix: "1", userText: "Inspect child", assistantText: "Child complete" });
    db.close();

    const read = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: `t3code:${tid}` },
    }, { homeDir: sandbox }));
    const parent = read.find((s) => s.external_id === `t3code:${tid}`);
    const child = read.find((s) => s.external_id === `t3code:${tid}:subagent:${childId}`);
    assert.ok(parent);
    assert.ok(child);
    assert.equal(child.user_visible, false);
    assert.equal(child.execution_origin, "subagent");
    const purpose = JSON.parse(child.execution_purpose);
    assert.equal(purpose.parent_external_id, `t3code:${tid}`);

    const anchor = parent.turns[0].parts.find((p) => p.kind === "subagent");
    assert.ok(anchor);
    assert.equal(JSON.parse(anchor.metadata_json).child_external_id, `t3code:${tid}:subagent:${childId}`);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host routes explicit SQLite and state directories exclusively and never probes T3 from custom directories", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-routing-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const nativeId = "ses_9cc00db0fffer2Routing06Qr";
    const tid = "88888888-bbbb-4bbb-8bbb-888888888888";
    const repo = path.join(sandbox, "repos", "routing-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Routing Thread", providerInstanceId: "opencode", worktreePath: repo });
    const pt = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    const node = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "m-route", threadId: tid, ordinal: 1, nodeId: node, text: "Routing prompt" });
    t3db.close();

    const defaultDb = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(defaultDb, { sessionId: nativeId, title: "Routing native", project: repo });
    insertNativeTurn(defaultDb, { sessionId: nativeId, suffix: "1", userText: "Routing prompt" });
    defaultDb.close();

    const sqliteIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: path.join(stateRoot, "statev2.sqlite") },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(sqliteIds, [`t3code:${tid}`]);

    const dirIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: stateRoot },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(dirIds, [`t3code:${tid}`]);

    const customDir = path.join(sandbox, "custom-opencode");
    const customDb = createNativeDb(path.join(customDir, "opencode.db"));
    const customSession = "ses_0dd11ec0fffep1Custom07StUv";
    insertNativeSession(customDb, { sessionId: customSession, title: "Custom native", project: repo });
    insertNativeTurn(customDb, { sessionId: customSession, suffix: "1", userText: "custom native prompt" });
    customDb.close();

    const customIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: customDir },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(customIds, [customSession], "custom directories must not probe host T3 or default native data");

    const altHome = mkdtempSync(path.join(tmpdir(), "oc-t3-alt-home-"));
    const altState = path.join(sandbox, "alternate-t3");
    mkdirSync(altState, { recursive: true });
    const altTid = "99999999-cccc-4ccc-8ccc-999999999999";
    const altNative = "ses_1ee22fd0fffeo0EnvAlt08VwXy";
    const altDb = createT3Db(path.join(altState, "statev2.sqlite"));
    insertThread(altDb, { threadId: altTid, title: "Env Override Thread", providerInstanceId: "opencode", worktreePath: repo });
    const altPt = insertOpencodeProviderThread(altDb, { threadId: altTid, instanceId: "opencode", nativeId: altNative });
    const altNode = insertOpencodeTurn(altDb, { threadId: altTid, providerThreadId: altPt, nativeId: altNative, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(altDb, { messageId: "m-env", threadId: altTid, ordinal: 1, nodeId: altNode, text: "Env prompt" });
    altDb.close();
    const altNativeDb = createNativeDb(defaultNativeDbPath(altHome));
    insertNativeSession(altNativeDb, { sessionId: altNative, title: "Env native", project: repo });
    insertNativeTurn(altNativeDb, { sessionId: altNative, suffix: "1", userText: "Env prompt" });
    altNativeDb.close();
    try {
      const envIds = descriptorsOf(runAdapter(
        { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
        { homeDir: altHome, env: { ASSETIWEAVE_T3CODE_HOME: altState } },
      )).map((d) => d.external_id);
      assert.deepEqual(envIds, [`t3code:${altTid}`]);
    } finally {
      rmSync(altHome, { force: true, recursive: true });
    }
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host treats ses_ ids from provider thread/turn ids as opaque strings without any UUID gate", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-opaque-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const nativeId = "ses_2ff33d70fffed4Opaque10AbCd";
    const tid = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    const repo = path.join(sandbox, "repos", "opaque-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Opaque Id Thread", providerInstanceId: "opencode", worktreePath: repo });
    // No payload nativeThreadRef: the only source of the binding is the provider id suffix.
    const providerThreadId = `provider-thread:provider:opencode:provider-instance:opencode:native-thread:${nativeId}`;
    t3db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
      VALUES (?, ?, 'opencode', '2026-11-25T02:00:00Z', '{}', 'opencode', 'opencode')`).run(providerThreadId, tid);
    t3db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, ?, 'node-1', 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:01:00Z', '{}')`).run(
      `provider-turn:provider:opencode:native-turn:${nativeId}:turn:1`,
      tid,
      providerThreadId,
    );
    t3db.close();

    const db = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(db, { sessionId: nativeId, title: "Opaque native", project: repo });
    insertNativeTurn(db, { sessionId: nativeId, suffix: "1", userText: "opaque prompt" });
    db.close();

    const ids = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.deepEqual(ids, [`t3code:${tid}`], "ses_ binding must be claimed from the provider id suffix alone");
    assert.ok(!ids.includes(nativeId), "claimed opaque session must be skipped by the native host");

    const main = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: `t3code:${tid}` },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(main, "opaque native session must still be stitched into the T3 thread");
    assert.equal(main.turns.length, 1);
    assert.equal(main.turns[0].user_text, "opaque prompt");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host stitches only the new continuation segment of an imported thread and never claims its base", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-import-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const baseA = "ses_impbase000000000000001a";
    const contA = "ses_impcont000000000000002a";
    const baseB = "ses_impbase000000000000001b";
    const contB = "ses_impcont000000000000002b";
    const importTid = `import:opencode:${baseA}`;
    const deletedImportTid = `import:opencode:${baseB}`;
    const repo = path.join(sandbox, "repos", "import-app");
    mkdirSync(repo, { recursive: true });

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, {
      threadId: importTid,
      title: "Imported With Follow-up",
      providerInstanceId: "opencode",
      worktreePath: repo,
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    const importPt = insertOpencodeProviderThread(t3db, { threadId: importTid, instanceId: "opencode", nativeId: baseA });
    insertOpencodeTurn(t3db, { threadId: importTid, providerThreadId: importPt, nativeId: baseA, instanceId: "opencode", ordinal: 1 });
    const contNode = insertOpencodeTurn(t3db, { threadId: importTid, providerThreadId: importPt, nativeId: contA, instanceId: "opencode", ordinal: 2 });
    insertUserMessage(t3db, { messageId: "imp-2", threadId: importTid, ordinal: 2, nodeId: contNode, text: "Clean continuation" });

    insertThread(t3db, {
      threadId: deletedImportTid,
      title: "Deleted Imported With Follow-up",
      providerInstanceId: "opencode",
      worktreePath: repo,
      deletedAt: "2026-11-25T03:00:00Z",
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    const deletedPt = insertOpencodeProviderThread(t3db, { threadId: deletedImportTid, instanceId: "opencode", nativeId: baseB });
    insertOpencodeTurn(t3db, { threadId: deletedImportTid, providerThreadId: deletedPt, nativeId: baseB, instanceId: "opencode", ordinal: 1 });
    insertOpencodeTurn(t3db, { threadId: deletedImportTid, providerThreadId: deletedPt, nativeId: contB, instanceId: "opencode", ordinal: 2 });
    t3db.close();

    const db = createNativeDb(defaultNativeDbPath(sandbox));
    for (const [sessionId, text] of [
      [baseA, "imported base prompt"],
      [contA, "<t3_code_instructions>noise</t3_code_instructions>wrapped continuation"],
      [baseB, "deleted import base"],
      [contB, "deleted import continuation"],
    ]) {
      insertNativeSession(db, { sessionId, title: sessionId, project: repo });
      insertNativeTurn(db, { sessionId, suffix: "1", userText: text });
    }
    db.close();

    const list = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    ));
    const ids = list.map((d) => d.external_id);
    assert.ok(ids.includes(baseA), "imported base segment must stay native-owned and visible");
    assert.ok(ids.includes(baseB), "deleted import base must stay native-owned and visible");
    assert.ok(ids.includes(`t3code:${importTid}`), "T3 must stitch the new continuation segment");
    assert.ok(!ids.includes(contA), "continuation segment must be claimed by T3, not duplicated");
    assert.ok(!ids.includes(contB), "deleted import continuation must not resurface as a bare native session");
    assert.ok(!ids.includes(`t3code:${deletedImportTid}`), "deleted import thread must never be emitted");

    const desc = list.find((d) => d.external_id === `t3code:${importTid}`);
    const read = sessionsOf(runAdapter(
      {
        method: "read_session",
        source: { kind: "live", location: "" },
        params: { session_id: desc.external_id, source_locator: desc.source_locator },
      },
      { homeDir: sandbox },
    )).find((s) => s.external_id === `t3code:${importTid}`);
    assert.ok(read);
    assert.equal(read.turns.length, 1, "only the continuation segment is stitched");
    assert.equal(read.turns[0].user_text, "Clean continuation");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host resolves OPENCODE_DATA_DIR, XDG_DATA_HOME and OPENCODE_DB by the real dataHome/opencode rule", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-dataenv-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const altData = path.join(sandbox, "accounts", "alt");
    const dirX = path.join(sandbox, "accounts", "x");
    const dirY = path.join(sandbox, "accounts", "y");
    writeSettings(stateRoot, [{
      instanceId: "opencode_env",
      environment: [
        { name: "XDG_DATA_HOME", value: altData },
        { name: "OPENCODE_DB", value: "custom.db" },
        { name: "OPENCODE_DATA_DIR", value: `${dirX}, ${dirY}` },
      ],
    }]);

    const repo = path.join(sandbox, "repos", "data-env");
    mkdirSync(repo, { recursive: true });

    const sessionDefault = "ses_dataenv00000000000001";
    const sessionAlt = "ses_dataenv00000000000002";
    const sessionX = "ses_dataenv00000000000003";
    const sessionY = "ses_dataenv00000000000004";
    const sessionDecoy = "ses_dataenv00000000000005";

    const defaultDb = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(defaultDb, { sessionId: sessionDefault, title: "Default", project: repo });
    insertNativeTurn(defaultDb, { sessionId: sessionDefault, suffix: "1", userText: "default prompt" });
    defaultDb.close();

    for (const [dataHome, sessionId] of [
      [altData, sessionAlt],
      [dirX, sessionX],
      [dirY, sessionY],
    ]) {
      const db = createNativeDb(path.join(dataHome, "opencode", "custom.db"));
      insertNativeSession(db, { sessionId, title: sessionId, project: repo });
      insertNativeTurn(db, { sessionId, suffix: "1", userText: `prompt ${sessionId}` });
      db.close();
    }
    // 同一数据根下的默认文件名数据库不得被误扫：OPENCODE_DB 才是权威库名。
    const decoy = createNativeDb(path.join(altData, "opencode", "opencode.db"));
    insertNativeSession(decoy, { sessionId: sessionDecoy, title: "Decoy", project: repo });
    insertNativeTurn(decoy, { sessionId: sessionDecoy, suffix: "1", userText: "decoy prompt" });
    decoy.close();

    const ids = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id).sort();
    assert.deepEqual(
      ids,
      [sessionAlt, sessionDefault, sessionX, sessionY].sort(),
      "all OPENCODE_DATA_DIR roots plus the XDG default must be scanned through <dataHome>/opencode/<OPENCODE_DB>",
    );
    assert.ok(!ids.includes(sessionDecoy), "OPENCODE_DB must override the database filename instead of scanning opencode.db");
    assert.equal(ids.filter((id) => id === sessionAlt).length, 1, "aggregated databases must not duplicate sessions");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode live source with ~/.local/share/opencode/opencode.db still discovers T3 threads and multi-account DBs", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-live-loc-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const altData = path.join(sandbox, "accounts", "alt");
    writeSettings(stateRoot, [{
      instanceId: "opencode_alt",
      environment: [{ name: "XDG_DATA_HOME", value: altData }],
    }]);

    const repo = path.join(sandbox, "repos", "oc-live-loc");
    mkdirSync(repo, { recursive: true });
    const defaultDb = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(defaultDb, { sessionId: NATIVE_A, title: "T3 Owned", project: repo });
    insertNativeTurn(defaultDb, { sessionId: NATIVE_A, suffix: "1", userText: "raw prompt" });
    defaultDb.close();

    const altDb = createNativeDb(path.join(altData, "opencode", "opencode.db"));
    insertNativeSession(altDb, { sessionId: NATIVE_B, title: "Alt Account Session", project: repo });
    insertNativeTurn(altDb, { sessionId: NATIVE_B, suffix: "1", userText: "alt prompt" });
    altDb.close();

    const tid = "9999aaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const t3Db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3Db, { threadId: tid, title: "OC Live T3", providerInstanceId: "opencode", worktreePath: repo });
    const pt = insertOpencodeProviderThread(t3Db, { threadId: tid, instanceId: "opencode", nativeId: NATIVE_A });
    insertOpencodeTurn(t3Db, { threadId: tid, providerThreadId: pt, nativeId: NATIVE_A, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3Db, { messageId: "oc-ll-1", threadId: tid, ordinal: 1, nodeId: "node-oc-1", text: "Clean OC prompt", runId: `run:thread:${tid}:ordinal:1` });
    t3Db.close();

    for (const loc of ["~/.local/share/opencode/opencode.db", "~/.local/share/opencode"]) {
      const ids = descriptorsOf(runAdapter(
        { method: "list_sessions", source: { kind: "live", location: loc }, params: {} },
        { homeDir: sandbox },
      )).map((d) => d.external_id);
      assert.ok(ids.includes(`t3code:${tid}`), `live location ${loc} must discover T3 OpenCode thread`);
      assert.ok(!ids.includes(NATIVE_A), `live location ${loc} must shield claimed native id ${NATIVE_A}`);
      assert.ok(ids.includes(NATIVE_B), `live location ${loc} must aggregate multi-account DB session`);

      const read = sessionsOf(runAdapter(
        { method: "read_session", source: { kind: "live", location: loc }, params: { session_id: `t3code:${tid}` } },
        { homeDir: sandbox },
      ));
      assert.equal(read.length, 1, `live location ${loc} must read T3 OpenCode thread by session_id`);
    }
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("opencode T3 host handles real T3 v2 msg_t3_turn_ / bare msg_ turns backed by OpenCode v2 tables", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-v2-real-shape-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);

    const repo = path.join(sandbox, "repos", "t3-v2-oc");
    mkdirSync(repo, { recursive: true });

    const nativeDbPath = defaultNativeDbPath(sandbox);
    mkdirSync(path.dirname(nativeDbPath), { recursive: true });
    const nativeDb = new DatabaseSync(nativeDbPath);
    const t1 = Date.parse("2026-12-15T01:31:40.516Z");
    const t1End = Date.parse("2026-12-15T01:33:39.248Z");
    const t2 = Date.parse("2026-12-15T01:35:59.525Z");
    const t2End = Date.parse("2026-12-15T01:36:47.442Z");
    nativeDb.exec(`
      CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);
      CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
      CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT, PRIMARY KEY (message_id, ordinal));
    `);
    nativeDb.prepare("INSERT INTO session_v2 VALUES (?, 'p1', NULL, 'T3 V2 Native', ?, ?, ?)").run(NATIVE_A, repo, t1, t2End);
    nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'user', 1, ?, ?, ?)").run(
      `msg_t3_turn_${NATIVE_A}:run-attempt:run:run%3Athread%3Atest%3Aordinal%3A1:attempt:1`,
      NATIVE_A,
      t1,
      t1,
      JSON.stringify({ time: { created: t1 }, text: "<t3_code_instructions>wrap</t3_code_instructions>\nfirst raw prompt" }),
    );
    nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'assistant', 2, ?, ?, ?)").run(
      "msg_a1",
      NATIVE_A,
      t1 + 50,
      t1End,
      JSON.stringify({
        time: { created: t1 + 50, completed: t1End },
        model: { id: "deepseek-v4.1-flash-free", providerID: "opencode" },
        tokens: { input: 100, output: 20, reasoning: 5, cache: { read: 50, write: 0 } },
        content: [],
      }),
    );
    nativeDb.prepare("INSERT INTO session_part VALUES ('msg_a1', ?, 0, 'text', NULL, ?, ?, ?)").run(
      NATIVE_A,
      t1 + 100,
      t1End,
      JSON.stringify({ type: "text", text: "First v2 answer" }),
    );
    nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'user', 3, ?, ?, ?)").run(
      "msg_24fc5137a001eSXYvJgX7J9ve3",
      NATIVE_A,
      t2,
      t2,
      JSON.stringify({ time: { created: t2 }, text: "second raw prompt" }),
    );
    nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'assistant', 4, ?, ?, ?)").run(
      "msg_a2",
      NATIVE_A,
      t2 + 50,
      t2End,
      JSON.stringify({
        time: { created: t2 + 50, completed: t2End },
        model: { id: "deepseek-v4.1-flash-free", providerID: "opencode" },
        tokens: { input: 80, output: 30, reasoning: 0, cache: { read: 100, write: 0 } },
        content: [],
      }),
    );
    nativeDb.prepare("INSERT INTO session_part VALUES ('msg_a2', ?, 0, 'text', NULL, ?, ?, ?)").run(
      NATIVE_A,
      t2 + 100,
      t2End,
      JSON.stringify({ type: "text", text: "Second v2 answer" }),
    );
    nativeDb.close();

    const tid = "0ca71fae-4a4c-4a8f-b7ed-036a6159309a";
    const t3Db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3Db, {
      threadId: tid,
      title: "推荐技术选型入门解析",
      providerInstanceId: "opencode",
      worktreePath: repo,
      createdAt: "2026-12-15T01:31:34.432Z",
      updatedAt: "2026-12-15T01:36:47.484Z",
    });
    const ptId = `provider-thread:provider:opencode:native-thread:pending%3Arun%3Athread%3A${tid}%3Aordinal%3A1`;
    insertOpencodeProviderThread(t3Db, {
      threadId: tid,
      instanceId: "opencode",
      nativeId: NATIVE_A,
      providerThreadId: ptId,
    });
    const encodedTid = tid;
    const node1 = `node:run:run%3Athread%3A${encodedTid}%3Aordinal%3A1:root`;
    const node2 = `node:run:run%3Athread%3A${encodedTid}%3Aordinal%3A2:root`;
    t3Db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, ?, ?, 1, 'completed', '2026-12-15T01:31:39.180Z', '2026-12-15T01:33:39.262Z', ?)`).run(
      `provider-turn:provider:opencode:native-turn:${NATIVE_A}%3Aattempt%3Arun-attempt%3Arun%3Arun%253Athread%253A${encodedTid}%253Aordinal%253A1%3Aattempt%3A1`,
      tid,
      ptId,
      node1,
      JSON.stringify({
        nodeId: node1,
        nativeTurnRef: {
          driver: "opencode",
          nativeId: `msg_t3_turn_${NATIVE_A}:run-attempt:run:run%3Athread%3A${encodedTid}%3Aordinal%3A1:attempt:1`,
          strength: "weak",
        },
      }),
    );
    t3Db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, ?, ?, 2, 'completed', '2026-12-15T01:35:59.520Z', '2026-12-15T01:36:47.460Z', ?)`).run(
      `provider-turn:provider:opencode:native-turn:${NATIVE_A}%3Aattempt%3Arun-attempt%3Arun%3Arun%253Athread%253A${encodedTid}%253Aordinal%253A2%3Aattempt%3A1`,
      tid,
      ptId,
      node2,
      JSON.stringify({
        nodeId: node2,
        nativeTurnRef: {
          driver: "opencode",
          nativeId: "msg_24fc5137a001eSXYvJgX7J9ve3",
          strength: "weak",
        },
      }),
    );
    insertUserMessage(t3Db, { messageId: "m1", threadId: tid, ordinal: 1, nodeId: node1, text: "Clean prompt 1" });
    insertUserMessage(t3Db, { messageId: "m2", threadId: tid, ordinal: 2, nodeId: node2, text: "Clean prompt 2" });
    t3Db.close();

    const listEvents = runAdapter(
      { method: "list_sessions", source: { kind: "live", location: "~/.local/share/opencode/opencode.db" }, params: {} },
      { homeDir: sandbox },
    );
    const descriptors = descriptorsOf(listEvents);
    assert.deepEqual(descriptors.map((d) => d.external_id), [`t3code:${tid}`], "must claim NATIVE_A and emit only t3code:<tid>");
    assert.equal(descriptors[0].updated_at, "2026-12-15T01:36:47.484Z");

    const readEvents = runAdapter(
      { method: "read_session", source: { kind: "live", location: "~/.local/share/opencode/opencode.db" }, params: { session_id: `t3code:${tid}` } },
      { homeDir: sandbox },
    );
    assert.equal(readEvents.filter((ev) => ev.type === "warning" || ev.type === "error").length, 0, "must emit zero warnings");
    const sessions = sessionsOf(readEvents);
    assert.equal(sessions.length, 1);
    const [session] = sessions;
    assert.equal(session.title, "推荐技术选型入门解析");
    assert.equal(session.started_at, "2026-12-15T01:31:40.516Z");
    assert.equal(session.updated_at, "2026-12-15T01:36:47.442Z");
    assert.deepEqual(session.turns.map((t) => t.user_text), ["Clean prompt 1", "Clean prompt 2"]);
    assert.deepEqual(session.turns.map((t) => t.model), ["deepseek-v4.1-flash-free", "deepseek-v4.1-flash-free"]);
    assert.deepEqual(
      session.turns.map((t) => t.parts.find((p) => p.content_card?.kind === "opencode.answer")?.text),
      ["First v2 answer", "Second v2 answer"],
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("OpenCode T3 host continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-continuation-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);
    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "continuation-app");
    mkdirSync(repo, { recursive: true });
    const tid = "0d000000-0000-4000-8000-000000000001";
    const nativeId = "ses_continuation00000000001";
    insertThread(t3db, { threadId: tid, title: "OpenCode T3 Continuation", providerInstanceId: "opencode", worktreePath: repo });
    const ptId = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    const nodeId = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "msg-cont-1", threadId: tid, ordinal: 1, nodeId, text: "检查构建" });
    t3db.close();

    const nativeDb = createNativeDb(defaultNativeDbPath(sandbox));
    insertNativeSession(nativeDb, { sessionId: nativeId, title: "OpenCode Native Continuation", project: repo });
    const message = (role, created) => JSON.stringify({ role, time: { created } });
    const textPart = (text) => JSON.stringify({ type: "text", text });
    const toolPart = JSON.stringify({
      type: "tool",
      tool: "read",
      callID: "read-1",
      state: { status: "completed", input: { filePath: "src/app.js" }, output: "source" },
    });
    nativeDb.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run("m-u1", nativeId, message("user", "2026-11-25T01:00:00Z"));
    nativeDb.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run("p-u1", "m-u1", nativeId, textPart("检查构建"));
    nativeDb.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run("m-a1", nativeId, message("assistant", "2026-11-25T01:00:01Z"));
    nativeDb.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run("p-a1", "m-a1", nativeId, toolPart);
    nativeDb.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run("m-u2", nativeId, message("user", "2026-11-25T01:00:02Z"));
    nativeDb.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run("p-u2", "m-u2", nativeId, textPart("继续"));
    nativeDb.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run("m-a2", nativeId, message("assistant", "2026-11-25T01:00:03Z"));
    nativeDb.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run("p-a2", "m-a2", nativeId, textPart("构建通过。"));
    nativeDb.close();

    const policyHome = path.join(sandbox, "policy-home");
    const overridePath = path.join(policyHome, "adapter-rules", "turn-continuation.json");
    mkdirSync(path.dirname(overridePath), { recursive: true });
    const options = { homeDir: sandbox, env: { ASSETIWEAVE_HOME: policyHome } };
    const source = { kind: "live", location: "" };
    const readOnce = () => {
      const descriptor = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
        .find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(descriptor);
      const session = sessionsOf(runAdapter({
        method: "read_session",
        source,
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }, options)).find((entry) => entry.external_id === `t3code:${tid}`);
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
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("OpenCode T3 host ignores shared opencode.db WAL checkpoint, unrelated writes, and mtime changes", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-wal-isolation-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);
    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "wal-app");
    mkdirSync(repo, { recursive: true });
    const tid = "0e000000-0000-4000-8000-000000000001";
    const nativeId = "ses_walisolation00000000001";
    const unrelatedId = "ses_walunrelated00000000002";
    insertThread(t3db, { threadId: tid, title: "WAL Isolation", providerInstanceId: "opencode", worktreePath: repo });
    const ptId = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    const nodeId = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "msg-wal-1", threadId: tid, ordinal: 1, nodeId, text: "Check WAL" });
    t3db.close();

    const dbPath = defaultNativeDbPath(sandbox);
    const nativeDb = createNativeDb(dbPath);
    nativeDb.exec("PRAGMA journal_mode = WAL;");
    insertNativeSession(nativeDb, { sessionId: nativeId, title: "Target", project: repo });
    insertNativeTurn(nativeDb, { sessionId: nativeId, suffix: "1", userText: "Check WAL", assistantText: "Done" });
    const source = { kind: "live", location: "" };
    const options = { homeDir: sandbox };

    const beforeDesc = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
      .find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(beforeDesc);

    // 写入无关会话 + WAL checkpoint + 强制修改库文件 mtime。
    insertNativeSession(nativeDb, { sessionId: unrelatedId, title: "Unrelated", project: repo });
    insertNativeTurn(nativeDb, { sessionId: unrelatedId, suffix: "u1", userText: "Other", assistantText: "Other done" });
    nativeDb.exec("PRAGMA wal_checkpoint(FULL);");
    const future = new Date(Date.now() + 10_000);
    utimesSync(dbPath, future, future);
    nativeDb.close();

    const afterRead = sessionsOf(runAdapter({
      method: "read_session",
      source,
      params: { session_id: beforeDesc.external_id, source_locator: beforeDesc.source_locator },
    }, options)).find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(afterRead);
    assert.equal(afterRead.source_fingerprint, beforeDesc.version_token);

    const afterDesc = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
      .find((entry) => entry.external_id === `t3code:${tid}`);
    assert.equal(afterDesc.version_token, beforeDesc.version_token);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("OpenCode T3 host version_token stays deterministic across dual v1+v2 tables with equal child timestamps", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-dual-table-child-order-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);
    const repo = path.join(sandbox, "repos", "dual-child-app");
    mkdirSync(repo, { recursive: true });
    const tid = "0f000000-0000-4000-8000-000000000001";
    const parentId = "ses_dualparent0000000000001";
    const childA = "ses_dualchildA0000000000001";
    const childB = "ses_dualchildB0000000000002";
    const sameTs = 1798000005000;

    const dbPath = defaultNativeDbPath(sandbox);
    const nativeDb = createNativeDb(dbPath);
    nativeDb.exec(`
      CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);
      CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
      CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
    `);
    const seedV2 = (id, parent, updatedAt) => {
      nativeDb.prepare("INSERT INTO session_v2 VALUES (?, 'p1', ?, ?, ?, ?, ?)").run(id, parent, `Title ${id}`, repo, updatedAt, updatedAt);
      nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'user', 1, ?, ?, ?)").run(`mu-${id}`, id, updatedAt, updatedAt, JSON.stringify({ role: "user", time: { created: updatedAt } }));
      nativeDb.prepare("INSERT INTO session_part VALUES (?, ?, 1, 'text', NULL, ?, ?, ?)").run(`mu-${id}`, id, updatedAt, updatedAt, JSON.stringify({ type: "text", text: "Hello" }));
      nativeDb.prepare("INSERT INTO session_message VALUES (?, ?, 'assistant', 2, ?, ?, ?)").run(`ma-${id}`, id, updatedAt + 1, updatedAt + 1, JSON.stringify({ role: "assistant", time: { created: updatedAt + 1 } }));
      nativeDb.prepare("INSERT INTO session_part VALUES (?, ?, 1, 'text', NULL, ?, ?, ?)").run(`ma-${id}`, id, updatedAt + 1, updatedAt + 1, JSON.stringify({ type: "text", text: "Answer" }));
    };
    seedV2(parentId, null, 1798000000000);
    seedV2(childA, parentId, sameTs);
    seedV2(childB, parentId, sameTs);
    // 写入同 ID 的空 v1 行验证 hasNoVersionRows("0:0") 仍优先 v2。
    nativeDb.prepare("INSERT INTO session (id, title, project, updated_at, parent_id) VALUES (?, 'Empty v1', ?, ?, NULL)")
      .run(parentId, repo, "2026-12-20T00:00:00.000Z");
    insertNativeSession(nativeDb, { sessionId: "ses_v1only00000000000000001", title: "V1 only", project: repo });
    nativeDb.close();

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "Dual Table Order", providerInstanceId: "opencode", worktreePath: repo });
    const ptId = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId: parentId });
    const nodeId = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptId, nativeId: parentId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "msg-dual-1", threadId: tid, ordinal: 1, nodeId, text: "Hello" });
    t3db.close();

    const source = { kind: "live", location: "" };
    const options = { homeDir: sandbox };
    const desc = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
      .find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(desc);
    const read = sessionsOf(runAdapter({
      method: "read_session",
      source,
      params: { session_id: desc.external_id, source_locator: desc.source_locator },
    }, options)).find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(read);
    assert.equal(read.source_fingerprint, desc.version_token);
    assert.equal(read.turns[0].parts.find((p) => p.content_card?.kind === "opencode.answer")?.text, "Answer");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("OpenCode v1 version token detects non-tail part deletion and timestamped in-place updates", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "oc-t3-v1-sensitivity-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    writeSettings(stateRoot, [{ instanceId: "opencode", environment: [] }]);
    const repo = path.join(sandbox, "repos", "v1-sens-app");
    mkdirSync(repo, { recursive: true });
    const tid = "10000000-0000-4000-8000-000000000001";
    const nativeId = "ses_v1sensitivity0000000001";

    const dbPath = defaultNativeDbPath(sandbox);
    mkdirSync(path.dirname(dbPath), { recursive: true });
    const nativeDb = new DatabaseSync(dbPath);
    nativeDb.exec(`
      CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER);
      CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
      CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
    `);
    nativeDb.prepare("INSERT INTO session VALUES (?, NULL, 'V1 Sens', ?, 1797000000000, 1797000000000)").run(nativeId, repo);
    nativeDb.prepare("INSERT INTO message VALUES ('m1', ?, 1797000000000, 1797000000000, ?)").run(nativeId, JSON.stringify({ role: "user", time: { created: 1797000000000 } }));
    nativeDb.prepare("INSERT INTO part VALUES ('p1', 'm1', ?, 1797000000000, 1797000000000, ?)").run(nativeId, JSON.stringify({ type: "text", text: "Prompt" }));
    nativeDb.prepare("INSERT INTO message VALUES ('m2', ?, 1797000000001, 1797000000001, ?)").run(nativeId, JSON.stringify({ role: "assistant", time: { created: 1797000000001 } }));
    nativeDb.prepare("INSERT INTO part VALUES ('p2', 'm2', ?, 1797000000001, 1797000000001, ?)").run(nativeId, JSON.stringify({ type: "text", text: "First part" }));
    nativeDb.prepare("INSERT INTO part VALUES ('p3', 'm2', ?, 1797000000002, 1797000000002, ?)").run(nativeId, JSON.stringify({ type: "text", text: "Tail part" }));

    const t3db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    insertThread(t3db, { threadId: tid, title: "V1 Sensitivity", providerInstanceId: "opencode", worktreePath: repo });
    const ptId = insertOpencodeProviderThread(t3db, { threadId: tid, instanceId: "opencode", nativeId });
    const nodeId = insertOpencodeTurn(t3db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "opencode", ordinal: 1 });
    insertUserMessage(t3db, { messageId: "msg-v1-1", threadId: tid, ordinal: 1, nodeId, text: "Prompt" });
    t3db.close();

    const source = { kind: "live", location: "" };
    const options = { homeDir: sandbox };
    const readPair = () => {
      const descriptor = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
        .find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(descriptor);
      const session = sessionsOf(runAdapter({
        method: "read_session",
        source,
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }, options)).find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(session);
      assert.equal(session.source_fingerprint, descriptor.version_token);
      return descriptor.version_token;
    };

    const baseToken = readPair();

    // 原地更新 tail part 并推进 part.time_updated（不改 session.time_updated）。
    nativeDb.prepare("UPDATE part SET time_updated = 1797000009999, data = ? WHERE id = 'p3'")
      .run(JSON.stringify({ type: "text", text: "Tail part edited" }));
    const updatedToken = readPair();
    assert.notEqual(updatedToken, baseToken);

    // 删除非末条 part（不改 session.time_updated）。
    nativeDb.prepare("DELETE FROM part WHERE id = 'p2'").run();
    const deletedToken = readPair();
    assert.notEqual(deletedToken, updatedToken);
    nativeDb.close();
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});
