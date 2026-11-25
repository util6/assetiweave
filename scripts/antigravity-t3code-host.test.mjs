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
