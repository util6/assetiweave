import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/claude-code/adapter.mjs");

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

function skippedOf(events) {
  return events.filter((ev) => ev.type === "item" && ev.item?.kind === "session_skipped").map((ev) => ev.item);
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
      provider_instance_id TEXT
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
  tid,
  title,
  providerInstanceId = "claude",
  createdAt = "2026-11-25T01:00:00Z",
  updatedAt = "2026-11-25T02:00:00Z",
  archivedAt = null,
  deletedAt = null,
  worktreePath = null,
  payload = {},
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_threads
    (thread_id, project_id, title, default_provider, created_at, updated_at, archived_at, deleted_at, payload_json, provider_instance_id)
    VALUES (?, 'proj-1', ?, 'claude', ?, ?, ?, ?, ?, ?)`).run(
    tid,
    title,
    createdAt,
    updatedAt,
    archivedAt,
    deletedAt,
    JSON.stringify({
      id: tid,
      title,
      archivedAt,
      deletedAt,
      worktreePath,
      providerInstanceId,
      creationSource: "web",
      ...payload,
    }),
    providerInstanceId,
  );
}

function insertProviderThread(db, {
  tid,
  ptId,
  nativeId,
  provider = "claude",
  driver = "claude",
  instanceId = "claude",
  channel = null,
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, ?, '2026-11-25T02:00:00Z', ?, ?, ?)`).run(
    ptId,
    tid,
    provider,
    JSON.stringify({
      id: ptId,
      driver,
      providerInstanceId: instanceId,
      nativeThreadRef: nativeId ? { nativeId, driver } : null,
    }),
    driver,
    instanceId,
  );
  return { ptId, channel };
}

function insertTurn(db, {
  tid,
  ptId,
  nativeId,
  ordinal = 1,
  driver = "claude",
  channel = null,
  nodeId = null,
  runId = null,
  startedAt = "2026-11-25T01:00:00Z",
  completedAt = "2026-11-25T01:01:00Z",
}) {
  const resolvedNode = nodeId ?? `node:run:run%3Athread%3A${tid}%3Aordinal%3A${ordinal}:root`;
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, ?, 'completed', ?, ?, ?)`).run(
    `provider-turn:provider:${driver}:native-turn:${nativeId}:turn:${ordinal}`,
    tid,
    ptId,
    resolvedNode,
    ordinal,
    startedAt,
    completedAt,
    JSON.stringify({
      nativeTurnRef: { driver, nativeId: `${nativeId}:turn:${ordinal}` },
      runId: runId ?? `run:thread:${tid}:ordinal:${ordinal}`,
      nodeId: resolvedNode,
    }),
  );
  return { nodeId: resolvedNode, runId: runId ?? `run:thread:${tid}:ordinal:${ordinal}` };
}

function insertUserMessage(db, { messageId, tid, text, runId = null, nodeId = null }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`).run(
    messageId,
    tid,
    runId,
    nodeId,
    JSON.stringify({ createdBy: "user", creationSource: "web", text }),
  );
}

function writeSettings(stateRoot, instances) {
  mkdirSync(stateRoot, { recursive: true });
  const providerInstances = {};
  for (const inst of instances) {
    const entry = { driver: inst.driver ?? "claude", enabled: inst.enabled !== false };
    if (inst.homePath) entry.config = { homePath: inst.homePath };
    if (inst.env) entry.environment = inst.env;
    providerInstances[inst.instanceId] = entry;
  }
  writeFileSync(path.join(stateRoot, "settings.json"), JSON.stringify({ providerInstances }));
}

function writeNativeSession(configDir, projectSlug, sessionId, lines) {
  const projectDir = path.join(configDir, "projects", projectSlug);
  mkdirSync(projectDir, { recursive: true });
  const filePath = path.join(projectDir, `${sessionId}.jsonl`);
  writeFileSync(filePath, lines.map((line) => JSON.stringify(line)).join("\n"));
  return filePath;
}

function userRow({ timestamp = "2026-11-25T01:00:00Z", text, sessionId, cwd = "/project", uuid = null }) {
  return {
    type: "user",
    ...(uuid ? { uuid } : {}),
    timestamp,
    sessionId,
    cwd,
    message: { role: "user", content: [{ type: "text", text }] },
  };
}

function assistantRow({ timestamp = "2026-11-25T01:00:05Z", text, sessionId, cwd = "/project", uuid = null, content = null }) {
  return {
    type: "assistant",
    ...(uuid ? { uuid } : {}),
    timestamp,
    sessionId,
    cwd,
    message: {
      role: "assistant",
      model: "claude-sonnet-4",
      content: content ?? [{ type: "text", text }],
    },
  };
}

function simpleSession(sessionId, prompt, answer, cwd = "/project") {
  return [
    userRow({ timestamp: "2026-11-25T01:00:00Z", text: prompt, sessionId, cwd }),
    assistantRow({ timestamp: "2026-11-25T01:00:05Z", text: answer, sessionId, cwd }),
  ];
}

function writeSubagent(parentDir, parentSessionId, agentId, { toolUseId, description = "Audit", prompt, answer }) {
  const subagentsDir = path.join(parentDir, parentSessionId, "subagents");
  mkdirSync(subagentsDir, { recursive: true });
  const filePath = path.join(subagentsDir, `agent-${agentId}.jsonl`);
  writeFileSync(filePath, simpleSession(parentSessionId, prompt, answer).map((line) => JSON.stringify(line)).join("\n"));
  writeFileSync(
    path.join(subagentsDir, `agent-${agentId}.meta.json`),
    JSON.stringify({ agentType: "Explore", description, toolUseId, spawnDepth: 1 }),
  );
  return filePath;
}

// ---------------------------------------------------------------------------
// 1. 认领屏蔽 / 删除态 / 外部导入 / 多账号聚合
// ---------------------------------------------------------------------------

test("claude-code T3 host claims T3-bound native sessions, keeps deleted threads out, preserves imports, and aggregates multi-account roots", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-claims-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    const workHome = path.join(sandbox, "accounts", "work");
    const envHome = path.join(sandbox, "accounts", "env");
    const disabledHome = path.join(sandbox, "accounts", "disabled");
    mkdirSync(disabledHome, { recursive: true });

    writeSettings(stateRoot, [
      { instanceId: "claude", driver: "claude" },
      { instanceId: "claude_work", driver: "claude-code", homePath: workHome },
      { instanceId: "claude_env", driver: "claude-code", env: [{ name: "CLAUDE_CONFIG_DIR", value: envHome }] },
      { instanceId: "claude_off", driver: "claude", homePath: disabledHome, enabled: false },
    ]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));

    const t1 = "10000000-0000-4000-8000-000000000001";
    const tDeleted = "10000000-0000-4000-8000-000000000002";
    const tImport = "import:claude:20000000-0000-4000-8000-000000000003";
    const tWork = "10000000-0000-4000-8000-000000000004";
    const tEnv = "10000000-0000-4000-8000-000000000005";

    const nClaimed = "30000000-0000-4000-8000-000000000001";
    const nDeleted = "30000000-0000-4000-8000-000000000002";
    const nImport = "30000000-0000-4000-8000-000000000003";
    const nWork = "30000000-0000-4000-8000-000000000004";
    const nEnv = "30000000-0000-4000-8000-000000000005";
    const nNativeOnly = "30000000-0000-4000-8000-000000000006";
    const nWorkOnly = "30000000-0000-4000-8000-000000000007";

    // Active T3 thread bound to nClaimed
    insertThread(db, { tid: t1, title: "Active T3 Thread" });
    insertProviderThread(db, { tid: t1, ptId: `pt-${t1}`, nativeId: nClaimed });
    insertTurn(db, { tid: t1, ptId: `pt-${t1}`, nativeId: nClaimed });

    // Deleted T3 thread bound to nDeleted -> must vanish entirely
    insertThread(db, { tid: tDeleted, title: "Deleted T3 Thread", deletedAt: "2026-11-25T03:00:00Z" });
    insertProviderThread(db, { tid: tDeleted, ptId: `pt-${tDeleted}`, nativeId: nDeleted });
    insertTurn(db, { tid: tDeleted, ptId: `pt-${tDeleted}`, nativeId: nDeleted });

    // External import thread -> native history must stay visible, never claimed
    insertThread(db, {
      tid: tImport,
      title: "Imported Claude History",
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    insertProviderThread(db, { tid: tImport, ptId: `pt-${tImport}`, nativeId: nImport });

    // Active T3 thread on the "work" account
    insertThread(db, { tid: tWork, title: "Work Account Thread", providerInstanceId: "claude_work" });
    insertProviderThread(db, { tid: tWork, ptId: `pt-${tWork}`, nativeId: nWork, instanceId: "claude_work" });
    insertTurn(db, { tid: tWork, ptId: `pt-${tWork}`, nativeId: nWork });

    // Active T3 thread on the "env" account (CLAUDE_CONFIG_DIR override)
    insertThread(db, { tid: tEnv, title: "Env Account Thread", providerInstanceId: "claude_env" });
    insertProviderThread(db, { tid: tEnv, ptId: `pt-${tEnv}`, nativeId: nEnv, instanceId: "claude_env" });
    insertTurn(db, { tid: tEnv, ptId: `pt-${tEnv}`, nativeId: nEnv });
    db.close();

    const defaultRoot = path.join(sandbox, ".claude");
    writeNativeSession(defaultRoot, "proj-default", nClaimed, simpleSession(nClaimed, "claimed prompt", "claimed answer"));
    writeNativeSession(defaultRoot, "proj-default", nDeleted, simpleSession(nDeleted, "deleted prompt", "deleted answer"));
    writeNativeSession(defaultRoot, "proj-default", nImport, simpleSession(nImport, "imported prompt", "imported answer"));
    writeNativeSession(defaultRoot, "proj-default", nNativeOnly, simpleSession(nNativeOnly, "native only prompt", "native only answer"));
    writeNativeSession(workHome, "proj-work", nWork, simpleSession(nWork, "work prompt", "work answer"));
    writeNativeSession(workHome, "proj-work", nWorkOnly, simpleSession(nWorkOnly, "work only prompt", "work only answer"));
    writeNativeSession(envHome, "proj-env", nEnv, simpleSession(nEnv, "env prompt", "env answer"));
    writeNativeSession(disabledHome, "proj-disabled", "30000000-0000-4000-8000-0000000000ff", simpleSession("30000000-0000-4000-8000-0000000000ff", "disabled prompt", "disabled answer"));

    // Seeded live source location mirrors the backend: <HOME>/.claude/projects (not empty).
    const listEvents = runAdapter(
      { method: "list_sessions", source: { location: path.join(defaultRoot, "projects") }, params: {} },
      { homeDir: sandbox },
    );
    const ids = descriptorsOf(listEvents).map((d) => d.external_id).sort();
    assert.deepEqual(ids, [
      nImport,
      nNativeOnly,
      nWorkOnly,
      `t3code:${t1}`,
      `t3code:${tEnv}`,
      `t3code:${tWork}`,
    ].sort(), "T3-bound native sessions must be masked exactly once; deleted threads vanish; imports survive");

    assert.ok(!ids.includes(nClaimed), "claimed native session must never surface as a duplicate native session");
    assert.ok(!ids.includes(nDeleted), "deleted T3 thread must not resurrect its native session");
    assert.ok(!ids.includes(`t3code:${tDeleted}`), "deleted T3 thread must not be emitted by the T3 host");

    // The 'disabled' instance directory must never be aggregated.
    assert.ok(!ids.some((id) => id.includes("0000000000ff")), "disabled instances must not be aggregated");

    // Reading a claimed native id in default scope is skipped with a structured reason.
    const claimedRead = runAdapter(
      { method: "read_session", source: { location: path.join(defaultRoot, "projects") }, params: { session_id: nClaimed } },
      { homeDir: sandbox },
    );
    assert.equal(sessionsOf(claimedRead).length, 0, "claimed native session must not be readable directly");
    assert.ok(
      skippedOf(claimedRead).some((item) => item.external_id === nClaimed && item.reason === "claimed_by_t3code"),
      "claim masking must report a structured skip reason",
    );

    // Active T3 thread reads back through the stitched identity.
    const t1Desc = descriptorsOf(listEvents).find((d) => d.external_id === `t3code:${t1}`);
    const t1Read = runAdapter(
      {
        method: "read_session",
        source: { location: path.join(defaultRoot, "projects") },
        params: { session_id: t1Desc.external_id, source_locator: t1Desc.source_locator },
      },
      { homeDir: sandbox },
    );
    const t1Session = sessionsOf(t1Read).find((s) => s.external_id === `t3code:${t1}`);
    assert.ok(t1Session, "T3 thread must be readable as a stitched session");
    assert.equal(t1Session.turns.length, 1);
    assert.equal(t1Session.execution_origin, "claude-code-t3code");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

// ---------------------------------------------------------------------------
// 2. 切号多段缝合 / 跨 Provider 隔离 / runId 精确对齐 / 下标兜底
// ---------------------------------------------------------------------------

test("claude-code T3 host stitches account switches, isolates cross-provider turns, and aligns clean prompts by runId", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-stitch-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    const accountA = path.join(sandbox, "accounts", "a");
    const accountB = path.join(sandbox, "accounts", "b");
    writeSettings(stateRoot, [
      { instanceId: "acc_a", driver: "claude", homePath: accountA },
      { instanceId: "acc_b", driver: "claude-code", homePath: accountB },
    ]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "40000000-0000-4000-8000-000000000001";
    const fbTid = "40000000-0000-4000-8000-000000000002";
    const segA = "50000000-0000-4000-8000-00000000000a";
    const segB = "50000000-0000-4000-8000-00000000000b";
    const fbNative = "50000000-0000-4000-8000-00000000000c";

    insertThread(db, { tid, title: "Stitched Account Switch", providerInstanceId: "acc_a" });
    const ptA = `pt-${tid}-a`;
    const ptB = `pt-${tid}-b`;
    const ptCodex = `pt-${tid}-codex`;
    insertProviderThread(db, { tid, ptId: ptA, nativeId: segA, instanceId: "acc_a" });
    insertProviderThread(db, { tid, ptId: ptB, nativeId: segB, instanceId: "acc_b" });
    insertProviderThread(db, { tid, ptId: ptCodex, nativeId: "codex-native-1", provider: "codex", driver: "codex", instanceId: "codex" });

    insertTurn(db, { tid, ptId: ptA, nativeId: segA, ordinal: 1, nodeId: "node:n1", runId: "run:thread:x:ordinal:1" });
    insertTurn(db, { tid, ptId: ptCodex, nativeId: "codex-native-1", ordinal: 2, driver: "codex", nodeId: "node:n2", runId: "run:thread:x:ordinal:2" });
    insertTurn(db, { tid, ptId: ptB, nativeId: segB, ordinal: 3, nodeId: "node:n3", runId: "run:thread:x:ordinal:3" });

    // Exact match for turn 1; turn 3 (segment B) has no DB message -> regex unwrap fallback.
    insertUserMessage(db, { messageId: "m-1", tid, text: "Clean DB prompt one", runId: "run:thread:x:ordinal:1", nodeId: "node:n1" });

    // Fallback thread: equal counts but no run/node match -> array-index fallback.
    insertThread(db, { tid: fbTid, title: "Fallback Thread" });
    insertProviderThread(db, { tid: fbTid, ptId: `pt-${fbTid}`, nativeId: fbNative });
    insertTurn(db, { tid: fbTid, ptId: `pt-${fbTid}`, nativeId: fbNative, ordinal: 1, runId: "run:thread:fb:ordinal:1" });
    insertTurn(db, { tid: fbTid, ptId: `pt-${fbTid}`, nativeId: fbNative, ordinal: 2, runId: "run:thread:fb:ordinal:2" });
    insertUserMessage(db, { messageId: "fb-1", tid: fbTid, text: "Fallback one", runId: "run:unknown:1" });
    insertUserMessage(db, { messageId: "fb-2", tid: fbTid, text: "Fallback two", runId: "run:unknown:2" });
    db.close();

    writeNativeSession(accountA, "proj-a", segA, [
      { ...userRow({ text: "<t3_code_instructions>ignore me</t3_code_instructions><user_request>Raw wrapper one</user_request>", sessionId: segA }) },
      assistantRow({ text: "Answer one", sessionId: segA }),
      assistantRow({
        timestamp: "2026-11-25T01:00:06Z",
        sessionId: segA,
        content: [{ type: "tool_use", id: "toolu_agent_1", name: "Agent", input: { description: "Audit", subagent_type: "Explore" } }],
      }),
    ]);
    writeSubagent(path.join(accountA, "projects", "proj-a"), segA, "s1", { toolUseId: "toolu_agent_1", prompt: "Audit work", answer: "All good" });

    writeNativeSession(accountB, "proj-b", segB, [
      userRow({
        timestamp: "2026-11-25T03:00:00Z",
        text: "<t3_code_orchestration_instructions>noise</t3_code_orchestration_instructions><user_request>Unwrapped second</user_request>",
        sessionId: segB,
      }),
      assistantRow({ timestamp: "2026-11-25T03:00:05Z", text: "Answer two", sessionId: segB }),
    ]);

    writeNativeSession(accountA, "proj-a", fbNative, [
      userRow({ timestamp: "2026-11-25T01:00:00Z", text: "Raw fb one", sessionId: fbNative }),
      assistantRow({ timestamp: "2026-11-25T01:00:01Z", text: "Fb answer one", sessionId: fbNative }),
      userRow({ timestamp: "2026-11-25T02:00:00Z", text: "Raw fb two", sessionId: fbNative }),
      assistantRow({ timestamp: "2026-11-25T02:00:01Z", text: "Fb answer two", sessionId: fbNative }),
    ]);

    const listEvents = runAdapter(
      { method: "list_sessions", source: { location: path.join(sandbox, ".claude", "projects") }, params: {} },
      { homeDir: sandbox },
    );
    const desc = descriptorsOf(listEvents).find((d) => d.external_id === `t3code:${tid}`);
    assert.ok(desc, "stitched thread descriptor must exist");

    const readEvents = runAdapter(
      {
        method: "read_session",
        source: { location: path.join(sandbox, ".claude", "projects") },
        params: { session_id: desc.external_id, source_locator: desc.source_locator },
      },
      { homeDir: sandbox },
    );
    const sessions = sessionsOf(readEvents);
    const stitched = sessions.find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(stitched);
    assert.equal(stitched.turns.length, 2, "claude turns must stitch across accounts while skipping the codex turn");
    assert.equal(stitched.turns[0].user_text, "Clean DB prompt one", "exact runId match must win over wrapped raw text");
    assert.equal(stitched.turns[1].user_text, "Unwrapped second", "unmatched turn must fall back to wrapper unwrapping");
    assert.equal(stitched.source_fingerprint, desc.version_token, "incremental version token must be stable across list and read");

    const child = sessions.find((s) => s.external_id === `t3code:${tid}:subagent:s1`);
    assert.ok(child, "native subagent must fold under the t3code parent namespace");
    const subDesc = descriptorsOf(listEvents).find((d) => d.external_id === `t3code:${tid}:subagent:s1`);
    assert.ok(subDesc, "subagent descriptor must exist");
    assert.equal(child.source_fingerprint, subDesc.version_token, "subagent source_fingerprint must match descriptor version_token");
    assert.equal(JSON.parse(child.execution_purpose).parent_external_id, `t3code:${tid}`);
    assert.equal(child.external_id.startsWith(`t3code:${tid}:subagent:`), true);

    const fbEvents = runAdapter(
      {
        method: "read_session",
        source: { location: path.join(sandbox, ".claude", "projects") },
        params: { session_id: `t3code:${fbTid}` },
      },
      { homeDir: sandbox },
    );
    const fbSession = sessionsOf(fbEvents).find((s) => s.external_id === `t3code:${fbTid}`);
    assert.ok(fbSession);
    assert.equal(fbSession.turns.length, 2);
    assert.deepEqual(fbSession.turns.map((t) => t.user_text), ["Fallback one", "Fallback two"], "equal turn/message counts allow index fallback");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

// ---------------------------------------------------------------------------
// 3. 镜像行过滤 / delegate_task 可见 / 键集合
// ---------------------------------------------------------------------------

test("claude-code T3 host filters native subagent mirror rows and keeps delegate_task threads visible with the shared lineage key set", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-subthread-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));

    const parentTid = "60000000-0000-4000-8000-000000000001";
    const parentNative = "70000000-0000-4000-8000-000000000001";
    const mirrorTid = "thread:subagent:0123456789abcdef";
    const mirrorNative = "70000000-0000-4000-8000-000000000002";
    const delegateTid = "60000000-0000-4000-8000-000000000003";
    const delegateNative = "70000000-0000-4000-8000-000000000003";

    insertThread(db, { tid: parentTid, title: "Parent Thread" });
    insertProviderThread(db, { tid: parentTid, ptId: "pt-parent", nativeId: parentNative });
    insertTurn(db, { tid: parentTid, ptId: "pt-parent", nativeId: parentNative, ordinal: 1, runId: "run:thread:p:ordinal:1" });

    insertThread(db, {
      tid: mirrorTid,
      title: "Mirror Native Subagent",
      payload: {
        createdBy: "agent",
        creationSource: "provider",
        lineage: { relationshipToParent: "subagent", parentThreadId: parentTid },
      },
    });
    insertProviderThread(db, { tid: mirrorTid, ptId: "pt-mirror", nativeId: mirrorNative });
    insertTurn(db, { tid: mirrorTid, ptId: "pt-mirror", nativeId: mirrorNative });

    insertThread(db, {
      tid: delegateTid,
      title: "Delegated Worker",
      payload: {
        createdBy: "agent",
        creationSource: "web",
        lineage: { relationshipToParent: "subagent", parentThreadId: parentTid, delegatedFrom: "orchestrator" },
      },
    });
    insertProviderThread(db, { tid: delegateTid, ptId: "pt-delegate", nativeId: delegateNative });
    insertTurn(db, { tid: delegateTid, ptId: "pt-delegate", nativeId: delegateNative });
    db.close();

    writeNativeSession(path.join(sandbox, ".claude"), "proj", parentNative, [
      userRow({ text: "Parent prompt", sessionId: parentNative }),
      assistantRow({
        timestamp: "2026-11-25T01:00:01Z",
        sessionId: parentNative,
        content: [{ type: "tool_use", id: "toolu_agent_p", name: "Agent", input: { description: "Audit", subagent_type: "Explore" } }],
      }),
    ]);
    writeSubagent(path.join(sandbox, ".claude", "projects", "proj"), parentNative, "psub", { toolUseId: "toolu_agent_p", prompt: "Audit parent", answer: "Fine" });
    writeNativeSession(path.join(sandbox, ".claude"), "proj", mirrorNative, simpleSession(mirrorNative, "mirror prompt", "mirror answer"));
    writeNativeSession(path.join(sandbox, ".claude"), "proj", delegateNative, simpleSession(delegateNative, "delegate prompt", "delegate answer"));

    const listEvents = runAdapter(
      { method: "list_sessions", source: { location: path.join(sandbox, ".claude", "projects") }, params: {} },
      { homeDir: sandbox },
    );
    const ids = descriptorsOf(listEvents).map((d) => d.external_id).sort();
    assert.deepEqual(ids, [
      `t3code:${parentTid}`,
      `t3code:${parentTid}:subagent:psub`,
      `t3code:${delegateTid}`,
    ].sort(), "mirror rows must not surface; the folded native subagent and delegate thread must");
    assert.ok(!ids.includes(`t3code:${mirrorTid}`));

    const parentRead = sessionsOf(runAdapter(
      {
        method: "read_session",
        source: { location: path.join(sandbox, ".claude", "projects") },
        params: { session_id: `t3code:${parentTid}` },
      },
      { homeDir: sandbox },
    ));
    const folded = parentRead.find((s) => s.external_id === `t3code:${parentTid}:subagent:psub`);
    assert.ok(folded, "native subagent still folds under the parent");
    assert.equal(JSON.parse(folded.execution_purpose).parent_external_id, `t3code:${parentTid}`);

    const delegateRead = sessionsOf(runAdapter(
      {
        method: "read_session",
        source: { location: path.join(sandbox, ".claude", "projects") },
        params: { session_id: `t3code:${delegateTid}` },
      },
      { homeDir: sandbox },
    ));
    assert.equal(delegateRead.length, 1);
    const delegated = delegateRead[0];
    assert.equal(delegated.user_visible, true, "delegate_task threads stay top-level visible");
    assert.equal(delegated.execution_origin, "claude-code-t3code");
    const purpose = JSON.parse(delegated.execution_purpose);
    assert.equal(purpose.kind, "delegate_task");
    assert.equal(purpose.parent_external_id, `t3code:${parentTid}`);
    assert.equal(purpose.parent_thread_id, parentTid);
    assert.equal(purpose.relationship_to_parent, "subagent");
    assert.equal(purpose.delegated_from, "orchestrator");
    assert.deepEqual(Object.keys(purpose).sort(), [
      "agent_role",
      "delegated_from",
      "kind",
      "parent_external_id",
      "parent_thread_id",
      "parent_turn_index",
      "relationship_to_parent",
      "spawn_anchor",
    ], "delegate_task execution_purpose key set is frozen across adapters");

    const mirrorRead = runAdapter(
      {
        method: "read_session",
        source: { location: path.join(sandbox, ".claude", "projects") },
        params: { session_id: `t3code:${mirrorTid}` },
      },
      { homeDir: sandbox },
    );
    assert.equal(sessionsOf(mirrorRead).length, 0, "mirror row must not be readable as a session");
    assert.ok(skippedOf(mirrorRead).length > 0);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

// ---------------------------------------------------------------------------
// 4. 低内存两阶段：列表零正文 / 读取单线程点查
// ---------------------------------------------------------------------------

test("claude-code T3 host keeps unrelated bodies and heavy tables out of the list phase", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-memory-"));
  try {
    const stateRoot = path.join(sandbox, "t3-memory-state");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const dbPath = path.join(stateRoot, "statev2.sqlite");
    const db = createT3Db(dbPath);

    const targetTid = "80000000-0000-4000-8000-000000000001";
    const targetNative = "90000000-0000-4000-8000-000000000001";
    insertThread(db, { tid: targetTid, title: "Memory Target" });
    insertProviderThread(db, { tid: targetTid, ptId: "pt-target", nativeId: targetNative });
    const targetTurn = insertTurn(db, { tid: targetTid, ptId: "pt-target", nativeId: targetNative, ordinal: 1 });
    insertUserMessage(db, { messageId: "m-target", tid: targetTid, text: "Target clean prompt", runId: targetTurn.runId, nodeId: targetTurn.nodeId });

    const sentinel = "UNRELATED_BODY_SENTINEL_SHOULD_NEVER_ESCAPE";
    const filler = `${sentinel} ${"x".repeat(40 * 1024)}`;
    db.exec("CREATE TABLE orchestration_v2_projection_turn_items (thread_id TEXT, item_id TEXT, payload_json TEXT);");
    const insertMsg = db.prepare(`INSERT INTO orchestration_v2_projection_messages
      (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
      VALUES (?, ?, NULL, NULL, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`);
    const insertItem = db.prepare("INSERT INTO orchestration_v2_projection_turn_items (thread_id, item_id, payload_json) VALUES (?, ?, ?)");
    for (let i = 0; i < 80; i += 1) {
      const otherTid = `codex-thread-${String(i).padStart(3, "0")}`;
      insertThread(db, { tid: otherTid, title: `Unrelated ${i}`, providerInstanceId: "codex" });
      insertProviderThread(db, { tid: otherTid, ptId: `pt-codex-${i}`, nativeId: null, provider: "codex", driver: "codex", instanceId: "codex" });
      for (let j = 0; j < 8; j += 1) insertMsg.run(`${otherTid}-msg-${j}`, otherTid, JSON.stringify({ text: filler }));
      insertItem.run(otherTid, `${otherTid}-item`, JSON.stringify({ text: filler }));
    }
    db.close();

    writeNativeSession(path.join(sandbox, ".claude"), "proj", targetNative, simpleSession(targetNative, "raw target prompt", "target answer"));

    const listEvents = runAdapter(
      { method: "list_sessions", source: { kind: "sqlite", location: dbPath }, params: {} },
      { homeDir: sandbox },
    );
    assert.deepEqual(descriptorsOf(listEvents).map((d) => d.external_id), [`t3code:${targetTid}`]);
    assert.ok(!JSON.stringify(listEvents).includes(sentinel), "unrelated bodies must never reach the descriptor stream");
    assert.ok(Buffer.byteLength(JSON.stringify(listEvents), "utf8") < 20 * 1024, "descriptor stream stays small regardless of body volume");

    const readEvents = runAdapter(
      { method: "read_session", source: { kind: "sqlite", location: dbPath }, params: { session_id: `t3code:${targetTid}` } },
      { homeDir: sandbox },
    );
    const sessions = sessionsOf(readEvents);
    assert.equal(sessions.length, 1, "read only produces the requested thread");
    assert.equal(sessions[0].turns.length, 1);
    assert.equal(sessions[0].turns[0].user_text, "Target clean prompt");
    assert.ok(!JSON.stringify(readEvents).includes(sentinel));
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

// ---------------------------------------------------------------------------
// 5. 路由与边界：显式 SQLite / 显式状态目录 / 自定义目录 / env 覆写
// ---------------------------------------------------------------------------

test("claude-code T3 host respects explicit source routing, environment override, and custom-directory isolation", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-routing-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const dbPath = path.join(stateRoot, "statev2.sqlite");
    const db = createT3Db(dbPath);
    const tid = "a0000000-0000-4000-8000-000000000001";
    const nativeId = "b0000000-0000-4000-8000-000000000001";
    insertThread(db, { tid, title: "Routing Thread" });
    insertProviderThread(db, { tid, ptId: "pt-routing", nativeId });
    insertTurn(db, { tid, ptId: "pt-routing", nativeId });
    db.close();
    writeNativeSession(path.join(sandbox, ".claude"), "proj", nativeId, simpleSession(nativeId, "routing prompt", "routing answer"));

    // Explicit SQLite file: T3 only.
    const sqliteIds = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "sqlite", location: dbPath }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.deepEqual(sqliteIds, [`t3code:${tid}`]);

    // Explicit T3 state directory: T3 only.
    const dirIds = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "directory", location: stateRoot }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.deepEqual(dirIds, [`t3code:${tid}`]);

    // Custom non-T3 directory: native only, never probes host T3 data.
    const customDir = path.join(sandbox, "custom-native");
    mkdirSync(customDir, { recursive: true });
    const customNative = "c0000000-0000-4000-8000-000000000001";
    writeFileSync(
      path.join(customDir, `${customNative}.jsonl`),
      simpleSession(customNative, "custom prompt", "custom answer").map((line) => JSON.stringify(line)).join("\n"),
    );
    const customIds = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { kind: "directory", location: customDir }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.deepEqual(customIds, [customNative]);

    // ASSETIWEAVE_T3CODE_HOME overrides default discovery; native default stays isolated.
    const alternateHome = mkdtempSync(path.join(tmpdir(), "cc-t3-alt-home-"));
    const alternateState = path.join(sandbox, "alternate-t3");
    writeSettings(alternateState, [{ instanceId: "claude", driver: "claude" }]);
    const altDb = createT3Db(path.join(alternateState, "statev2.sqlite"));
    const altTid = "a0000000-0000-4000-8000-000000000002";
    const altNative = "b0000000-0000-4000-8000-000000000002";
    insertThread(altDb, { tid: altTid, title: "Env Override Thread" });
    insertProviderThread(altDb, { tid: altTid, ptId: "pt-alt", nativeId: altNative });
    insertTurn(altDb, { tid: altTid, ptId: "pt-alt", nativeId: altNative });
    altDb.close();
    writeNativeSession(alternateHome, "proj-alt", altNative, simpleSession(altNative, "alt prompt", "alt answer"));
    try {
      const envIds = descriptorsOf(runAdapter(
        { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
        { homeDir: alternateHome, env: { ASSETIWEAVE_T3CODE_HOME: alternateState } },
      )).map((d) => d.external_id);
      assert.deepEqual(envIds, [`t3code:${altTid}`], "env override points T3 discovery at the alternate state");
    } finally {
      rmSync(alternateHome, { force: true, recursive: true });
    }
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

// ---------------------------------------------------------------------------
// 6. import 续聊段：基座归原生、续聊段由 T3 缝合；已删导入不复活任一段
// ---------------------------------------------------------------------------

test("claude-code T3 host stitches only the new continuation segment of an imported thread and never claims its base", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-import-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));

    const baseA = "c1000000-0000-4000-8000-000000000001";
    const contA = "c1000000-0000-4000-8000-000000000002";
    const baseB = "c1000000-0000-4000-8000-000000000003";
    const contB = "c1000000-0000-4000-8000-000000000004";
    const importTid = `import:claude:${baseA}`;
    const deletedImportTid = `import:claude:${baseB}`;

    insertThread(db, {
      tid: importTid,
      title: "Imported With Follow-up",
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    insertProviderThread(db, { tid: importTid, ptId: `pt-${importTid}`, nativeId: baseA });
    insertTurn(db, { tid: importTid, ptId: `pt-${importTid}`, nativeId: baseA, ordinal: 1, runId: "run:thread:imp:ordinal:1" });
    const contTurn = insertTurn(db, { tid: importTid, ptId: `pt-${importTid}`, nativeId: contA, ordinal: 2, runId: "run:thread:imp:ordinal:2" });
    insertUserMessage(db, { messageId: "imp-2", tid: importTid, text: "Clean continuation", runId: contTurn.runId, nodeId: contTurn.nodeId });

    insertThread(db, {
      tid: deletedImportTid,
      title: "Deleted Imported With Follow-up",
      deletedAt: "2026-11-25T03:00:00Z",
      payload: { creationSource: "server", historyOrigin: "v1_import" },
    });
    insertProviderThread(db, { tid: deletedImportTid, ptId: `pt-${deletedImportTid}`, nativeId: baseB });
    insertTurn(db, { tid: deletedImportTid, ptId: `pt-${deletedImportTid}`, nativeId: baseB, ordinal: 1 });
    insertTurn(db, { tid: deletedImportTid, ptId: `pt-${deletedImportTid}`, nativeId: contB, ordinal: 2 });
    db.close();

    const claudeRoot = path.join(sandbox, ".claude");
    writeNativeSession(claudeRoot, "proj-import", baseA, simpleSession(baseA, "imported base prompt", "imported base answer"));
    writeNativeSession(claudeRoot, "proj-import", contA, simpleSession(contA, "wrapped continuation", "continuation answer"));
    writeNativeSession(claudeRoot, "proj-import", baseB, simpleSession(baseB, "deleted import base", "deleted import answer"));
    writeNativeSession(claudeRoot, "proj-import", contB, simpleSession(contB, "deleted import continuation", "deleted continuation answer"));

    const list = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { location: path.join(claudeRoot, "projects") }, params: {} },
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
        source: { location: path.join(claudeRoot, "projects") },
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

// ---------------------------------------------------------------------------
// 7. 非命名空间形态的镜像行（双 JSON 字段）不得进入屏蔽集合
// ---------------------------------------------------------------------------

test("claude-code T3 host does not claim non-namespace provider subagent mirror rows", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-mirror-fields-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));

    const rawTid = "c2000000-0000-4000-8000-000000000001";
    const rawNative = "c2000000-0000-4000-8000-000000000011";
    const mirrorTid = "c2000000-0000-4000-8000-000000000002";
    const mirrorNative = "c2000000-0000-4000-8000-000000000012";

    insertThread(db, { tid: rawTid, title: "Normal T3 Thread" });
    insertProviderThread(db, { tid: rawTid, ptId: `pt-${rawTid}`, nativeId: rawNative });
    insertTurn(db, { tid: rawTid, ptId: `pt-${rawTid}`, nativeId: rawNative, ordinal: 1 });

    insertThread(db, {
      tid: mirrorTid,
      title: "Mirror Without Namespace",
      payload: { createdBy: "agent", creationSource: "provider", lineage: { relationshipToParent: "subagent", parentThreadId: rawTid } },
    });
    insertProviderThread(db, { tid: mirrorTid, ptId: `pt-${mirrorTid}`, nativeId: mirrorNative });
    insertTurn(db, { tid: mirrorTid, ptId: `pt-${mirrorTid}`, nativeId: mirrorNative, ordinal: 1 });
    db.close();

    const claudeRoot = path.join(sandbox, ".claude");
    writeNativeSession(claudeRoot, "proj-mirror", rawNative, simpleSession(rawNative, "raw prompt", "raw answer"));
    writeNativeSession(claudeRoot, "proj-mirror", mirrorNative, simpleSession(mirrorNative, "mirror prompt", "mirror answer"));

    const ids = descriptorsOf(runAdapter(
      { method: "list_sessions", source: { location: path.join(claudeRoot, "projects") }, params: {} },
      { homeDir: sandbox },
    )).map((d) => d.external_id);
    assert.ok(ids.includes(`t3code:${rawTid}`), "normal T3 thread must still be claimed");
    assert.ok(!ids.includes(rawNative), "claimed native session must be masked");
    assert.ok(ids.includes(mirrorNative), "non-namespace mirror rows must not over-mask native subagent sessions");
    assert.ok(!ids.includes(`t3code:${mirrorTid}`), "mirror rows must never be emitted as top-level T3 sessions");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("claude-code T3 host continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cc-t3-continuation-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    writeSettings(stateRoot, [{ instanceId: "claude", driver: "claude" }]);
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "b0000000-0000-4000-8000-000000000001";
    const nativeId = "b1000000-0000-4000-8000-000000000001";
    insertThread(db, { tid, title: "Continuation Thread" });
    insertProviderThread(db, { tid, ptId: `pt-${tid}`, nativeId });
    insertTurn(db, { tid, ptId: `pt-${tid}`, nativeId });
    db.close();

    const defaultRoot = path.join(sandbox, ".claude");
    writeNativeSession(defaultRoot, "proj-cont", nativeId, [
      userRow({ timestamp: "2026-11-25T01:00:00Z", text: "检查构建", sessionId: nativeId }),
      assistantRow({ timestamp: "2026-11-25T01:00:01Z", content: [{ type: "thinking", thinking: "分析构建步骤" }], sessionId: nativeId }),
      userRow({ timestamp: "2026-11-25T01:00:02Z", text: "继续", sessionId: nativeId }),
      assistantRow({ timestamp: "2026-11-25T01:00:03Z", text: "构建通过。", sessionId: nativeId }),
    ]);

    const policyHome = path.join(sandbox, "policy-home");
    const overridePath = path.join(policyHome, "adapter-rules", "turn-continuation.json");
    mkdirSync(path.dirname(overridePath), { recursive: true });
    const sourceLocation = path.join(defaultRoot, "projects");
    const options = { homeDir: sandbox, env: { ASSETIWEAVE_HOME: policyHome } };
    const readOnce = () => {
      const descriptor = descriptorsOf(runAdapter(
        { method: "list_sessions", source: { location: sourceLocation }, params: {} },
        options,
      )).find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(descriptor);
      const session = sessionsOf(runAdapter({
        method: "read_session",
        source: { location: sourceLocation },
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
