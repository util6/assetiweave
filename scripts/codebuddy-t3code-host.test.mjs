import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/codebuddy/adapter.mjs");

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
    VALUES (?, 'proj-1', ?, 'acpRegistry', ?, ?, ?, ?, ?, ?, ?)`).run(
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

function insertAcpProviderThread(db, {
  threadId,
  instanceId,
  nativeId,
  providerThreadId = `provider-thread:provider:acpRegistry:provider-instance:${instanceId}:native-thread:${nativeId}`,
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, 'acpRegistry', '2026-11-25T02:00:00Z', ?, 'acpRegistry', ?)`).run(
    providerThreadId,
    threadId,
    JSON.stringify({
      id: providerThreadId,
      driver: "acpRegistry",
      providerInstanceId: instanceId,
      nativeThreadRef: { nativeId },
    }),
    instanceId,
  );
  return providerThreadId;
}

function insertAcpTurn(db, {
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
  const providerTurnId = `provider-turn:provider:acpRegistry:native-turn:provider-instance:${instanceId}:${nativeId}:turn:${turnNumber}`;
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
      nativeTurnRef: { driver: "acpRegistry", nativeId: `provider-instance:${instanceId}:${nativeId}:turn:${turnNumber}` },
      nodeId: resolvedNode,
      runId: `run:thread:${threadId}:ordinal:${ordinal}`,
    }),
  );
  return resolvedNode;
}

function insertUserMessage(db, { messageId, threadId, ordinal, nodeId, text, role = "user", runId = null }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?)`).run(
    messageId,
    threadId,
    runId ?? `run:thread:${threadId}:ordinal:${ordinal}`,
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
        driver: "acpRegistry",
        displayName: inst.displayName,
        enabled: true,
        config: {
          commandPath: inst.commandPath,
          commandArgs: [path.join(stateRoot, "providers", "cockpit", inst.driverKey, inst.instanceId, "launch.cjs")],
          source: "local",
        },
      }])),
    }),
  );
}

function writeInstance(stateRoot, { driverKey, instanceId, platform, commandPath = "/Applications/WorkBuddy.app/Contents/MacOS/Electron" }) {
  const instanceDir = path.join(stateRoot, "providers", "cockpit", driverKey, instanceId);
  const profileDir = path.join(instanceDir, "profile");
  mkdirSync(profileDir, { recursive: true });
  writeFileSync(
    path.join(instanceDir, "binding-meta.json"),
    JSON.stringify({ platform, instanceId, displayName: platform }),
  );
  writeFileSync(
    path.join(instanceDir, "launch.cjs"),
    [
      "process.env.WORKBUDDY_CONFIG_DIR = require('node:path').join(__dirname, 'profile');",
      "process.env.CODEBUDDY_CONFIG_DIR = require('node:path').join(__dirname, 'profile');",
      `// commandPath: ${commandPath}`,
    ].join("\n"),
  );
  return { instanceDir, profileDir };
}

function writeSession(profileDir, projectSlug, sessionId, lines) {
  const projectDir = path.join(profileDir, "projects", projectSlug);
  mkdirSync(projectDir, { recursive: true });
  const filePath = path.join(projectDir, `${sessionId}.jsonl`);
  writeFileSync(filePath, lines.map((line) => JSON.stringify(line)).join("\n"));
  return filePath;
}

function userLine({ id, timestamp, text, cwd = "/project", sessionId = null }) {
  return {
    id,
    ...(sessionId ? { sessionId } : {}),
    timestamp,
    type: "message",
    role: "user",
    content: [{ type: "input_text", text }],
    cwd,
  };
}

function assistantLine({ id, timestamp, text, cwd = "/project", usage = null, model = null }) {
  return {
    id,
    timestamp,
    type: "message",
    role: "assistant",
    content: [{ type: "output_text", text }],
    cwd,
    ...(usage || model ? { providerData: { ...(model ? { model } : {}), ...(usage ? { rawUsage: usage } : {}) } } : {}),
  };
}

function writeTraceNoise(profileDir, sessionId) {
  const traceDir = path.join(profileDir, "traces", "4242");
  mkdirSync(traceDir, { recursive: true });
  writeFileSync(
    path.join(traceDir, `trace_${sessionId}.jsonl`),
    [
      userLine({ id: "trace-u", timestamp: 1791000000000, text: "trace noise should never surface" }),
      assistantLine({ id: "trace-a", timestamp: 1791000001000, text: "trace noise" }),
    ].map((line) => JSON.stringify(line)).join("\n"),
  );
}

test("codebuddy T3 host aggregates multi-account profiles, attributes flavor, excludes trace noise, and keeps delete vs archive boundaries", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-aggregate-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });

    const wb = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    const cb = writeInstance(stateRoot, {
      driverKey: "codebuddy",
      instanceId: "codebuddy_secondary",
      platform: "codebuddy",
      commandPath: "/Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy",
    });
    writeSettings(stateRoot, [
      { instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" },
      { instanceId: "codebuddy_secondary", driverKey: "codebuddy", platform: "codebuddy", displayName: "CodeBuddy" },
    ]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repoA = path.join(sandbox, "repos", "wb-app");
    const repoB = path.join(sandbox, "repos", "cb-app");
    mkdirSync(repoA, { recursive: true });
    mkdirSync(repoB, { recursive: true });

    const activeTid = "11111111-aaaa-4aaa-8aaa-111111111111";
    const archivedTid = "22222222-bbbb-4bbb-8bbb-222222222222";
    const deletedTid = "33333333-cccc-4ccc-8ccc-333333333333";
    const codebuddyTid = "44444444-dddd-4ddd-8ddd-444444444444";

    const activeNative = "a1a1a1a1-1111-4111-8111-111111111111";
    const archivedNative = "a2a2a2a2-2222-4222-8222-222222222222";
    const deletedNative = "a3a3a3a3-3333-4333-8333-333333333333";
    const codebuddyNative = "c4c4c4c4-4444-4444-8444-444444444444";

    insertThread(db, { threadId: activeTid, title: "Active WorkBuddy Thread", providerInstanceId: "workbuddy", worktreePath: repoA });
    insertThread(db, {
      threadId: archivedTid,
      title: "Archived WorkBuddy Thread",
      providerInstanceId: "workbuddy",
      worktreePath: repoA,
      archivedAt: "2026-11-25T02:30:00Z",
    });
    insertThread(db, { threadId: deletedTid, title: "Deleted WorkBuddy Thread", providerInstanceId: "workbuddy", worktreePath: repoA, deletedAt: "2026-11-25T03:00:00Z" });
    insertThread(db, { threadId: codebuddyTid, title: "CodeBuddy Account Thread", providerInstanceId: "codebuddy_secondary", worktreePath: repoB });

    for (const [threadId, nativeId, instanceId, ordinal] of [
      [activeTid, activeNative, "workbuddy", 1],
      [archivedTid, archivedNative, "workbuddy", 1],
      [deletedTid, deletedNative, "workbuddy", 1],
      [codebuddyTid, codebuddyNative, "codebuddy_secondary", 1],
    ]) {
      const ptId = insertAcpProviderThread(db, { threadId, instanceId, nativeId });
      const nodeId = insertAcpTurn(db, { threadId, providerThreadId: ptId, nativeId, instanceId, ordinal });
      insertUserMessage(db, { messageId: `msg-${threadId}`, threadId, ordinal: 1, nodeId, text: `Clean prompt for ${threadId}` });
    }
    db.close();

    for (const [nativeId, text] of [
      [activeNative, "wrapped active"],
      [archivedNative, "wrapped archived"],
      [deletedNative, "wrapped deleted"],
    ]) {
      writeSession(wb.profileDir, "wb-project", nativeId, [
        userLine({ id: `${nativeId}-u`, timestamp: 1791000000000, text, cwd: repoA }),
        assistantLine({ id: `${nativeId}-a`, timestamp: 1791000001000, text: "ok", cwd: repoA }),
      ]);
    }
    writeSession(cb.profileDir, "cb-project", codebuddyNative, [
      userLine({ id: "cb-u", timestamp: 1791000000000, text: "wrapped codebuddy", cwd: repoB }),
      assistantLine({ id: "cb-a", timestamp: 1791000001000, text: "ok", cwd: repoB }),
    ]);
    writeTraceNoise(wb.profileDir, "ffffffff-9999-4999-8999-999999999999");

    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, { homeDir: sandbox });
    const descriptors = descriptorsOf(listEvents);
    const ids = descriptors.map((d) => d.external_id).sort();
    assert.deepEqual(ids, [`t3code:${activeTid}`, `t3code:${archivedTid}`, `t3code:${codebuddyTid}`].sort());

    const activeDesc = descriptors.find((d) => d.external_id === `t3code:${activeTid}`);
    assert.equal(activeDesc.title, "Active WorkBuddy Thread");
    assert.ok(activeDesc.version_token);
    assert.ok(activeDesc.source_locator.startsWith("t3code://"));

    const activeRead = runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: activeDesc.external_id, source_locator: activeDesc.source_locator },
    }, { homeDir: sandbox });
    const active = sessionsOf(activeRead).find((s) => s.external_id === `t3code:${activeTid}`);
    assert.ok(active);
    assert.equal(active.execution_origin, "workbuddy-t3code");
    assert.equal(active.project_path, repoA);
    assert.equal(active.source_fingerprint, activeDesc.version_token);
    assert.equal(active.turns.length, 1);
    assert.equal(active.turns[0].user_text, `Clean prompt for ${activeTid}`);

    const cbDesc = descriptors.find((d) => d.external_id === `t3code:${codebuddyTid}`);
    const cbRead = runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: cbDesc.external_id, source_locator: cbDesc.source_locator },
    }, { homeDir: sandbox });
    const cbSession = sessionsOf(cbRead).find((s) => s.external_id === `t3code:${codebuddyTid}`);
    assert.equal(cbSession.execution_origin, "codebuddy-t3code");
    assert.equal(cbSession.project_path, repoB);

    // A second list is byte-for-byte stable on identity and token (no duplicate emission).
    const secondList = descriptorsOf(runAdapter({ method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, { homeDir: sandbox }));
    assert.deepEqual(
      secondList.map((d) => [d.external_id, d.version_token]).sort(),
      descriptors.map((d) => [d.external_id, d.version_token]).sort(),
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy T3 host stitches account switches, aligns clean prompts by run/node, and unwraps wrapper shells", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-stitch-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const accountA = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy_a", platform: "workbuddy" });
    const accountB = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy_b", platform: "workbuddy" });
    writeSettings(stateRoot, [
      { instanceId: "workbuddy_a", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy A" },
      { instanceId: "workbuddy_b", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy B" },
    ]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "switch-app");
    mkdirSync(repo, { recursive: true });

    const tid = "55555555-eeee-4eee-8eee-555555555555";
    const nativeSeg1 = "b1b1b1b1-1111-4111-8111-111111111111";
    const nativeSeg2 = "b2b2b2b2-2222-4222-8222-222222222222";

    insertThread(db, { threadId: tid, title: "Switched Accounts", providerInstanceId: "workbuddy_a", worktreePath: repo });
    const ptA = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy_a", nativeId: nativeSeg1 });
    const ptB = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy_b", nativeId: nativeSeg2 });
    const node1 = insertAcpTurn(db, { threadId: tid, providerThreadId: ptA, nativeId: nativeSeg1, instanceId: "workbuddy_a", ordinal: 1, turnNumber: 1 });
    const node2 = insertAcpTurn(db, { threadId: tid, providerThreadId: ptA, nativeId: nativeSeg1, instanceId: "workbuddy_a", ordinal: 2, turnNumber: 2 });
    insertAcpTurn(db, { threadId: tid, providerThreadId: ptB, nativeId: nativeSeg2, instanceId: "workbuddy_b", ordinal: 3, turnNumber: 1 });
    insertUserMessage(db, { messageId: "m1", threadId: tid, ordinal: 1, nodeId: node1, text: "Clean first prompt" });
    insertUserMessage(db, { messageId: "m2", threadId: tid, ordinal: 2, nodeId: node2, text: "Clean second prompt" });
    db.close();

    writeSession(accountA.profileDir, "switch-project", nativeSeg1, [
      userLine({ id: "s1-u1", timestamp: 1791000000000, text: "<t3_code_instructions>noise</t3_code_instructions>\nwrapped first", cwd: repo }),
      assistantLine({ id: "s1-a1", timestamp: 1791000001000, text: "answer 1", cwd: repo, usage: { input_tokens: 100, output_tokens: 10 }, model: "glm-5" }),
      userLine({ id: "s1-u2", timestamp: 1791000002000, text: "<t3_code_instructions>noise</t3_code_instructions>\nwrapped second", cwd: repo }),
      assistantLine({ id: "s1-a2", timestamp: 1791000003000, text: "answer 2", cwd: repo, usage: { input_tokens: 200, output_tokens: 20 }, model: "glm-5" }),
    ]);
    writeSession(accountB.profileDir, "switch-project", nativeSeg2, [
      userLine({
        id: "s2-u1",
        timestamp: 1791000004000,
        text: "<t3_code_instructions>\nMode instructions\n</t3_code_instructions>\n<user_request>\nLast clean prompt\n</user_request><runtime_info>hidden</runtime_info>",
        cwd: repo,
      }),
      assistantLine({ id: "s2-a1", timestamp: 1791000005000, text: "answer 3", cwd: repo, usage: { input_tokens: 300, output_tokens: 30 } }),
    ]);

    const desc = descriptorsOf(runAdapter({ method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, { homeDir: sandbox }))
      .find((d) => d.external_id === `t3code:${tid}`);
    assert.ok(desc);

    const sessions = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: desc.external_id, source_locator: desc.source_locator },
    }, { homeDir: sandbox }));
    const main = sessions.find((s) => s.external_id === `t3code:${tid}`);
    assert.equal(main.turns.length, 3);
    assert.deepEqual(main.turns.map((t) => t.turn_index), [0, 1, 2]);
    assert.deepEqual(
      main.turns.map((t) => t.user_text),
      ["Clean first prompt", "Clean second prompt", "Last clean prompt"],
    );
    assert.equal(main.turns[0].usage.input_tokens, 100);
    assert.equal(main.turns[1].usage.input_tokens, 200);
    assert.equal(main.turns[2].usage.input_tokens, 300);
    assert.equal(main.turns[2].usage.output_tokens, 30);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy T3 host folds native subagents, filters mirror rows, and keeps delegated subthreads visible with lineage", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-subagent-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const account = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [{ instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" }]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "subagent-app");
    mkdirSync(repo, { recursive: true });

    const tid = "66666666-ffff-4fff-8fff-666666666666";
    const parentNative = "d1d1d1d1-1111-4111-8111-111111111111";
    const childId = "agent-explore-1";
    const mirrorTid = "thread:subagent:abcdef0123456789";
    const delegatedTid = "77777777-aaaa-4aaa-8aaa-777777777777";
    const delegatedNative = "d2d2d2d2-2222-4222-8222-222222222222";

    insertThread(db, { threadId: tid, title: "Parent Thread", providerInstanceId: "workbuddy", worktreePath: repo });
    const parentPt = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId: parentNative });
    const parentNode = insertAcpTurn(db, { threadId: tid, providerThreadId: parentPt, nativeId: parentNative, instanceId: "workbuddy", ordinal: 1 });

    // Mirror projection row: provider-created subagent mirror must never be top-level.
    insertThread(db, {
      threadId: mirrorTid,
      title: "Mirror Subagent",
      providerInstanceId: "workbuddy",
      payload: { creationSource: "provider", lineage: { relationshipToParent: "subagent", parentThreadId: tid } },
    });
    const mirrorPt = insertAcpProviderThread(db, {
      threadId: mirrorTid,
      instanceId: "workbuddy",
      nativeId: parentNative,
      providerThreadId: "provider-thread:provider:acpRegistry:mirror-subagent",
    });
    insertAcpTurn(db, { threadId: mirrorTid, providerThreadId: mirrorPt, nativeId: parentNative, instanceId: "workbuddy", ordinal: 1, turnNumber: 9 });

    // Delegated subthread: keeps top-level visibility and records parent lineage.
    insertThread(db, {
      threadId: delegatedTid,
      title: "Delegated Work",
      providerInstanceId: "workbuddy",
      worktreePath: repo,
      payload: { creationSource: "web", lineage: { relationshipToParent: "subagent", parentThreadId: tid } },
    });
    const delegatedPt = insertAcpProviderThread(db, { threadId: delegatedTid, instanceId: "workbuddy", nativeId: delegatedNative });
    insertAcpTurn(db, { threadId: delegatedTid, providerThreadId: delegatedPt, nativeId: delegatedNative, instanceId: "workbuddy", ordinal: 1 });
    insertUserMessage(db, { messageId: "m-parent", threadId: tid, ordinal: 1, nodeId: parentNode, text: "Delegate exploration" });
    db.close();

    const parentFile = writeSession(account.profileDir, "subagent-project", parentNative, [
      userLine({ id: "p-u1", timestamp: 1791000000000, text: "Delegate exploration", cwd: repo }),
      {
        id: "p-call",
        timestamp: 1791000001000,
        type: "function_call",
        name: "Agent",
        callId: "call-agent-1",
        arguments: { description: "Inspect child task", prompt: "Inspect child task", subagent_type: "Explore" },
        cwd: repo,
      },
      {
        id: "p-res",
        timestamp: 1791000002000,
        type: "function_call_result",
        name: "Agent",
        callId: "call-agent-1",
        status: "completed",
        output: { type: "text", text: "Child task complete" },
        cwd: repo,
      },
    ]);
    const subagentsDir = path.join(path.dirname(parentFile), parentNative, "subagents");
    mkdirSync(subagentsDir, { recursive: true });
    writeFileSync(
      path.join(subagentsDir, `${childId}.jsonl`),
      [
        userLine({ id: "c-u1", timestamp: 1791000001100, text: "Inspect child task", cwd: repo }),
        assistantLine({ id: "c-a1", timestamp: 1791000001500, text: "Child task complete", cwd: repo }),
      ].map((line) => JSON.stringify(line)).join("\n"),
    );
    writeSession(account.profileDir, "subagent-project", delegatedNative, [
      userLine({ id: "d-u1", timestamp: 1791000003000, text: "Delegated prompt", cwd: repo }),
      assistantLine({ id: "d-a1", timestamp: 1791000003500, text: "Delegated answer", cwd: repo }),
    ]);

    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, { homeDir: sandbox });
    const descriptors = descriptorsOf(listEvents);
    const ids = descriptors.map((d) => d.external_id);
    assert.ok(ids.includes(`t3code:${tid}`));
    assert.ok(ids.includes(`t3code:${tid}:subagent:${childId}`));
    assert.ok(ids.includes(`t3code:${delegatedTid}`));
    assert.ok(!ids.some((id) => id.includes("thread:subagent:")), "mirror rows must be filtered out");

    const mainDesc = descriptors.find((d) => d.external_id === `t3code:${tid}`);
    const readEvents = runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: mainDesc.external_id, source_locator: mainDesc.source_locator },
    }, { homeDir: sandbox });
    const sessions = sessionsOf(readEvents);
    const parent = sessions.find((s) => s.external_id === `t3code:${tid}`);
    const child = sessions.find((s) => s.external_id === `t3code:${tid}:subagent:${childId}`);
    assert.ok(parent);
    assert.ok(child);
    assert.equal(child.user_visible, false);
    assert.equal(child.execution_origin, "subagent");
    assert.equal(JSON.parse(child.execution_purpose).parent_external_id, `t3code:${tid}`);

    const anchor = parent.turns[0].parts.find((p) => p.kind === "subagent");
    assert.ok(anchor);
    assert.equal(JSON.parse(anchor.metadata_json).child_external_id, `t3code:${tid}:subagent:${childId}`);

    const childDesc = descriptors.find((d) => d.external_id === `t3code:${tid}:subagent:${childId}`);
    assert.ok(childDesc);
    assert.equal(childDesc.version_token, child.source_fingerprint);
    const standaloneChildSessions = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: childDesc.external_id, source_locator: childDesc.source_locator },
    }, { homeDir: sandbox }));
    assert.equal(standaloneChildSessions.length, 1);
    assert.equal(standaloneChildSessions[0].external_id, childDesc.external_id);
    assert.equal(standaloneChildSessions[0].source_fingerprint, childDesc.version_token);

    const delegatedDesc = descriptors.find((d) => d.external_id === `t3code:${delegatedTid}`);
    const delegatedRead = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: delegatedDesc.external_id, source_locator: delegatedDesc.source_locator },
    }, { homeDir: sandbox }));
    const delegated = delegatedRead.find((s) => s.external_id === `t3code:${delegatedTid}`);
    assert.ok(delegated);
    assert.equal(delegated.user_visible, true);
    const purpose = JSON.parse(delegated.execution_purpose);
    assert.equal(purpose.parent_thread_id, tid);
    assert.equal(purpose.kind, "delegate_task");
    assert.equal(purpose.parent_external_id, `t3code:${tid}`);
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

test("codebuddy T3 host respects explicit source routing, environment override, and custom-directory isolation", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-routing-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const account = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [{ instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" }]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "routing-app");
    mkdirSync(repo, { recursive: true });
    const tid = "88888888-bbbb-4bbb-8bbb-888888888888";
    const nativeId = "e1e1e1e1-1111-4111-8111-111111111111";
    insertThread(db, { threadId: tid, title: "Routing Thread", providerInstanceId: "workbuddy", worktreePath: repo });
    const pt = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId });
    const node = insertAcpTurn(db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "workbuddy", ordinal: 1 });
    insertUserMessage(db, { messageId: "m-route", threadId: tid, ordinal: 1, nodeId: node, text: "Routing prompt" });
    db.close();
    writeSession(account.profileDir, "routing-project", nativeId, [
      userLine({ id: "r-u1", timestamp: 1791000000000, text: "Routing prompt", cwd: repo }),
      assistantLine({ id: "r-a1", timestamp: 1791000001000, text: "Routing answer", cwd: repo }),
    ]);

    // Explicit SQLite file input exclusively routes to T3.
    const sqliteIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: path.join(stateRoot, "statev2.sqlite") },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(sqliteIds, [`t3code:${tid}`]);

    // Explicit T3 state directory is also exclusive.
    const dirIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: stateRoot },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(dirIds, [`t3code:${tid}`]);

    // A custom non-T3 directory only yields native sessions and never probes host T3 data.
    const customDir = path.join(sandbox, "custom-native");
    mkdirSync(customDir, { recursive: true });
    writeFileSync(
      path.join(customDir, "native-only.jsonl"),
      [
        userLine({ id: "n-u1", timestamp: 1791000000000, text: "Native only prompt" }),
        assistantLine({ id: "n-a1", timestamp: 1791000001000, text: "Native only answer" }),
      ].map((line) => JSON.stringify(line)).join("\n"),
    );
    const customIds = descriptorsOf(runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: customDir },
      params: {},
    }, { homeDir: sandbox })).map((d) => d.external_id);
    assert.deepEqual(customIds, ["native-only"]);

    // ASSETIWEAVE_T3CODE_HOME overrides default discovery while HOME stays clean.
    const alternateHome = mkdtempSync(path.join(tmpdir(), "cb-t3-alt-home-"));
    const alternateState = path.join(sandbox, "alternate-t3");
    mkdirSync(alternateState, { recursive: true });
    const altAccount = writeInstance(alternateState, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(alternateState, [{ instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" }]);
    const altDb = createT3Db(path.join(alternateState, "statev2.sqlite"));
    const altTid = "99999999-cccc-4ccc-8ccc-999999999999";
    const altNative = "e2e2e2e2-2222-4222-8222-222222222222";
    insertThread(altDb, { threadId: altTid, title: "Env Override Thread", providerInstanceId: "workbuddy", worktreePath: repo });
    const altPt = insertAcpProviderThread(altDb, { threadId: altTid, instanceId: "workbuddy", nativeId: altNative });
    const altNode = insertAcpTurn(altDb, { threadId: altTid, providerThreadId: altPt, nativeId: altNative, instanceId: "workbuddy", ordinal: 1 });
    insertUserMessage(altDb, { messageId: "m-env", threadId: altTid, ordinal: 1, nodeId: altNode, text: "Env prompt" });
    altDb.close();
    writeSession(altAccount.profileDir, "alt-project", altNative, [
      userLine({ id: "env-u1", timestamp: 1791000000000, text: "Env prompt", cwd: repo }),
      assistantLine({ id: "env-a1", timestamp: 1791000001000, text: "Env answer", cwd: repo }),
    ]);

    try {
      const envIds = descriptorsOf(runAdapter(
        { method: "list_sessions", source: { kind: "live", location: "" }, params: {} },
        { homeDir: alternateHome, env: { ASSETIWEAVE_T3CODE_HOME: alternateState } },
      )).map((d) => d.external_id);
      assert.deepEqual(envIds, [`t3code:${altTid}`]);
    } finally {
      rmSync(alternateHome, { force: true, recursive: true });
    }
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy T3 host only claims WorkBuddy/CodeBuddy instances, honors payload-only deletion, and skips ghost threads", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-scope-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const wb = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    const foreign = writeInstance(stateRoot, {
      driverKey: "gemini",
      instanceId: "gemini_acp",
      platform: "gemini",
      commandPath: "/Applications/Gemini.app/Contents/MacOS/Gemini",
    });
    writeSettings(stateRoot, [
      { instanceId: "workbuddy", driverKey: "workbuddy", displayName: "WorkBuddy" },
      { instanceId: "gemini_acp", driverKey: "gemini", displayName: "Gemini ACP" },
    ]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "scope-app");
    mkdirSync(repo, { recursive: true });

    const wbTid = "aaaa1111-1111-4111-8111-111111111111";
    const wbNative = "aaaa1111-0000-4000-8000-000000000001";
    const foreignTid = "bbbb2222-2222-4222-8222-222222222222";
    const foreignNative = "bbbb2222-0000-4000-8000-000000000002";
    const ghostTid = "cccc3333-3333-4333-8333-333333333333";
    const ghostNative = "cccc3333-0000-4000-8000-000000000003";
    const payloadDeletedTid = "dddd4444-4444-4444-8444-444444444444";
    const payloadDeletedNative = "dddd4444-0000-4000-8000-000000000004";

    for (const [threadId, instanceId, nativeId] of [
      [wbTid, "workbuddy", wbNative],
      [foreignTid, "gemini_acp", foreignNative],
      [ghostTid, "workbuddy", ghostNative],
      [payloadDeletedTid, "workbuddy", payloadDeletedNative],
    ]) {
      insertThread(db, {
        threadId,
        title: `Thread ${threadId}`,
        providerInstanceId: instanceId,
        worktreePath: repo,
        payload: threadId === payloadDeletedTid ? { deletedAt: "2026-11-25T03:00:00Z" } : {},
      });
      const pt = insertAcpProviderThread(db, { threadId, instanceId, nativeId });
      insertAcpTurn(db, { threadId, providerThreadId: pt, nativeId, instanceId, ordinal: 1 });
    }
    db.close();

    for (const [instance, nativeId] of [
      [wb, wbNative],
      [foreign, foreignNative],
      [wb, payloadDeletedNative],
    ]) {
      writeSession(instance.profileDir, "scope-project", nativeId, [
        userLine({ id: `${nativeId}-u`, timestamp: 1791000000000, text: "raw", cwd: repo }),
        assistantLine({ id: `${nativeId}-a`, timestamp: 1791000001000, text: "ok", cwd: repo }),
      ]);
    }
    // ghostNative intentionally has no JSONL on disk.

    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, { homeDir: sandbox });
    const ids = descriptorsOf(listEvents).map((d) => d.external_id).sort();
    assert.deepEqual(ids, [`t3code:${wbTid}`], "only WorkBuddy/CodeBuddy instances with a locatable native file may surface");
    assert.ok(!ids.some((id) => id.includes(foreignTid)), "foreign ACP instance threads must not be claimed");
    assert.ok(!ids.some((id) => id.includes(ghostTid)), "threads without any locatable native file must not produce ghost descriptors");
    assert.ok(!ids.some((id) => id.includes(payloadDeletedTid)), "payload-only deletedAt must be treated as deleted");

    const ghostRead = runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: `t3code:${ghostTid}` },
    }, { homeDir: sandbox });
    assert.equal(sessionsOf(ghostRead).length, 0, "ghost thread must not be readable");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy T3 host falls back to array index only when turn and message counts match", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-fallback-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const account = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [{ instanceId: "workbuddy", driverKey: "workbuddy", displayName: "WorkBuddy" }]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "fallback-app");
    mkdirSync(repo, { recursive: true });
    const tid = "eeee5555-5555-4555-8555-555555555555";
    const nativeId = "eeee5555-0000-4000-8000-000000000005";

    insertThread(db, { threadId: tid, title: "Fallback Thread", providerInstanceId: "workbuddy", worktreePath: repo });
    const pt = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId });
    insertAcpTurn(db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "workbuddy", ordinal: 1, turnNumber: 1 });
    insertAcpTurn(db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "workbuddy", ordinal: 2, turnNumber: 2 });
    // Neither runId nor nodeId matches, but counts are equal -> index fallback is allowed.
    insertUserMessage(db, { messageId: "fb-1", threadId: tid, ordinal: 1, nodeId: "node-unmatched-1", text: "Clean fallback one", runId: "run:unknown:1" });
    insertUserMessage(db, { messageId: "fb-2", threadId: tid, ordinal: 2, nodeId: "node-unmatched-2", text: "Clean fallback two", runId: "run:unknown:2" });
    db.close();

    writeSession(account.profileDir, "fallback-project", nativeId, [
      userLine({ id: "f-u1", timestamp: 1791000000000, text: "raw one", cwd: repo }),
      assistantLine({ id: "f-a1", timestamp: 1791000001000, text: "answer one", cwd: repo }),
      userLine({ id: "f-u2", timestamp: 1791000002000, text: "raw two", cwd: repo }),
      assistantLine({ id: "f-a2", timestamp: 1791000003000, text: "answer two", cwd: repo }),
    ]);

    const main = sessionsOf(runAdapter({
      method: "read_session",
      source: { kind: "live", location: "" },
      params: { session_id: `t3code:${tid}` },
    }, { homeDir: sandbox })).find((s) => s.external_id === `t3code:${tid}`);
    assert.ok(main);
    assert.deepEqual(
      main.turns.map((turn) => turn.user_text),
      ["Clean fallback one", "Clean fallback two"],
      "equal turn/message counts must allow array-index fallback in codebuddy",
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy live source with ~/.codebuddy or ~/.workbuddy location still discovers and reads T3 threads", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-live-loc-"));
  try {
    mkdirSync(path.join(sandbox, ".codebuddy", "projects"), { recursive: true });
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const account = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [{ instanceId: "workbuddy", driverKey: "workbuddy", displayName: "WorkBuddy" }]);

    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const repo = path.join(sandbox, "repos", "live-loc-app");
    mkdirSync(repo, { recursive: true });
    const tid = "ffff6666-6666-4666-8666-666666666666";
    const nativeId = "ffff6666-0000-4000-8000-000000000006";

    insertThread(db, { threadId: tid, title: "Live Scope Thread", providerInstanceId: "workbuddy", worktreePath: repo });
    const pt = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId });
    insertAcpTurn(db, { threadId: tid, providerThreadId: pt, nativeId, instanceId: "workbuddy", ordinal: 1, turnNumber: 1 });
    insertUserMessage(db, { messageId: "ll-1", threadId: tid, ordinal: 1, nodeId: "node-ll-1", text: "Hello from T3 live scope", runId: `run:thread:${tid}:ordinal:1` });
    db.close();

    writeSession(account.profileDir, "live-loc-project", nativeId, [
      userLine({ id: "ll-u1", timestamp: 1791000000000, text: "Hello from T3 live scope", cwd: repo }),
      assistantLine({ id: "ll-a1", timestamp: 1791000001000, text: "Hi there", cwd: repo }),
    ]);

    for (const loc of ["~/.codebuddy", "~/.codebuddy/projects", "~/.workbuddy"]) {
      const list = descriptorsOf(runAdapter({
        method: "list_sessions",
        source: { kind: "live", location: loc },
        params: {},
      }, { homeDir: sandbox }));
      assert.ok(
        list.some((d) => d.external_id === `t3code:${tid}`),
        `live location ${loc} must discover T3 Code WorkBuddy thread`,
      );

      // Even without source_locator, read_session with default live location must resolve default T3 DB.
      const read = sessionsOf(runAdapter({
        method: "read_session",
        source: { kind: "live", location: loc },
        params: { session_id: `t3code:${tid}` },
      }, { homeDir: sandbox }));
      assert.equal(read.length, 1, `live location ${loc} must read T3 Code thread by session_id`);
      assert.equal(read[0].execution_origin, "workbuddy-t3code");
    }
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("codebuddy T3 host continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-continuation-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const wb = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [
      { instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" },
    ]);
    const repo = path.join(sandbox, "repos", "wb-cont");
    mkdirSync(repo, { recursive: true });
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "0e000000-0000-4000-8000-000000000001";
    const nativeId = "0e100000-0000-4000-8000-000000000001";
    insertThread(db, { threadId: tid, title: "CodeBuddy T3 Continuation", providerInstanceId: "workbuddy", worktreePath: repo });
    const ptId = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId });
    insertAcpTurn(db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "workbuddy", ordinal: 1 });
    db.close();

    writeSession(wb.profileDir, "wb-cont", nativeId, [
      userLine({ id: "u1", timestamp: 1791000000000, text: "检查构建", cwd: repo }),
      { id: "reason-1", timestamp: 1791000001000, type: "reasoning", content: [], rawContent: [{ type: "reasoning_text", text: "分析构建步骤" }], cwd: repo },
      userLine({ id: "u2", timestamp: 1791000002000, text: "继续", cwd: repo }),
      assistantLine({ id: "a2", timestamp: 1791000003000, text: "构建通过。", cwd: repo }),
    ]);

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

test("codebuddy T3 host aligns clean user messages before running turn continuation merge", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "cb-t3-align-order-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const wb = writeInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
    writeSettings(stateRoot, [
      { instanceId: "workbuddy", driverKey: "workbuddy", platform: "workbuddy", displayName: "WorkBuddy" },
    ]);
    const repo = path.join(sandbox, "repos", "wb-order");
    mkdirSync(repo, { recursive: true });
    const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
    const tid = "0f000000-0000-4000-8000-000000000001";
    const nativeId = "0f100000-0000-4000-8000-000000000001";
    insertThread(db, { threadId: tid, title: "CodeBuddy T3 Align Order", providerInstanceId: "workbuddy", worktreePath: repo });
    const ptId = insertAcpProviderThread(db, { threadId: tid, instanceId: "workbuddy", nativeId });
    const node1 = insertAcpTurn(db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "workbuddy", ordinal: 1, turnNumber: 1 });
    const node2 = insertAcpTurn(db, { threadId: tid, providerThreadId: ptId, nativeId, instanceId: "workbuddy", ordinal: 2, turnNumber: 2 });
    insertUserMessage(db, { messageId: "msg-1", threadId: tid, ordinal: 1, nodeId: node1, text: "真实提问一" });
    insertUserMessage(db, { messageId: "msg-2", threadId: tid, ordinal: 2, nodeId: node2, text: "不要合并的新指令" });
    db.close();

    writeSession(wb.profileDir, "wb-order", nativeId, [
      userLine({ id: "u1", timestamp: 1791000000000, text: "wrapped turn 1", cwd: repo }),
      { id: "r1", timestamp: 1791000000500, type: "reasoning", content: [], rawContent: [{ type: "reasoning_text", text: "分析中" }], cwd: repo },
      userLine({ id: "u2", timestamp: 1791000001000, text: "继续", cwd: repo }),
      assistantLine({ id: "a2", timestamp: 1791000002000, text: "完成新指令。", cwd: repo }),
    ]);

    const options = { homeDir: sandbox };
    const source = { kind: "live", location: "" };
    const descriptor = descriptorsOf(runAdapter({ method: "list_sessions", source, params: {} }, options))
      .find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(descriptor);
    const session = sessionsOf(runAdapter({
      method: "read_session",
      source,
      params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
    }, options)).find((entry) => entry.external_id === `t3code:${tid}`);
    assert.ok(session);
    assert.deepEqual(session.turns.map((turn) => turn.user_text), ["真实提问一", "不要合并的新指令"]);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});
