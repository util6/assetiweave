import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";
import { unwrapT3CodePromptText } from "../builtin-assets/adapters/antigravity/src/hosts/t3code/prompt-unwrap.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/antigravity/adapter.mjs");

function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

function runAdapter(request, { entryPath = adapterPath, homeDir = null, env = {} } = {}) {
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

function createT3CodeDb(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE projection_projects (
      project_id TEXT PRIMARY KEY,
      title TEXT NOT NULL,
      workspace_root TEXT NOT NULL,
      scripts_json TEXT NOT NULL DEFAULT '[]',
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      deleted_at TEXT
    );
    CREATE TABLE orchestration_v2_projection_threads (
      thread_id TEXT PRIMARY KEY,
      project_id TEXT NOT NULL,
      title TEXT NOT NULL,
      default_provider TEXT NOT NULL,
      runtime_mode TEXT NOT NULL DEFAULT 'full-access',
      interaction_mode TEXT NOT NULL DEFAULT 'default',
      active_provider_thread_id TEXT,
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
      owner_node_id TEXT,
      provider TEXT NOT NULL,
      provider_session_id TEXT,
      status TEXT NOT NULL DEFAULT 'idle',
      first_run_ordinal INTEGER,
      last_run_ordinal INTEGER,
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
      run_attempt_id TEXT,
      ordinal INTEGER NOT NULL,
      status TEXT NOT NULL,
      started_at TEXT,
      completed_at TEXT,
      payload_json TEXT NOT NULL
    );
    CREATE TABLE orchestration_v2_projection_runs (
      run_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      ordinal INTEGER NOT NULL,
      provider TEXT NOT NULL,
      provider_thread_id TEXT,
      status TEXT NOT NULL,
      requested_at TEXT NOT NULL,
      completed_at TEXT,
      payload_json TEXT NOT NULL,
      provider_instance_id TEXT
    );
    CREATE TABLE orchestration_v2_projection_messages (
      message_id TEXT PRIMARY KEY,
      thread_id TEXT NOT NULL,
      run_id TEXT,
      node_id TEXT,
      role TEXT NOT NULL,
      streaming INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      payload_json TEXT NOT NULL
    );
  `);
  return db;
}

function writeTranscript(acpRoot, sessionId, steps) {
  const logsDir = path.join(acpRoot, "brain", sessionId, ".system_generated", "logs");
  mkdirSync(logsDir, { recursive: true });
  const filePath = path.join(logsDir, "transcript_full.jsonl");
  writeFileSync(filePath, steps.map((s) => JSON.stringify(s)).join("\n"));
  return filePath;
}

function acpRootFor(stateDir, instanceId = "antigravity") {
  return path.join(stateDir, "providers", "antigravity", sha256(instanceId), "antigravity-acp");
}

function insertThread(db, {
  tid,
  projectId = "proj-1",
  title,
  payload = {},
  providerInstanceId = "antigravity",
  archivedAt = null,
  deletedAt = null,
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_threads
    (thread_id, project_id, title, default_provider, created_at, updated_at, archived_at, deleted_at, payload_json, provider_instance_id)
    VALUES (?, ?, ?, 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?, ?, ?, ?)`)
    .run(tid, projectId, title, archivedAt, deletedAt, JSON.stringify(payload), providerInstanceId);
}

function insertProviderThread(db, {
  tid,
  ptId,
  nativeId,
  provider = "antigravity",
  driver = "antigravity",
  providerInstanceId = "antigravity",
  payload = {},
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, ?, '2026-11-25T02:00:00Z', ?, ?, ?)`)
    .run(
      ptId,
      tid,
      provider,
      JSON.stringify({ driver, providerInstanceId, nativeThreadRef: nativeId ? { nativeId } : null, ...payload }),
      driver,
      providerInstanceId,
    );
}

function insertTurn(db, {
  tid,
  ptId,
  nativeId,
  ordinal = 1,
  driver = "antigravity",
  nodeId = null,
  runId = null,
  startedAt = "2026-11-25T01:00:00Z",
  completedAt = "2026-11-25T01:01:00Z",
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, ?, 'completed', ?, ?, ?)`)
    .run(
      `provider-turn:provider:${driver}:native-turn:${nativeId}:turn:${ordinal}`,
      tid,
      ptId,
      nodeId ?? `node:run:${tid}:${ordinal}`,
      ordinal,
      startedAt,
      completedAt,
      JSON.stringify({
        nativeTurnRef: { driver, nativeId: `${nativeId}:turn:${ordinal}` },
        ...(runId ? { runId } : {}),
        ...(nodeId ? { nodeId } : {}),
      }),
    );
}

function insertMessage(db, {
  messageId,
  tid,
  text,
  role = "user",
  runId = null,
  nodeId = null,
  createdAt = "2026-11-25T01:00:00Z",
}) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?)`)
    .run(messageId, tid, runId, nodeId, role, createdAt, createdAt, JSON.stringify({ text }));
}

test("T3 Code host: dual-track discovery excludes dev dirs, respects delete vs archive, and isolates custom dirs", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-dual-track-"));
  try {
    const prodUserdata = path.join(sandbox, ".t3", "userdata");
    const devUserdata = path.join(sandbox, ".t3", "t3code-dev", "userdata");
    const customArchive = path.join(sandbox, "custom-archive");
    mkdirSync(prodUserdata, { recursive: true });
    mkdirSync(devUserdata, { recursive: true });
    mkdirSync(customArchive, { recursive: true });

    const prodDb = createT3CodeDb(path.join(prodUserdata, "statev2.sqlite"));
    const projPath = path.join(sandbox, "repos", "demo-app");
    mkdirSync(projPath, { recursive: true });

    prodDb.prepare("INSERT INTO projection_projects (project_id, title, workspace_root, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
      .run("proj-1", "demo-app", projPath, "2026-11-25T01:00:00Z", "2026-11-25T01:00:00Z");

    const activeTid = "11111111-1111-4111-8111-111111111111";
    const archivedTid = "22222222-2222-4222-8222-222222222222";
    const deletedTid = "33333333-3333-4333-8333-333333333333";

    const activeNative = "aaaaaaaa-1111-4111-8111-111111111111";
    const archivedNative = "bbbbbbbb-2222-4222-8222-222222222222";
    const deletedNative = "cccccccc-3333-4333-8333-333333333333";

    for (const [tid, title, archivedAt, deletedAt] of [
      [activeTid, "Active T3 Thread", null, null],
      [archivedTid, "Archived T3 Thread", "2026-11-25T02:00:00Z", null],
      [deletedTid, "Deleted T3 Thread", null, "2026-11-25T03:00:00Z"],
    ]) {
      prodDb.prepare(`INSERT INTO orchestration_v2_projection_threads
        (thread_id, project_id, title, default_provider, created_at, updated_at, archived_at, deleted_at, payload_json, provider_instance_id)
        VALUES (?, ?, ?, 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?, ?, ?, 'antigravity')`)
        .run(tid, "proj-1", title, archivedAt, deletedAt, JSON.stringify({ id: tid, title, deletedAt, archivedAt }));
    }

    for (const [tid, nativeId] of [
      [activeTid, activeNative],
      [archivedTid, archivedNative],
      [deletedTid, deletedNative],
    ]) {
      const ptId = `provider-thread:provider:antigravity:native-thread:${nativeId}`;
      prodDb.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
        (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
        VALUES (?, ?, 'antigravity', '2026-11-25T02:00:00Z', ?, 'antigravity', 'antigravity')`)
        .run(ptId, tid, JSON.stringify({ id: ptId, driver: "antigravity", providerInstanceId: "antigravity" }));
      prodDb.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
        (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
        VALUES (?, ?, ?, ?, 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:01:00Z', ?)`)
        .run(
          `provider-turn:provider:antigravity:native-turn:${nativeId}:turn:1`,
          tid,
          ptId,
          `node:run:${tid}:1`,
          JSON.stringify({ nativeTurnRef: { driver: "antigravity", nativeId: `${nativeId}:turn:1` } }),
        );
    }
    prodDb.close();

    const acpRoot = path.join(prodUserdata, "providers", "antigravity", sha256("antigravity"), "antigravity-acp");
    for (const nativeId of [activeNative, archivedNative, deletedNative]) {
      writeTranscript(acpRoot, nativeId, [
        { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Hello prod</USER_REQUEST>" },
        { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Done." },
      ]);
    }

    // Dev DB should NEVER be auto-discovered on default source
    const devDb = createT3CodeDb(path.join(devUserdata, "statev2.sqlite"));
    const devTid = "44444444-4444-4444-8444-444444444444";
    devDb.prepare(`INSERT INTO orchestration_v2_projection_threads
      (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id)
      VALUES (?, 'proj-dev', 'Dev Pollution Thread', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', '{}', 'antigravity')`)
      .run(devTid);
    devDb.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
      VALUES ('pt-dev', ?, 'antigravity', '2026-11-25T01:00:00Z', '{"nativeThreadRef":{"nativeId":"dddddddd-4444-4444-8444-444444444444"}}', 'antigravity', 'antigravity')`)
      .run(devTid);
    devDb.close();

    // Native ~/.gemini/antigravity session coexists with T3 Code default discovery
    const nativeBrainId = "eeeeeeee-5555-4555-8555-555555555555";
    writeTranscript(path.join(sandbox, ".gemini", "antigravity"), nativeBrainId, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Native session</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Native ok" },
    ]);

    // 1) Default live source discovers prod T3 Code (active + archived, NOT deleted, NOT dev) + native
    const liveList = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" } }, { homeDir: sandbox });
    const liveIds = liveList
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id)
      .sort();
    assert.deepEqual(liveIds, [
      nativeBrainId,
      `t3code:${activeTid}`,
      `t3code:${archivedTid}`,
    ].sort());

    // 2) Explicit SQLite file path activates ONLY that DB (e.g. devUserdata/statev2.sqlite)
    const devEvents = runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: path.join(devUserdata, "statev2.sqlite") },
    }, { homeDir: sandbox });
    const devIds = devEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(devIds, [`t3code:${devTid}`]);

    // 3) Custom directory strictly isolates and does NOT escape to ~/.t3 or ~/.gemini
    const customNativeId = "ffffffff-6666-4666-8666-666666666666";
    writeTranscript(customArchive, customNativeId, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Custom only</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Isolated" },
    ]);
    const customEvents = runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: customArchive },
    }, { homeDir: sandbox });
    const customIds = customEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(customIds, [customNativeId]);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: stitches multi-session turns, skips non-antigravity turns, unwraps prompts, resolves multi-account, and redirects subagents", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-stitch-"));
  try {
    const stateDir = path.join(sandbox, "t3-state");
    mkdirSync(stateDir, { recursive: true });
    const dbPath = path.join(stateDir, "statev2.sqlite");
    const db = createT3CodeDb(dbPath);

    const repoRoot = path.join(sandbox, "code-space", "my-repo");
    mkdirSync(repoRoot, { recursive: true });
    db.prepare("INSERT INTO projection_projects (project_id, title, workspace_root, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
      .run("proj-main", "my-repo", repoRoot, "2026-11-25T01:00:00Z", "2026-11-25T05:00:00Z");

    const tid = "55555555-5555-4555-8555-555555555555";
    const missingTid = "66666666-6666-4666-8666-666666666666";
    const nativeSeg1 = "12121212-1212-4212-8212-121212121212";
    const nativeSeg2 = "34343434-3434-4434-8434-343434343434";
    const subagentUuid = "78787878-7878-4878-8878-787878787878";
    const missingNative = "90909090-9090-4090-8090-909090909090";

    db.prepare(`INSERT INTO orchestration_v2_projection_threads
      (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id)
      VALUES (?, 'proj-main', 'Stitched T3 Thread', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T04:00:00Z', '{}', 'custom-inst-a')`)
      .run(tid);
    db.prepare(`INSERT INTO orchestration_v2_projection_threads
      (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id)
      VALUES (?, 'proj-main', 'Missing Native Thread', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T04:00:00Z', '{}', 'antigravity')`)
      .run(missingTid);

    // Provider threads: antigravity + codex on the same thread
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
      VALUES ('pt-ag', ?, 'antigravity', '2026-11-25T04:00:00Z', '{}', 'antigravity', 'custom-inst-a')`)
      .run(tid);
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
      VALUES ('pt-codex', ?, 'codex', '2026-11-25T02:00:00Z', '{}', 'codex', 'codex')`)
      .run(tid);
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
      (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
      VALUES ('pt-missing', ?, 'antigravity', '2026-11-25T02:00:00Z', '{}', 'antigravity', 'antigravity')`)
      .run(missingTid);

    // Turn 1: Antigravity seg1 (node-1)
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, run_attempt_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, 'pt-ag', 'node:run:run%3Athread%3A5555:ordinal:1:root', 'run-attempt:run:run%3Athread%3A5555:ordinal:1:attempt:1', 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:02:00Z', ?)`)
      .run(
        `provider-turn:provider:antigravity:native-turn:${nativeSeg1}:turn:1`,
        tid,
        JSON.stringify({ nativeTurnRef: { driver: "antigravity", nativeId: `${nativeSeg1}:turn:1` } }),
      );
    // Turn 2: Codex turn (must be skipped by antigravity adapter!)
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES ('provider-turn:provider:codex:native-turn:codex-1:turn:2', ?, 'pt-codex', 'node:run:codex:2', 2, 'completed', '2026-11-25T02:00:00Z', '2026-11-25T02:01:00Z', '{}')`)
      .run(tid);
    // Turn 3: Antigravity seg2 (node-3, unmatched in DB messages -> regex fallback unwrap)
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, run_attempt_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, 'pt-ag', 'node:run:run%3Athread%3A5555:ordinal:3:root', 'run-attempt:run:run%3Athread%3A5555:ordinal:3:attempt:1', 3, 'completed', '2026-11-25T03:00:00Z', '2026-11-25T03:02:00Z', ?)`)
      .run(
        `provider-turn:provider:antigravity:native-turn:${nativeSeg2}:turn:1`,
        tid,
        JSON.stringify({ nativeTurnRef: { driver: "antigravity", nativeId: `${nativeSeg2}:turn:1` } }),
      );
    // Missing thread turn
    db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
      (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
      VALUES (?, ?, 'pt-missing', 'node:missing:1', 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:01:00Z', ?)`)
      .run(
        `provider-turn:provider:antigravity:native-turn:${missingNative}:turn:1`,
        missingTid,
        JSON.stringify({ nativeTurnRef: { driver: "antigravity", nativeId: `${missingNative}:turn:1` } }),
      );

    // Clean user message for turn 1 only (turn 3 tests regex fallback unwrap!)
    db.prepare(`INSERT INTO orchestration_v2_projection_messages
      (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
      VALUES ('msg-1', ?, 'run:thread:5555:ordinal:1', 'node:run:run%3Athread%3A5555:ordinal:1:root', 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`)
      .run(tid, JSON.stringify({ text: "Clean DB prompt for turn 1" }));
    db.close();

    // Multi-account two-level locator:
    // seg1 lives under direct hash(custom-inst-a)
    const directAcp = path.join(stateDir, "providers", "antigravity", sha256("custom-inst-a"), "antigravity-acp");
    writeTranscript(directAcp, nativeSeg1, [
      {
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-25T01:00:00Z",
        content: "<USER_REQUEST>\n<t3_code_instructions>\nMode instructions\n</t3_code_instructions>\n<user_request>\nRaw wrapped turn 1\n</user_request><runtime_info>info</runtime_info>\n</USER_REQUEST>",
      },
      {
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-11-25T01:01:00Z",
        model: "gemini-4-hydrogen",
        input_tokens: 1000,
        output_tokens: 200,
        content: "Turn 1 answer",
        tool_calls: [
          {
            name: "read_file",
            args: { Path: path.join(directAcp, "brain", nativeSeg1, ".system_generated", "steps", "2") },
          },
          {
            name: "invoke_subagent",
            args: { Role: "Researcher", Prompt: "Check schema" },
          },
        ],
      },
    ]);
    // Register subagent under seg1
    const subRegDir = path.join(directAcp, "brain", nativeSeg1, ".system_generated", "subagents");
    mkdirSync(subRegDir, { recursive: true });
    writeFileSync(path.join(subRegDir, `${subagentUuid}.json`), JSON.stringify({
      conversationId: subagentUuid,
      subagentDescriptor: { role: "Researcher", typeName: "research" },
      state: "COMPLETED",
      spawnStepIndex: 1,
    }));
    const nestedSubUuid = "99999999-9999-4999-8999-999999999999";
    writeTranscript(directAcp, subagentUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:30Z", content: "<USER_REQUEST>Check schema</USER_REQUEST>" },
      {
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-11-25T01:00:45Z",
        content: "Schema looks good.",
        tool_calls: [{ name: "invoke_subagent", args: { Role: "Deep Checker", Prompt: "Verify leaf" } }],
      },
    ]);
    const nestedRegDir = path.join(directAcp, "brain", subagentUuid, ".system_generated", "subagents");
    mkdirSync(nestedRegDir, { recursive: true });
    writeFileSync(path.join(nestedRegDir, `${nestedSubUuid}.json`), JSON.stringify({
      conversationId: nestedSubUuid,
      subagentDescriptor: { role: "Deep Checker", typeName: "research" },
      state: "COMPLETED",
      spawnStepIndex: 1,
    }));
    writeTranscript(directAcp, nestedSubUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:50Z", content: "<USER_REQUEST>Verify leaf</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:55Z", content: "Leaf verified." },
    ]);

    // seg2 lives under an arbitrary non-hash account dir (Level-2 fallback scan!)
    const fallbackAcp = path.join(stateDir, "providers", "antigravity", "legacy-account-slot-2", "antigravity-acp");
    writeTranscript(fallbackAcp, nativeSeg2, [
      {
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-25T03:00:00Z",
        content: "<USER_REQUEST>\n<t3_code_instructions>\nIgnore me\n</t3_code_instructions>\n\nFallback clean turn 2\n<runtime_info>hidden</runtime_info>\n</USER_REQUEST>\n<ADDITIONAL_METADATA>time</ADDITIONAL_METADATA>",
      },
      {
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-11-25T03:01:00Z",
        model: "gemini-4-hydrogen",
        input_tokens: 500,
        output_tokens: 150,
        content: "Turn 2 answer",
      },
    ]);

    // 1) list_sessions includes main thread + subagent descriptor + missing thread
    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "directory", location: stateDir } }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);

    const mainDesc = descriptors.find((d) => d.external_id === `t3code:${tid}`);
    const subDesc = descriptors.find((d) => d.external_id === `t3code:${tid}:subagent:${subagentUuid}`);
    assert.ok(mainDesc, "main thread descriptor present");
    assert.ok(subDesc, "subagent descriptor present");
    assert.equal(mainDesc.title, "Stitched T3 Thread");
    assert.ok(mainDesc.source_locator.startsWith("t3code://thread/"));
    assert.ok(!mainDesc.source_locator.includes(sandbox), "locator must use portable ~/... db path");

    // 2) read_session stitches both segments, unwraps prompts, keeps token usage, and redirects subagent parent
    const readEvents = runAdapter({
      method: "read_session",
      source: { kind: "directory", location: stateDir },
      params: { session_id: mainDesc.external_id, source_locator: mainDesc.source_locator },
    }, { homeDir: sandbox });
    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);

    assert.equal(sessions.length, 3, "main session + 2 nested subagent children");
    const main = sessions[0];
    const child = sessions[1];

    assert.equal(main.external_id, `t3code:${tid}`);
    assert.equal(main.source_fingerprint, mainDesc.version_token, "source_fingerprint must match descriptor version_token");
    assert.equal(child.source_fingerprint, subDesc.version_token, "subagent source_fingerprint must match descriptor version_token");
    assert.equal(main.execution_origin, "antigravity-t3code");
    assert.equal(main.project_path, "~/code-space/my-repo");
    assert.equal(main.turns.length, 2);
    assert.equal(main.turns[0].turn_index, 0);
    assert.equal(main.turns[0].user_text, "Clean DB prompt for turn 1");
    assert.equal(main.turns[0].usage.input_tokens, 1000);
    assert.equal(main.turns[1].turn_index, 1);
    assert.equal(main.turns[1].user_text, "Fallback clean turn 2");
    assert.equal(main.turns[1].usage.input_tokens, 500);

    const anchorPart = main.turns[0].parts.find((p) => p.kind === "subagent");
    assert.ok(anchorPart);
    assert.equal(JSON.parse(anchorPart.metadata_json).child_external_id, `t3code:${tid}:subagent:${subagentUuid}`);

    assert.equal(child.external_id, `t3code:${tid}:subagent:${subagentUuid}`);
    assert.equal(child.execution_origin, "subagent");
    assert.equal(child.user_visible, false);
    assert.equal(JSON.parse(child.execution_purpose).parent_external_id, `t3code:${tid}`);

    // Direct read_session of nested subagent preserves immediate parent subagent
    const nestedDesc = descriptors.find((d) => d.external_id === `t3code:${tid}:subagent:${nestedSubUuid}`);
    assert.ok(nestedDesc, "nested subagent descriptor present");
    const nestedRead = runAdapter({
      method: "read_session",
      source: { kind: "directory", location: stateDir },
      params: { session_id: nestedDesc.external_id, source_locator: nestedDesc.source_locator },
    }, { homeDir: sandbox });
    const nestedSessions = nestedRead
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.equal(nestedSessions.length, 1);
    assert.equal(
      JSON.parse(nestedSessions[0].execution_purpose).parent_external_id,
      `t3code:${tid}:subagent:${subagentUuid}`,
    );

    // Explicit T3 Code source.location with unprefixed target MUST NOT fall back to nativeHost
    const unprefixedRead = runAdapter({
      method: "read_session",
      source: { kind: "directory", location: stateDir },
      params: {
        session_id: nativeSeg1,
        source_locator: path.join(directAcp, "brain", nativeSeg1, ".system_generated", "logs", "transcript_full.jsonl"),
      },
    }, { homeDir: sandbox });
    assert.equal(unprefixedRead.filter((ev) => ev.type === "item" && ev.item?.kind === "session").length, 0);
    const unprefixedSkipped = unprefixedRead.find((ev) => ev.type === "item" && ev.item?.kind === "session_skipped");
    assert.ok(unprefixedSkipped, "unprefixed target under exclusive T3 source emits session_skipped");

    // Non-live empty location MUST NOT escape to default ~/.t3 or ~/.aionui
    const defaultT3 = path.join(sandbox, ".t3", "userdata");
    mkdirSync(defaultT3, { recursive: true });
    cpSync(dbPath, path.join(defaultT3, "statev2.sqlite"));
    const nonLiveEmpty = runAdapter({
      method: "list_sessions",
      source: { kind: "directory", location: "" },
    }, { homeDir: sandbox });
    assert.equal(
      nonLiveEmpty.filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor").length,
      0,
      "non-live empty location must not probe default ~/.t3",
    );

    // Default live source pointing at ~/.gemini/antigravity-ide/brain MUST still auto-discover ~/.t3
    const ideBrainDir = path.join(sandbox, ".gemini", "antigravity-ide", "brain");
    mkdirSync(ideBrainDir, { recursive: true });
    const ideBrainLive = runAdapter({
      method: "list_sessions",
      source: { kind: "live", location: "~/.gemini/antigravity-ide/brain" },
    }, { homeDir: sandbox });
    assert.ok(
      ideBrainLive.some((ev) => ev.type === "item" && ev.item?.external_id === `t3code:${tid}`),
      "live ~/.gemini/antigravity-ide/brain source must activate default T3 Code discovery",
    );

    // 3) Missing native files emits session_skipped
    const missingRead = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: `t3code:${missingTid}` },
    }, { homeDir: sandbox });
    const skipped = missingRead.find((ev) => ev.type === "item" && ev.item?.kind === "session_skipped");
    assert.ok(skipped, "missing native files must emit session_skipped");
    assert.equal(skipped.item.external_id, `t3code:${missingTid}`);
    assert.equal(skipped.item.reason, "missing_native_files");

    // 4) Isolated copy self-contained test
    const isolatedAdapterDir = path.join(sandbox, "isolated-plugin");
    cpSync(path.join(repositoryRoot, "builtin-assets/adapters/antigravity"), isolatedAdapterDir, { recursive: true });
    const isolatedEvents = runAdapter({
      method: "probe",
      source: { kind: "sqlite", location: dbPath },
    }, { entryPath: path.join(isolatedAdapterDir, "adapter.mjs"), homeDir: sandbox });
    assert.ok(isolatedEvents.some((ev) => ev.type === "item" && ev.item?.external_id === `t3code:${tid}`));

    // 5) Direct unwrap handles uppercase <USER_REQUEST> wrapping lowercase <user_request>
    assert.equal(
      unwrapT3CodePromptText(
        "<USER_REQUEST>\n<t3_code_instructions>\nMode\n</t3_code_instructions>\n<user_request>\nDirect unwrap\n</user_request>\n</USER_REQUEST>",
      ),
      "Direct unwrap",
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: list phase keeps unrelated bodies and heavy tables out of the descriptor stream", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-memory-"));
  try {
    const stateDir = path.join(sandbox, "t3-memory-state");
    mkdirSync(stateDir, { recursive: true });
    const dbPath = path.join(stateDir, "statev2.sqlite");
    const db = createT3CodeDb(dbPath);

    const targetTid = "a1a1a1a1-1111-4111-8111-a1a1a1a1a1a1";
    const targetNative = "b1b1b1b1-1111-4111-8111-b1b1b1b1b1b1";
    db.prepare("INSERT INTO projection_projects (project_id, title, workspace_root, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
      .run("proj-1", "memory-repo", path.join(sandbox, "repos", "memory-repo"), "2026-11-25T01:00:00Z", "2026-11-25T05:00:00Z");

    insertThread(db, { tid: targetTid, title: "Memory Target Thread" });
    insertProviderThread(db, { tid: targetTid, ptId: "pt-target", nativeId: targetNative });
    insertTurn(db, { tid: targetTid, ptId: "pt-target", nativeId: targetNative, nodeId: "node:run:target:1", runId: "run:thread:target:ordinal:1" });
    insertMessage(db, { messageId: "msg-target", tid: targetTid, text: "Target clean prompt" });

    // Heavy unrelated data: other drivers' threads with large message bodies plus a heavy execution table.
    const sentinel = "UNRELATED_BODY_SENTINEL_SHOULD_NEVER_ESCAPE";
    const filler = `${sentinel} ` + "x".repeat(40 * 1024);
    db.exec("CREATE TABLE orchestration_v2_projection_turn_items (thread_id TEXT, item_id TEXT, payload_json TEXT);");
    const insertMsg = db.prepare(`INSERT INTO orchestration_v2_projection_messages
      (message_id, thread_id, run_id, node_id, role, streaming, created_at, updated_at, payload_json)
      VALUES (?, ?, NULL, NULL, 'user', 0, '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`);
    const insertItem = db.prepare("INSERT INTO orchestration_v2_projection_turn_items (thread_id, item_id, payload_json) VALUES (?, ?, ?)");
    for (let i = 0; i < 120; i += 1) {
      const otherTid = `codex-thread-${String(i).padStart(3, "0")}`;
      insertThread(db, { tid: otherTid, title: `Unrelated ${i}`, providerInstanceId: "codex" });
      insertProviderThread(db, {
        tid: otherTid,
        ptId: `pt-codex-${i}`,
        nativeId: null,
        provider: "codex",
        driver: "codex",
        providerInstanceId: "codex",
      });
      for (let j = 0; j < 8; j += 1) insertMsg.run(`${otherTid}-msg-${j}`, otherTid, JSON.stringify({ text: filler }));
      insertItem.run(otherTid, `${otherTid}-item`, JSON.stringify({ text: filler }));
    }
    db.close();

    const acpRoot = acpRootFor(stateDir);
    writeTranscript(acpRoot, targetNative, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Raw target prompt</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Target answer." },
    ]);

    const listEvents = runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: dbPath },
    }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    assert.deepEqual(descriptors.map((d) => d.external_id), [`t3code:${targetTid}`]);
    assert.ok(!JSON.stringify(listEvents).includes(sentinel), "unrelated message bodies must never reach the descriptor stream");
    assert.ok(Buffer.byteLength(JSON.stringify(listEvents), "utf8") < 20 * 1024, "descriptor stream must stay small regardless of message volume");

    const readEvents = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: `t3code:${targetTid}`, source_locator: descriptors[0].source_locator },
    }, { homeDir: sandbox });
    const sessions = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.equal(sessions.length, 1, "read_session must only produce the requested thread");
    assert.equal(sessions[0].external_id, `t3code:${targetTid}`);
    assert.equal(sessions[0].turns.length, 1);
    assert.equal(sessions[0].turns[0].user_text, "Target clean prompt");
    assert.ok(!JSON.stringify(readEvents).includes(sentinel));
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: filters native subagent mirror rows but keeps delegate_task threads visible with lineage", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-subthreads-"));
  try {
    const stateDir = path.join(sandbox, "t3-subthread-state");
    mkdirSync(stateDir, { recursive: true });
    const dbPath = path.join(stateDir, "statev2.sqlite");
    const db = createT3CodeDb(dbPath);

    const parentTid = "c1c1c1c1-1111-4111-8111-c1c1c1c1c1c1";
    const parentNative = "d1d1d1d1-1111-4111-8111-d1d1d1d1d1d1";
    const nativeSubagentId = "e1e1e1e1-1111-4111-8111-e1e1e1e1e1e1";
    const mirrorTid = "thread:subagent:0123456789abcdef";
    const mirrorNative = "f1f1f1f1-1111-4111-8111-f1f1f1f1f1f1";
    const delegateTid = "a2a2a2a2-2222-4222-8222-a2a2a2a2a2a2";
    const delegateNative = "b2b2b2b2-2222-4222-8222-b2b2b2b2b2b2";

    insertThread(db, { tid: parentTid, title: "Parent Thread" });
    insertProviderThread(db, { tid: parentTid, ptId: "pt-parent", nativeId: parentNative });
    insertTurn(db, { tid: parentTid, ptId: "pt-parent", nativeId: parentNative });

    insertThread(db, {
      tid: mirrorTid,
      title: "Mirror Subagent Row",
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
      title: "Delegated Worker Thread",
      payload: {
        createdBy: "agent",
        creationSource: "web",
        lineage: { relationshipToParent: "delegate", parentThreadId: parentTid },
      },
    });
    insertProviderThread(db, { tid: delegateTid, ptId: "pt-delegate", nativeId: delegateNative });
    insertTurn(db, { tid: delegateTid, ptId: "pt-delegate", nativeId: delegateNative });
    db.close();

    const acpRoot = acpRootFor(stateDir);
    writeTranscript(acpRoot, parentNative, [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-25T01:00:00Z",
        content: "<USER_REQUEST>Parent prompt</USER_REQUEST>",
      },
      {
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-11-25T01:00:05Z",
        content: "Delegating.",
        tool_calls: [{ name: "invoke_subagent", args: { Role: "Researcher", Prompt: "Check mirror" } }],
      },
    ]);
    const subRegDir = path.join(acpRoot, "brain", parentNative, ".system_generated", "subagents");
    mkdirSync(subRegDir, { recursive: true });
    writeFileSync(path.join(subRegDir, `${nativeSubagentId}.json`), JSON.stringify({
      conversationId: nativeSubagentId,
      subagentDescriptor: { role: "Researcher", typeName: "research" },
      state: "COMPLETED",
      spawnStepIndex: 1,
    }));
    writeTranscript(acpRoot, nativeSubagentId, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:10Z", content: "<USER_REQUEST>Check mirror</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:15Z", content: "Mirror checked." },
    ]);
    writeTranscript(acpRoot, mirrorNative, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Mirror prompt</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Mirror answer." },
    ]);
    writeTranscript(acpRoot, delegateNative, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T02:00:00Z", content: "<USER_REQUEST>Delegated work</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T02:00:05Z", content: "Delegated done." },
    ]);

    const listEvents = runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: dbPath },
    }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    const ids = descriptors.map((d) => d.external_id).sort();
    assert.deepEqual(ids, [
      `t3code:${delegateTid}`,
      `t3code:${parentTid}`,
      `t3code:${parentTid}:subagent:${nativeSubagentId}`,
    ].sort());
    assert.ok(!ids.includes(`t3code:${mirrorTid}`), "native subagent mirror rows must not surface as top-level sessions");

    const parentDesc = descriptors.find((d) => d.external_id === `t3code:${parentTid}`);
    const parentRead = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: parentDesc.external_id, source_locator: parentDesc.source_locator },
    }, { homeDir: sandbox });
    const parentSessions = parentRead
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    const foldedChild = parentSessions.find((s) => s.external_id === `t3code:${parentTid}:subagent:${nativeSubagentId}`);
    assert.ok(foldedChild, "native subagent still folds under the parent session");
    assert.equal(JSON.parse(foldedChild.execution_purpose).parent_external_id, `t3code:${parentTid}`);

    const delegateDesc = descriptors.find((d) => d.external_id === `t3code:${delegateTid}`);
    assert.ok(delegateDesc, "delegate_task thread stays visible");
    const delegateRead = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: delegateDesc.external_id, source_locator: delegateDesc.source_locator },
    }, { homeDir: sandbox });
    const delegateSessions = delegateRead
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session);
    assert.equal(delegateSessions.length, 1);
    const delegated = delegateSessions[0];
    assert.equal(delegated.user_visible, true);
    assert.equal(delegated.execution_origin, "antigravity-t3code");
    const purpose = JSON.parse(delegated.execution_purpose);
    assert.equal(purpose.kind, "delegate_task");
    assert.equal(purpose.parent_external_id, `t3code:${parentTid}`);
    assert.equal(purpose.parent_thread_id, parentTid);
    assert.equal(purpose.relationship_to_parent, "delegate");
    // 五个适配器共享的委派血缘键位：与原生子代理的 execution_purpose 同一套前缀，
    // 任何适配器不得自创命名，否则检索与清理工具无法统一识别。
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

    const mirrorRead = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: `t3code:${mirrorTid}` },
    }, { homeDir: sandbox });
    assert.equal(
      mirrorRead.filter((ev) => ev.type === "item" && ev.item?.kind === "session").length,
      0,
      "mirror row must not be readable as a session",
    );
    assert.ok(mirrorRead.some((ev) => ev.type === "item" && ev.item?.kind === "session_skipped"));
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: corrupt orchestration database degrades silently without blocking native scan", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-degrade-"));
  try {
    const prodUserdata = path.join(sandbox, ".t3", "userdata");
    mkdirSync(prodUserdata, { recursive: true });
    writeFileSync(path.join(prodUserdata, "statev2.sqlite"), "this is definitely not a sqlite database");

    const nativeBrainId = "c3c3c3c3-3333-4333-8333-c3c3c3c3c3c3";
    writeTranscript(path.join(sandbox, ".gemini", "antigravity"), nativeBrainId, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Native survives</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Native ok." },
    ]);

    const events = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" } }, { homeDir: sandbox });
    const ids = events
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item.external_id);
    assert.deepEqual(ids, [nativeBrainId]);
    assert.ok(events.some((ev) => ev.type === "complete"));
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: orders multi-account turns by global runOrdinal and aligns mid-turn steer without duplicating prompts or overwriting system turns", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-run-ordinal-steer-"));
  try {
    const stateDir = path.join(sandbox, "t3-state");
    mkdirSync(stateDir, { recursive: true });
    const dbPath = path.join(stateDir, "statev2.sqlite");
    const db = createT3CodeDb(dbPath);

    const tid = "d4d4d4d4-4444-4444-8444-d4d4d4d4d4d4";
    const nativeA = "e4e4e4e4-4444-4444-8444-e4e4e4e4e4e4";
    const nativeB = "f4f4f4f4-4444-4444-8444-f4f4f4f4f4f4";

    db.prepare("INSERT INTO projection_projects (project_id, title, workspace_root, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
      .run("proj-1", "repo", path.join(sandbox, "repos", "repo"), "2026-12-03T01:00:00Z", "2026-12-03T02:00:00Z");

    insertThread(db, { tid, title: "Multi Account Switch + Steer" });
    insertProviderThread(db, { tid, ptId: "pt-acct-1", nativeId: nativeA, providerInstanceId: "acct-1" });
    insertProviderThread(db, { tid, ptId: "pt-acct-2", nativeId: nativeB, providerInstanceId: "acct-2" });

    // Both provider threads restart ordinal at 1, while global order lives in runId `:ordinal:1..4`
    insertTurn(db, {
      tid, ptId: "pt-acct-1", nativeId: nativeA, ordinal: 1,
      nodeId: `node:run:run:thread:${tid}:ordinal:1`,
      runId: `run:thread:${tid}:ordinal:1`,
      startedAt: "2026-12-03T01:00:00Z", completedAt: "2026-12-03T01:00:10Z",
    });
    insertTurn(db, {
      tid, ptId: "pt-acct-2", nativeId: nativeB, ordinal: 1,
      nodeId: `node:run:run:thread:${tid}:ordinal:2`,
      runId: `run:thread:${tid}:ordinal:2`,
      startedAt: "2026-12-03T01:02:00Z", completedAt: "2026-12-03T01:02:20Z",
    });
    insertTurn(db, {
      tid, ptId: "pt-acct-2", nativeId: nativeB, ordinal: 2,
      nodeId: `node:run:run:thread:${tid}:ordinal:3`,
      runId: `run:thread:${tid}:ordinal:3`,
      startedAt: "2026-12-03T01:05:00Z", completedAt: "2026-12-03T01:05:10Z",
    });

    insertMessage(db, {
      messageId: "m-1", tid, text: "First prompt on acct-1",
      runId: `run:thread:${tid}:ordinal:1`, nodeId: `node:run:run:thread:${tid}:ordinal:1`,
      createdAt: "2026-12-03T01:00:00Z",
    });
    insertMessage(db, {
      messageId: "m-2", tid, text: "Second prompt on acct-2",
      runId: `run:thread:${tid}:ordinal:2`, nodeId: `node:run:run:thread:${tid}:ordinal:2`,
      createdAt: "2026-12-03T01:02:00Z",
    });
    insertMessage(db, {
      messageId: "m-2-steer", tid, text: "Steer mid-turn instruction",
      runId: `run:thread:${tid}:ordinal:2`, nodeId: `node:run:run:thread:${tid}:ordinal:2`,
      createdAt: "2026-12-03T01:03:00Z",
    });
    insertMessage(db, {
      messageId: "m-3", tid, text: "Third prompt on acct-2",
      runId: `run:thread:${tid}:ordinal:3`, nodeId: `node:run:run:thread:${tid}:ordinal:3`,
      createdAt: "2026-12-03T01:05:00Z",
    });
    db.close();

    writeTranscript(acpRootFor(stateDir, "acct-1"), nativeA, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-03T01:00:00Z", content: "<USER_REQUEST>Raw 1</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-03T01:00:05Z", content: "Answer 1." },
    ]);
    writeTranscript(acpRootFor(stateDir, "acct-2"), nativeB, [
      { source: "SYSTEM", type: "SYSTEM_MESSAGE", created_at: "2026-12-03T01:01:50Z", content: "<task-notification><summary>Resumed on acct-2</summary></task-notification>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-03T01:01:55Z", content: "Resume noted." },
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-03T01:02:00Z", content: "<USER_REQUEST>Raw 2</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-03T01:02:10Z", content: "Working." },
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-03T01:03:00Z", content: "<USER_REQUEST>Steer mid-turn instruction</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-03T01:03:10Z", content: "Advising only." },
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-03T01:05:00Z", content: "<USER_REQUEST>Raw 3</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-03T01:05:05Z", content: "Answer 3." },
    ]);

    const readEvents = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: `t3code:${tid}` },
    }, { homeDir: sandbox });
    const sessions = readEvents.filter((ev) => ev.type === "item" && ev.item?.kind === "session").map((ev) => ev.item.session);
    assert.equal(sessions.length, 1);
    const turns = sessions[0].turns;
    assert.deepEqual(
      turns.map((t) => ({ kind: t.prompt_kind ?? "user", text: t.user_text })),
      [
        { kind: "user", text: "First prompt on acct-1" },
        { kind: "system", text: "<task-notification><summary>Resumed on acct-2</summary></task-notification>" },
        { kind: "user", text: "Second prompt on acct-2" },
        { kind: "user", text: "Steer mid-turn instruction" },
        { kind: "user", text: "Third prompt on acct-2" },
      ],
    );
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("T3 Code host: user-forked threads stay standalone visible sessions without parent_external_id and carry lineage in version_token", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-fork-"));
  try {
    const stateDir = path.join(sandbox, "t3-state");
    mkdirSync(stateDir, { recursive: true });
    const dbPath = path.join(stateDir, "statev2.sqlite");
    const db = createT3CodeDb(dbPath);

    const parentTid = "a1111111-1111-4111-8111-111111111111";
    const forkTid = "b2222222-2222-4222-8222-222222222222";
    const plainTid = "c3333333-3333-4333-8333-333333333333";
    const parentNative = "d4444444-4444-4444-8444-444444444441";
    const sharedNative = "d4444444-4444-4444-8444-444444444444";

    db.prepare("INSERT INTO projection_projects (project_id, title, workspace_root, created_at, updated_at) VALUES (?, ?, ?, ?, ?)")
      .run("proj-1", "repo", path.join(sandbox, "repos", "repo"), "2026-12-04T01:00:00Z", "2026-12-05T02:00:00Z");

    insertThread(db, { tid: parentTid, title: "Parent Thread" });
    insertThread(db, {
      tid: forkTid,
      title: "Identical Title",
      payload: {
        createdBy: "user",
        creationSource: "mobile",
        lineage: { relationshipToParent: "fork", parentThreadId: parentTid },
      },
    });
    insertThread(db, {
      tid: plainTid,
      title: "Identical Title",
      payload: { createdBy: "user", creationSource: "mobile" },
    });

    insertProviderThread(db, { tid: parentTid, ptId: `pt-${parentTid}`, nativeId: parentNative });
    insertTurn(db, { tid: parentTid, ptId: `pt-${parentTid}`, nativeId: parentNative, ordinal: 1 });
    insertProviderThread(db, { tid: forkTid, ptId: `pt-${forkTid}`, nativeId: sharedNative });
    insertTurn(db, { tid: forkTid, ptId: `pt-${forkTid}`, nativeId: sharedNative, ordinal: 1 });
    insertProviderThread(db, { tid: plainTid, ptId: `pt-${plainTid}`, nativeId: sharedNative });
    insertTurn(db, { tid: plainTid, ptId: `pt-${plainTid}`, nativeId: sharedNative, ordinal: 2 });
    db.close();

    writeTranscript(acpRootFor(stateDir), parentNative, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-04T01:00:00Z", content: "<USER_REQUEST>Parent question</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-04T01:00:05Z", content: "Parent answer." },
    ]);
    writeTranscript(acpRootFor(stateDir), sharedNative, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-12-04T01:00:00Z", content: "<USER_REQUEST>Forked question</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-12-04T01:00:05Z", content: "Forked answer." },
    ]);

    const listEvents = runAdapter({
      method: "list_sessions",
      source: { kind: "sqlite", location: dbPath },
    }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    const forkDesc = descriptors.find((d) => d.external_id === `t3code:${forkTid}`);
    const plainDesc = descriptors.find((d) => d.external_id === `t3code:${plainTid}`);
    assert.ok(forkDesc && plainDesc);
    assert.notEqual(
      forkDesc.version_token,
      plainDesc.version_token,
      "fork lineage must alter version_token so incremental sync refreshes previously misclassified rows",
    );

    const readEvents = runAdapter({
      method: "read_session",
      source: { kind: "sqlite", location: dbPath },
      params: { session_id: forkDesc.external_id, source_locator: forkDesc.source_locator },
    }, { homeDir: sandbox });
    const forkSession = readEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session")
      .map((ev) => ev.item.session)
      .find((s) => s.external_id === `t3code:${forkTid}`);
    assert.ok(forkSession);
    assert.equal(forkSession.user_visible, true);
    assert.equal(forkSession.execution_origin, "antigravity-t3code");
    assert.equal(forkSession.execution_purpose, null);
    assert.equal(forkSession.source_fingerprint, forkDesc.version_token);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("antigravity T3 host continuation policy changes version_token and source_fingerprint and replays losslessly", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-t3-continuation-"));
  try {
    const stateRoot = path.join(sandbox, ".t3", "userdata");
    mkdirSync(stateRoot, { recursive: true });
    const db = createT3CodeDb(path.join(stateRoot, "statev2.sqlite"));
    const tid = "0f000000-0000-4000-8000-000000000001";
    const nativeId = "0f100000-0000-4000-8000-000000000001";
    insertThread(db, { tid, title: "Antigravity T3 Continuation" });
    insertProviderThread(db, { tid, ptId: `pt-${tid}`, nativeId });
    insertTurn(db, { tid, ptId: `pt-${tid}`, nativeId });
    db.close();

    const acpRoot = acpRootFor(stateRoot, "antigravity");
    writeTranscript(acpRoot, nativeId, [
      { step_index: 0, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>检查构建</USER_REQUEST>" },
      { step_index: 1, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE", created_at: "2026-11-25T01:00:01Z", content: "", thinking: "分析构建步骤" },
      { step_index: 2, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE", created_at: "2026-11-25T01:00:02Z", content: "<USER_REQUEST>继续</USER_REQUEST>" },
      { step_index: 3, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE", created_at: "2026-11-25T01:00:03Z", content: "构建通过。" },
    ]);

    const policyHome = path.join(sandbox, "policy-home");
    const overridePath = path.join(policyHome, "adapter-rules", "turn-continuation.json");
    mkdirSync(path.dirname(overridePath), { recursive: true });
    const options = { homeDir: sandbox, env: { ASSETIWEAVE_HOME: policyHome } };
    const source = { kind: "live", location: "" };
    const readOnce = () => {
      const descriptor = runAdapter({ method: "list_sessions", source, params: {} }, options)
        .filter((event) => event.type === "item" && event.item?.kind === "session_descriptor")
        .map((event) => event.item)
        .find((entry) => entry.external_id === `t3code:${tid}`);
      assert.ok(descriptor);
      const session = runAdapter({
        method: "read_session",
        source,
        params: { session_id: descriptor.external_id, source_locator: descriptor.source_locator },
      }, options)
        .filter((event) => event.type === "item" && event.item?.kind === "session")
        .map((event) => event.item.session)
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
    rmSync(sandbox, { force: true, recursive: true });
  }
});
