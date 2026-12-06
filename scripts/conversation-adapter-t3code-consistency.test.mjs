/**
 * @file 跨适配器一致性对拍：五路 T3 Code 宿主（antigravity / codebuddy / claude-code / codex / opencode）
 *      在同一份构造库上黑盒驱动真实适配器入口，验收「零重复认领、已删不入库、import 不被吞、
 *      镜像行不产出顶层会话、delegate_task 语义一致、列表零正文、原生子代理仍折叠」七条跨适配器契约。
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { after, before, test } from "node:test";
import {
  alignCleanUserMessages,
  buildT3CodeDelegatePurpose,
  matchSegmentTurnMeta,
  sortProviderTurns,
  t3CodeLineageVersionParts,
} from "../builtin-assets/adapters/common/t3code-alignment.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const ADAPTER_PATHS = {
  antigravity: path.join(repositoryRoot, "builtin-assets/adapters/antigravity/adapter.mjs"),
  codebuddy: path.join(repositoryRoot, "builtin-assets/adapters/codebuddy/adapter.mjs"),
  "claude-code": path.join(repositoryRoot, "builtin-assets/adapters/claude-code/adapter.mjs"),
  codex: path.join(repositoryRoot, "builtin-assets/adapters/codex/adapter.mjs"),
  opencode: path.join(repositoryRoot, "builtin-assets/adapters/opencode/adapter.mjs"),
};
const ADAPTER_KEYS = Object.keys(ADAPTER_PATHS);
const DELEGATE_PURPOSE_KEYS = [
  "agent_role",
  "delegated_from",
  "kind",
  "parent_external_id",
  "parent_thread_id",
  "parent_turn_index",
  "relationship_to_parent",
  "spawn_anchor",
];
const BODY_SENTINEL = "CROSS_ADAPTER_UNRELATED_BODY_MUST_NEVER_ESCAPE";

const tid = (n) => `10000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
const nid = (n) => `20000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
const ses = (tag) => `ses_${String(tag).padEnd(22, "0")}`;
const sha256 = (text) => createHash("sha256").update(text).digest("hex");

function runAdapter(key, request, homeDir) {
  const result = spawnSync(process.execPath, [ADAPTER_PATHS[key]], {
    input: JSON.stringify(request),
    encoding: "utf8",
    env: { ...process.env, HOME: homeDir },
  });
  assert.equal(result.status, 0, `${key} adapter failed: ${result.stderr || result.stdout}`);
  return {
    raw: result.stdout,
    events: result.stdout.split(/\r?\n/).filter(Boolean).map((line) => JSON.parse(line)),
  };
}

const itemsOf = (events, kind) => events.filter((ev) => ev.type === "item" && ev.item?.kind === kind).map((ev) => ev.item);
const descriptorsOf = (events) => itemsOf(events, "session_descriptor");
const sessionsOf = (events) => itemsOf(events, "session").map((item) => item.session);
const listAll = (key, homeDir) => runAdapter(key, { method: "list_sessions", source: { kind: "live", location: "" }, params: {} }, homeDir);
const readOne = (key, homeDir, externalId) => sessionsOf(runAdapter(key, { method: "read_session", source: { kind: "live", location: "" }, params: { session_id: externalId } }, homeDir).events);

function createT3Db(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE projection_projects (
      project_id TEXT PRIMARY KEY, title TEXT NOT NULL, workspace_root TEXT NOT NULL,
      scripts_json TEXT NOT NULL DEFAULT '[]', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
    );
    CREATE TABLE orchestration_v2_projection_threads (
      thread_id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL,
      default_provider TEXT NOT NULL, runtime_mode TEXT NOT NULL DEFAULT 'full-access',
      interaction_mode TEXT NOT NULL DEFAULT 'default', active_provider_thread_id TEXT,
      created_at TEXT NOT NULL, updated_at TEXT NOT NULL, archived_at TEXT, deleted_at TEXT,
      payload_json TEXT NOT NULL, provider_instance_id TEXT, worktree_path TEXT, fork_run_ids_json TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_threads (
      provider_thread_id TEXT PRIMARY KEY, thread_id TEXT, owner_node_id TEXT, provider TEXT NOT NULL,
      provider_session_id TEXT, status TEXT NOT NULL DEFAULT 'idle', first_run_ordinal INTEGER,
      last_run_ordinal INTEGER, updated_at TEXT NOT NULL, payload_json TEXT NOT NULL,
      driver TEXT, provider_instance_id TEXT
    );
    CREATE TABLE orchestration_v2_projection_provider_turns (
      provider_turn_id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, provider_thread_id TEXT NOT NULL,
      node_id TEXT NOT NULL, run_attempt_id TEXT, ordinal INTEGER NOT NULL, status TEXT NOT NULL,
      started_at TEXT, completed_at TEXT, payload_json TEXT NOT NULL, provider_instance_id TEXT
    );
    CREATE TABLE orchestration_v2_projection_messages (
      message_id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, run_id TEXT, node_id TEXT,
      role TEXT NOT NULL, streaming INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL, payload_json TEXT NOT NULL
    );
  `);
  return db;
}

function insertThread(db, { threadId, title, providerInstanceId, worktreePath, archivedAt = null, deletedAt = null, payload = {}, defaultProvider = "codex" }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_threads
    (thread_id, project_id, title, default_provider, created_at, updated_at, archived_at, deleted_at, payload_json, provider_instance_id, worktree_path)
    VALUES (?, 'proj-1', ?, ?, '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?, ?, ?, ?, ?)`)
    .run(
      threadId,
      title,
      defaultProvider,
      archivedAt,
      deletedAt,
      JSON.stringify({ id: threadId, title, archivedAt, deletedAt, providerInstanceId, worktreePath, ...payload }),
      providerInstanceId ?? null,
      worktreePath ?? null,
    );
}

function insertProviderThread(db, { threadId, ptId, nativeId, provider, driver, instanceId }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_threads
    (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
    VALUES (?, ?, ?, '2026-11-25T02:00:00Z', ?, ?, ?)`)
    .run(
      ptId,
      threadId,
      provider,
      JSON.stringify({ id: ptId, driver, providerInstanceId: instanceId, nativeThreadRef: nativeId ? { driver, nativeId } : null }),
      driver,
      instanceId,
    );
}

const BINDINGS = {
  // 每种驱动的 provider_thread / provider_turn 标识编码各不相同，分别按真实形态构造。
  antigravity: {
    provider: "antigravity", driver: "antigravity", instanceId: "antigravity",
    pt: (t, n) => `provider-thread:provider:antigravity:native-thread:${n}`,
    turn: (t, n, ordinal) => `provider-turn:provider:antigravity:native-turn:${n}:turn:${ordinal}`,
    turnNative: (n, ordinal) => `${n}:turn:${ordinal}`,
    threadNative: (n) => n,
  },
  codebuddy: {
    provider: "acpRegistry", driver: "acpRegistry", instanceId: "workbuddy",
    pt: (t, n) => `provider-thread:provider:acpRegistry:provider-instance:workbuddy:native-thread:${n}`,
    turn: (t, n, ordinal) => `provider-turn:provider:acpRegistry:native-turn:provider-instance:workbuddy:${n}:turn:${ordinal}`,
    turnNative: (n, ordinal) => `provider-instance:workbuddy:${n}:turn:${ordinal}`,
    threadNative: (n) => n,
  },
  "claude-code": {
    provider: "claude", driver: "claude", instanceId: "claude",
    pt: (t, n) => `provider-thread:provider:claude:provider-instance:claude:native-thread:${n}`,
    turn: (t, n, ordinal) => `provider-turn:provider:claude:native-turn:${n}:turn:${ordinal}`,
    turnNative: (n, ordinal) => `${n}:turn:${ordinal}`,
    threadNative: (n) => n,
  },
  codex: {
    provider: "codex", driver: "codex", instanceId: "codex",
    pt: (t, n) => `provider-thread:provider:codex:provider-instance:codex:native-thread:${n}`,
    turn: (t, n, ordinal) => `provider-turn:provider:codex:native-turn:${n}:turn:${ordinal}`,
    turnNative: (n, ordinal) => `${n}:turn:${ordinal}`,
    threadNative: (n) => n,
  },
  opencode: {
    provider: "opencode", driver: "opencode", instanceId: "opencode",
    pt: (t, n) => `provider-thread:provider:opencode:provider-instance:opencode:native-thread:${n}`,
    turn: (t, n, ordinal) => `provider-turn:provider:opencode:native-turn:provider-instance:opencode:${n}:turn:${ordinal}`,
    turnNative: (n, ordinal) => `${n}:turn:${ordinal}`,
    threadNative: (n) => n,
  },
};

function insertBinding(db, key, { threadId, nativeId, ordinal = 1 }) {
  const spec = BINDINGS[key];
  const ptId = spec.pt(threadId, nativeId);
  insertProviderThread(db, {
    threadId,
    ptId,
    nativeId: spec.threadNative(nativeId),
    provider: spec.provider,
    driver: spec.driver,
    instanceId: spec.instanceId,
  });
  db.prepare(`INSERT INTO orchestration_v2_projection_provider_turns
    (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
    VALUES (?, ?, ?, ?, ?, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:00:30Z', ?)`)
    .run(
      spec.turn(threadId, nativeId, ordinal),
      threadId,
      ptId,
      `node:run:run%3Athread%3A${threadId}%3Aordinal%3A${ordinal}:root`,
      ordinal,
      JSON.stringify({
        nativeTurnRef: { driver: spec.driver, nativeId: spec.turnNative(nativeId, ordinal) },
        runId: `run:thread:${threadId}:ordinal:${ordinal}`,
        nodeId: `node:run:run%3Athread%3A${threadId}%3Aordinal%3A${ordinal}:root`,
      }),
    );
  return ptId;
}

function insertUserMessage(db, { threadId, ordinal, text }) {
  db.prepare(`INSERT INTO orchestration_v2_projection_messages
    (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
    VALUES (?, ?, ?, ?, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?)`)
    .run(
      `${threadId}-msg-${ordinal}`,
      threadId,
      `run:thread:${threadId}:ordinal:${ordinal}`,
      `node:run:run%3Athread%3A${threadId}%3Aordinal%3A${ordinal}:root`,
      JSON.stringify({ text, createdBy: "user", creationSource: "web" }),
    );
}

// ---------------------------------------------------------------------------
// 原生存储 fixture 写入器（按各适配器真实落盘形态）
// ---------------------------------------------------------------------------

function writeCockpitInstance(stateRoot, { driverKey, instanceId, platform }) {
  const instanceDir = path.join(stateRoot, "providers", "cockpit", driverKey, instanceId);
  const profileDir = path.join(instanceDir, "profile");
  mkdirSync(profileDir, { recursive: true });
  writeFileSync(path.join(instanceDir, "binding-meta.json"), JSON.stringify({ platform, instanceId }));
  writeFileSync(
    path.join(instanceDir, "launch.cjs"),
    "process.env.WORKBUDDY_CONFIG_DIR = require('node:path').join(__dirname, 'profile');\n",
  );
  return { instanceDir, profileDir, launchPath: path.join(instanceDir, "launch.cjs") };
}

function writeSettings(stateRoot, cockpit) {
  writeFileSync(
    path.join(stateRoot, "settings.json"),
    JSON.stringify({
      providerInstances: {
        codex: { driver: "codex", enabled: true },
        opencode: { driver: "opencode", enabled: true, environment: [] },
        claude: { driver: "claude", enabled: true },
        antigravity: { driver: "antigravity", enabled: true },
        workbuddy: {
          driver: "acpRegistry",
          enabled: true,
          config: { commandPath: "/Applications/WorkBuddy.app/Contents/MacOS/Electron", commandArgs: [cockpit.launchPath], source: "local" },
        },
      },
    }),
  );
}

const cbUser = (text, sessionId, id, cwd) => ({ id, sessionId, timestamp: 1791000000000, type: "message", role: "user", content: [{ type: "input_text", text }], cwd });
const cbAssistant = (text, id, cwd) => ({ id, timestamp: 1791000001000, type: "message", role: "assistant", content: [{ type: "output_text", text }], cwd });

function writeCodebuddySession(profileDir, slug, sessionId, { prompt, cwd, subagentId = null }) {
  const projectDir = path.join(profileDir, "projects", slug);
  mkdirSync(projectDir, { recursive: true });
  const lines = [
    cbUser(prompt, sessionId, `${sessionId}-u`, cwd),
    cbAssistant("ok", `${sessionId}-a`, cwd),
  ];
  writeFileSync(path.join(projectDir, `${sessionId}.jsonl`), lines.map((line) => JSON.stringify(line)).join("\n"));
  if (subagentId) {
    const subDir = path.join(projectDir, sessionId, "subagents");
    mkdirSync(subDir, { recursive: true });
    writeFileSync(
      path.join(subDir, `${subagentId}.jsonl`),
      [
        cbUser("inspect child", subagentId, `${subagentId}-u`, cwd),
        cbAssistant("child done", `${subagentId}-a`, cwd),
      ].map((line) => JSON.stringify(line)).join("\n"),
    );
  }
}

const ccUser = (text, sessionId, cwd = "/project") => ({ type: "user", timestamp: "2026-11-25T01:00:00Z", sessionId, cwd, message: { role: "user", content: [{ type: "text", text }] } });
const ccAssistant = (text, sessionId, content = null, cwd = "/project") => ({
  type: "assistant",
  timestamp: "2026-11-25T01:00:05Z",
  sessionId,
  cwd,
  message: { role: "assistant", model: "claude-sonnet-4", content: content ?? [{ type: "text", text }] },
});

function writeClaudeSession(home, slug, sessionId, { prompt, subagentId = null, toolUseId = null }) {
  const projectDir = path.join(home, ".claude", "projects", slug);
  mkdirSync(projectDir, { recursive: true });
  const rows = [ccUser(prompt, sessionId)];
  if (subagentId && toolUseId) {
    rows.push(ccAssistant("", sessionId, [{ type: "tool_use", id: toolUseId, name: "Agent", input: { description: "Inspect", subagent_type: "Explore" } }]));
    const subDir = path.join(projectDir, sessionId, "subagents");
    mkdirSync(subDir, { recursive: true });
    writeFileSync(
      path.join(subDir, `agent-${subagentId}.jsonl`),
      [ccUser("inspect child", sessionId), ccAssistant("child done", sessionId)].map((row) => JSON.stringify(row)).join("\n"),
    );
    writeFileSync(path.join(subDir, `agent-${subagentId}.meta.json`), JSON.stringify({ agentType: "Explore", description: "Inspect", toolUseId, spawnDepth: 1 }));
  } else {
    rows.push(ccAssistant("ok", sessionId));
  }
  writeFileSync(path.join(projectDir, `${sessionId}.jsonl`), rows.map((row) => JSON.stringify(row)).join("\n"));
}

function writeCodexHome(home, rows, edges = []) {
  const codexHome = path.join(home, ".codex");
  const sessionsDir = path.join(codexHome, "sessions");
  mkdirSync(sessionsDir, { recursive: true });
  const db = new DatabaseSync(path.join(codexHome, "state_5.sqlite"));
  db.exec(`
    CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT, title TEXT, updated_at TEXT, cwd TEXT, source TEXT, thread_source TEXT, model TEXT);
    CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
  `);
  const insertRow = db.prepare("INSERT INTO threads (id, rollout_path, title, updated_at, cwd, source, thread_source, model) VALUES (?, ?, ?, ?, ?, ?, ?, ?)");
  for (const row of rows) {
    const filePath = path.join(sessionsDir, `rollout-2026-11-25T01-00-00-${row.id}.jsonl`);
    writeFileSync(
      filePath,
      [
        { timestamp: "2026-11-25T01:00:00Z", type: "response_item", payload: { type: "message", role: "user", content: [{ type: "input_text", text: row.prompt }] } },
        { timestamp: "2026-11-25T01:00:01Z", type: "response_item", payload: { type: "message", role: "assistant", content: [{ type: "output_text", text: "ok" }] } },
      ].map((line) => JSON.stringify(line)).join("\n"),
    );
    insertRow.run(
      row.id,
      filePath,
      row.title ?? null,
      "2026-11-25T01:00:01Z",
      row.cwd ?? "/project",
      row.source ?? null,
      row.threadSource ?? null,
      null,
    );
  }
  const insertEdge = db.prepare("INSERT INTO thread_spawn_edges VALUES (?, ?)");
  for (const [parent, child] of edges) insertEdge.run(parent, child);
  db.close();
}

function writeOpencodeHome(home, sessions, turns) {
  const dbPath = path.join(home, ".local", "share", "opencode", "opencode.db");
  mkdirSync(path.dirname(dbPath), { recursive: true });
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, title TEXT, project TEXT, updated_at TEXT);
    CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, data TEXT);
    CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, data TEXT);
  `);
  const insertSession = db.prepare("INSERT INTO session (id, project_id, parent_id, title, project, updated_at) VALUES (?, 'p1', ?, ?, ?, '2026-11-25T02:00:00Z')");
  for (const s of sessions) insertSession.run(s.id, s.parentId ?? null, s.title, s.project);
  for (const t of turns) {
    const userId = `${t.sessionId}-user-${t.suffix}`;
    const assistantId = `${t.sessionId}-assistant-${t.suffix}`;
    db.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run(userId, t.sessionId, JSON.stringify({ role: "user", time: { created: "2026-11-25T01:00:00Z" } }));
    db.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run(`${userId}-part`, userId, t.sessionId, JSON.stringify({ type: "text", text: t.userText }));
    db.prepare("INSERT INTO message (id, session_id, data) VALUES (?, ?, ?)").run(assistantId, t.sessionId, JSON.stringify({ role: "assistant", time: { created: "2026-11-25T01:00:01Z" } }));
    db.prepare("INSERT INTO part (id, message_id, session_id, data) VALUES (?, ?, ?, ?)").run(`${assistantId}-part`, assistantId, t.sessionId, JSON.stringify({ type: "text", text: "ok" }));
  }
  db.close();
}

function writeAgTranscript(root, sessionId, prompt) {
  const logsDir = path.join(root, "brain", sessionId, ".system_generated", "logs");
  mkdirSync(logsDir, { recursive: true });
  writeFileSync(
    path.join(logsDir, "transcript_full.jsonl"),
    [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: `<USER_REQUEST>${prompt}</USER_REQUEST>` },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "ok" },
    ].map((step) => JSON.stringify(step)).join("\n"),
  );
}

// ---------------------------------------------------------------------------
// 同一份 fixture：五驱动 × (普通多段线程 / 已删线程 / import 线程 / 镜像行 / delegate 线程)
// ---------------------------------------------------------------------------

const fixture = { sandbox: null, home: null, ids: {}, native: {}, descriptors: {}, listRaw: {} };

before(() => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "conv-adapter-t3-consistency-"));
  fixture.sandbox = sandbox;
  fixture.home = sandbox;
  const stateRoot = path.join(sandbox, ".t3", "userdata");
  const repo = path.join(sandbox, "repos", "demo-app");
  mkdirSync(stateRoot, { recursive: true });
  mkdirSync(repo, { recursive: true });

  const cockpit = writeCockpitInstance(stateRoot, { driverKey: "workbuddy", instanceId: "workbuddy", platform: "workbuddy" });
  writeSettings(stateRoot, cockpit);
  const db = createT3Db(path.join(stateRoot, "statev2.sqlite"));
  db.prepare("INSERT INTO projection_projects VALUES ('proj-1', 'demo-app', ?, '[]', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', NULL)").run(repo);

  const agAcpRoot = path.join(stateRoot, "providers", "antigravity", sha256("antigravity"), "antigravity-acp");
  const claudeHome = path.join(sandbox, ".claude");
  const codexRows = [];
  const codexEdges = [];
  const opencodeSessions = [];
  const opencodeTurns = [];
  const codebuddySessions = [];

  const plan = {
    antigravity: { offset: 1, inst: "antigravity", native: (i) => nid(100 + i) },
    codebuddy: { offset: 11, inst: "workbuddy", native: (i) => nid(200 + i) },
    "claude-code": { offset: 21, inst: "claude", native: (i) => nid(300 + i) },
    codex: { offset: 31, inst: "codex", native: (i) => nid(400 + i) },
    opencode: { offset: 41, inst: "opencode", native: (i) => ses(`40222${i}`) },
  };

  for (const key of ADAPTER_KEYS) {
    const { offset, native } = plan[key];
    const normalTid = tid(offset);
    const deletedTid = tid(offset + 1);
    const importTid = `import:${key}:${native(3)}`;
    const mirrorTid = `thread:subagent:${sha256(key).slice(0, 16)}`;
    const delegateTid = tid(offset + 2);
    fixture.ids[key] = { normal: normalTid, deleted: deletedTid, import: importTid, mirror: mirrorTid, delegate: delegateTid };
    fixture.native[key] = { seg1: native(0), seg2: native(1), delegate: native(2), import: native(3), sub: native(4) };

    // 普通线程：两段原生会话 + 一个原生子代理
    insertThread(db, { threadId: normalTid, title: `Normal ${key} thread`, providerInstanceId: plan[key].inst, worktreePath: repo });
    insertBinding(db, key, { threadId: normalTid, nativeId: fixture.native[key].seg1, ordinal: 1 });
    insertBinding(db, key, { threadId: normalTid, nativeId: fixture.native[key].seg2, ordinal: 2 });
    insertUserMessage(db, { threadId: normalTid, ordinal: 1, text: `Clean ${key} prompt` });

    // 已删除线程：T3 侧不得再产出；原生文件刻意不留，避免误判来源
    insertThread(db, { threadId: deletedTid, title: `Deleted ${key} thread`, providerInstanceId: plan[key].inst, worktreePath: repo, deletedAt: "2026-11-25T03:00:00Z" });
    insertBinding(db, key, { threadId: deletedTid, nativeId: native(5), ordinal: 1 });

    // 外部回导：底层原生历史必须继续以原生会话出现
    insertThread(db, {
      threadId: importTid,
      title: `Imported ${key} history`,
      providerInstanceId: plan[key].inst,
      worktreePath: repo,
      payload: { createdBy: "system", creationSource: "server", historyOrigin: "v1_import" },
    });
    insertBinding(db, key, { threadId: importTid, nativeId: fixture.native[key].import, ordinal: 1 });

    // 原生子代理镜像投影行：不得产出顶层会话
    insertThread(db, {
      threadId: mirrorTid,
      title: `Mirror ${key} subagent`,
      providerInstanceId: plan[key].inst,
      worktreePath: repo,
      payload: {
        createdBy: "agent",
        creationSource: "provider",
        lineage: { relationshipToParent: "subagent", parentThreadId: normalTid },
      },
    });
    insertBinding(db, key, { threadId: mirrorTid, nativeId: native(6), ordinal: 1 });

    // delegate_task 委派线程：五者都必须产出且带同一套血缘键
    insertThread(db, {
      threadId: delegateTid,
      title: `Delegated ${key} worker`,
      providerInstanceId: plan[key].inst,
      worktreePath: repo,
      payload: {
        createdBy: "agent",
        creationSource: "web",
        lineage: { relationshipToParent: "subagent", parentThreadId: normalTid, delegatedFrom: "agent:orchestrator" },
      },
    });
    insertBinding(db, key, { threadId: delegateTid, nativeId: fixture.native[key].delegate, ordinal: 1 });
    insertUserMessage(db, { threadId: delegateTid, ordinal: 1, text: `Delegated ${key} prompt` });

    // 各驱动原生存储
    if (key === "antigravity") {
      writeAgTranscript(agAcpRoot, fixture.native[key].seg1, `Raw ${key} seg1`);
      writeAgTranscript(agAcpRoot, fixture.native[key].seg2, `Raw ${key} seg2`);
      writeAgTranscript(agAcpRoot, fixture.native[key].delegate, `Raw ${key} delegate`);
      writeAgTranscript(agAcpRoot, fixture.native[key].sub, `Raw ${key} sub`);
      const regDir = path.join(agAcpRoot, "brain", fixture.native[key].seg1, ".system_generated", "subagents");
      mkdirSync(regDir, { recursive: true });
      writeFileSync(path.join(regDir, `${fixture.native[key].sub}.json`), JSON.stringify({
        conversationId: fixture.native[key].sub,
        subagentDescriptor: { role: "Researcher", typeName: "research" },
        state: "COMPLETED",
        spawnStepIndex: 1,
      }));
      // import 基座留在原生 antigravity 目录，证明回导不吞原生历史
      writeAgTranscript(path.join(sandbox, ".gemini", "antigravity"), fixture.native[key].import, `Raw ${key} imported`);
    }
    if (key === "codebuddy") {
      for (const [idx, name] of [[0, "seg1"], [1, "seg2"], [2, "delegate"]]) {
        codebuddySessions.push({ profileDir: cockpit.profileDir, slug: "cb-project", sessionId: fixture.native[key][name], prompt: `Raw ${key} ${name}`, cwd: repo, subagentId: idx === 0 ? fixture.native[key].sub : null });
      }
      // import 基座在原生 ~/.codebuddy 目录
      codebuddySessions.push({ profileDir: path.join(sandbox, ".codebuddy"), slug: "cb-native", sessionId: fixture.native[key].import, prompt: `Raw ${key} imported`, cwd: repo });
    }
    if (key === "claude-code") {
      writeClaudeSession(sandbox, "cc-project", fixture.native[key].seg1, { prompt: `Raw ${key} seg1`, subagentId: fixture.native[key].sub, toolUseId: "toolu_agent_1" });
      writeClaudeSession(sandbox, "cc-project", fixture.native[key].seg2, { prompt: `Raw ${key} seg2` });
      writeClaudeSession(sandbox, "cc-project", fixture.native[key].delegate, { prompt: `Raw ${key} delegate` });
      writeClaudeSession(sandbox, "cc-project", fixture.native[key].import, { prompt: `Raw ${key} imported` });
    }
    if (key === "codex") {
      for (const name of ["seg1", "seg2", "delegate", "import"]) {
        codexRows.push({ id: fixture.native[key][name], prompt: `Raw ${key} ${name}`, cwd: repo });
      }
      codexRows.push({ id: fixture.native[key].sub, prompt: `Raw ${key} sub`, cwd: repo, threadSource: "subagent" });
      codexEdges.push([fixture.native[key].seg1, fixture.native[key].sub]);
    }
    if (key === "opencode") {
      opencodeSessions.push({ id: fixture.native[key].seg1, title: `Raw ${key} seg1`, project: repo });
      opencodeSessions.push({ id: fixture.native[key].seg2, title: `Raw ${key} seg2`, project: repo });
      opencodeSessions.push({ id: fixture.native[key].delegate, title: `Raw ${key} delegate`, project: repo });
      opencodeSessions.push({ id: fixture.native[key].import, title: `Raw ${key} imported`, project: repo });
      opencodeSessions.push({ id: fixture.native[key].sub, title: `Raw ${key} sub`, project: repo, parentId: fixture.native[key].seg1 });
      for (const name of ["seg1", "seg2", "delegate", "import", "sub"]) {
        opencodeTurns.push({ sessionId: fixture.native[key][name], suffix: "1", userText: `Raw ${key} ${name}` });
      }
    }
  }

  // 低内存契约：大量无关线程的长正文（唯一哨兵），任何列表输出都不得包含
  const fillerBody = `${BODY_SENTINEL} ${"x".repeat(200 * 1024)}`;
  for (let i = 0; i < 6; i += 1) {
    const fillerTid = tid(90 + i);
    insertThread(db, { threadId: fillerTid, title: `Unrelated ${i}`, providerInstanceId: "codex", worktreePath: repo });
    insertBinding(db, "codex", { threadId: fillerTid, nativeId: nid(900 + i), ordinal: 1 });
    for (let j = 1; j <= 2; j += 1) {
      insertUserMessage(db, { threadId: fillerTid, ordinal: j, text: fillerBody });
    }
  }
  db.close();

  for (const s of codebuddySessions) writeCodebuddySession(s.profileDir, s.slug, s.sessionId, s);
  writeCodexHome(sandbox, codexRows, codexEdges);
  writeOpencodeHome(sandbox, opencodeSessions, opencodeTurns);

  for (const key of ADAPTER_KEYS) {
    const listed = listAll(key, sandbox);
    fixture.descriptors[key] = descriptorsOf(listed.events);
    fixture.listRaw[key] = listed.raw;
  }
});

after(() => {
  if (fixture.sandbox) rmSync(fixture.sandbox, { force: true, recursive: true });
});

const idSet = (key) => new Set(fixture.descriptors[key].map((d) => d.external_id));

test("fixture 自证：五路原生存储与长正文都确实落盘，断言不会空转", () => {
  const stateRoot = path.join(fixture.home, ".t3", "userdata");
  const t3db = new DatabaseSync(path.join(stateRoot, "statev2.sqlite"));
  const huge = t3db
    .prepare("SELECT COUNT(*) AS n, MAX(LENGTH(payload_json)) AS longest FROM orchestration_v2_projection_messages WHERE payload_json LIKE ?")
    .get(`%${BODY_SENTINEL}%`);
  t3db.close();
  assert.ok(huge.n >= 6, "构造库必须真的包含带哨兵的无关正文");
  assert.ok(huge.longest > 200 * 1024, "无关正文必须达到 200KB 量级");

  const antigravitySeg1 = path.join(stateRoot, "providers", "antigravity", sha256("antigravity"), "antigravity-acp", "brain", fixture.native.antigravity.seg1, ".system_generated", "logs", "transcript_full.jsonl");
  assert.ok(existsSync(antigravitySeg1), "antigravity acp transcript 必须存在");
  const codebuddySeg1 = path.join(stateRoot, "providers", "cockpit", "workbuddy", "workbuddy", "profile", "projects", "cb-project", `${fixture.native.codebuddy.seg1}.jsonl`);
  assert.ok(existsSync(codebuddySeg1), "codebuddy profile JSONL 必须存在");
  assert.ok(existsSync(path.join(fixture.home, ".claude", "projects", "cc-project", `${fixture.native["claude-code"].seg1}.jsonl`)), "claude-code JSONL 必须存在");

  const codexDb = new DatabaseSync(path.join(fixture.home, ".codex", "state_5.sqlite"), { readOnly: true });
  const codexRow = codexDb.prepare("SELECT COUNT(*) AS n FROM threads WHERE id = ?").get(fixture.native.codex.seg1);
  codexDb.close();
  assert.equal(codexRow.n, 1, "codex 原生 state_5.sqlite 必须真的有该线程行");

  const opencodeDb = new DatabaseSync(path.join(fixture.home, ".local", "share", "opencode", "opencode.db"), { readOnly: true });
  const opencodeRow = opencodeDb.prepare("SELECT COUNT(*) AS n FROM session WHERE id = ?").get(fixture.native.opencode.seg1);
  opencodeDb.close();
  assert.equal(opencodeRow.n, 1, "opencode 原生库必须真的有该会话行");
});

// ---------------------------------------------------------------------------

test("五个适配器在同一份 T3 fixture 上产出同一批 t3code:<threadId> 顶层会话，且不重复", () => {
  for (const key of ADAPTER_KEYS) {
    const ids = fixture.descriptors[key].map((d) => d.external_id);
    assert.equal(new Set(ids).size, ids.length, `${key}: 描述符 external_id 不得重复`);
    assert.ok(idSet(key).has(`t3code:${fixture.ids[key].normal}`), `${key}: 普通线程必须产出 t3code:<threadId>`);
    assert.ok(idSet(key).has(`t3code:${fixture.ids[key].delegate}`), `${key}: delegate 线程必须产出 t3code:<threadId>`);
  }
});

test("零重复认领：T3 已缝合的原生会话绝不再以裸原生 ID 单独出现", () => {
  for (const key of ADAPTER_KEYS) {
    const ids = idSet(key);
    for (const segment of ["seg1", "seg2", "delegate"]) {
      const nativeId = fixture.native[key][segment];
      assert.ok(!ids.has(nativeId), `${key}: 被 T3 认领的原生会话 ${segment} 不得单独出现`);
      assert.ok(ids.has(`t3code:${fixture.ids[key].normal}`), `${key}: 认领必须伴生 stitched 会话`);
    }
  }
});

test("已删不入库：五个适配器的列表都不含已删除线程的 external_id", () => {
  for (const key of ADAPTER_KEYS) {
    assert.ok(!idSet(key).has(`t3code:${fixture.ids[key].deleted}`), `${key}: 已删除线程不得出现在列表里`);
    assert.ok(!fixture.listRaw[key].includes(fixture.ids[key].deleted), `${key}: 已删除线程 ID 不得泄漏到任何事件`);
  }
});

test("import:* 不被吞：外部回导线程的底层原生历史仍以原生会话出现", () => {
  for (const key of ADAPTER_KEYS) {
    assert.ok(idSet(key).has(fixture.native[key].import), `${key}: import 基座原生会话必须继续可见`);
  }
});

test("镜像行不产出顶层会话：thread:subagent:* 不出现在任何适配器的描述符里", () => {
  for (const key of ADAPTER_KEYS) {
    const leaked = fixture.descriptors[key].filter((d) => d.external_id.includes("thread:subagent:"));
    assert.deepEqual(leaked, [], `${key}: 原生子代理镜像行不得产出顶层描述符`);
  }
});

test("delegate_task 语义一致：五者都可见且 execution_purpose 键集合与取值完全相同", () => {
  const purposes = {};
  for (const key of ADAPTER_KEYS) {
    const sessions = readOne(key, fixture.home, `t3code:${fixture.ids[key].delegate}`);
    const delegated = sessions.find((session) => session.external_id === `t3code:${fixture.ids[key].delegate}`);
    assert.ok(delegated, `${key}: delegate_task 线程必须可读`);
    assert.equal(delegated.user_visible, true, `${key}: delegate_task 线程必须用户可见`);
    const purpose = JSON.parse(delegated.execution_purpose);
    assert.deepEqual(Object.keys(purpose).sort(), DELEGATE_PURPOSE_KEYS, `${key}: execution_purpose 键集合必须与其他适配器一致`);
    purposes[key] = purpose;
  }
  const reference = purposes[ADAPTER_KEYS[0]];
  assert.deepEqual(reference, {
    kind: "delegate_task",
    parent_external_id: `t3code:${fixture.ids[ADAPTER_KEYS[0]].normal}`,
    parent_turn_index: null,
    agent_role: null,
    spawn_anchor: null,
    delegated_from: "agent:orchestrator",
    parent_thread_id: fixture.ids[ADAPTER_KEYS[0]].normal,
    relationship_to_parent: "subagent",
  });
  for (const key of ADAPTER_KEYS.slice(1)) {
    const expected = {
      ...reference,
      parent_external_id: `t3code:${fixture.ids[key].normal}`,
      parent_thread_id: fixture.ids[key].normal,
    };
    assert.deepEqual(purposes[key], expected, `${key}: delegate_task 血缘取值必须与其他适配器逐字段一致`);
  }
});

test("低内存契约：列表阶段不把无关线程正文带进内存，且仍产出目标线程", () => {
  for (const key of ADAPTER_KEYS) {
    assert.ok(!fixture.listRaw[key].includes(BODY_SENTINEL), `${key}: 列表事件流不得包含无关正文`);
    assert.ok(fixture.listRaw[key].length < 256 * 1024, `${key}: 列表输出体积不得随正文膨胀`);
    assert.ok(fixture.descriptors[key].some((d) => d.external_id === `t3code:${fixture.ids[key].normal}`), `${key}: 列表仍须产出目标线程`);
  }
});

test("子代理仍折叠在父会话下：镜像行过滤不影响原生子代理树", () => {
  for (const key of ADAPTER_KEYS) {
    const childId = `t3code:${fixture.ids[key].normal}:subagent:${fixture.native[key].sub}`;
    assert.ok(idSet(key).has(childId), `${key}: 原生子代理必须以 t3code:<tid>:subagent:<child> 折叠在父会话命名空间`);
    const parentSessions = readOne(key, fixture.home, `t3code:${fixture.ids[key].normal}`);
    assert.ok(parentSessions.some((session) => session.external_id === childId), `${key}: 读取父会话时必须带出折叠的子代理`);
    const child = parentSessions.find((session) => session.external_id === childId);
    assert.equal(child.user_visible, false, `${key}: 折叠的原生子代理不得顶层可见`);
  }
});

test("T3 共享对齐契约：全局 runOrdinal 排序、禁回落 turnMeta[0]、系统轮免覆写与 DB 原话单次消费", () => {
  const sorted = sortProviderTurns([
    { ordinal: 1, runId: "run:thread:t1:ordinal:3", startedAt: "2026-12-03T01:03:00Z", nativeSessionId: "seg-b" },
    { ordinal: 1, runId: "run:thread:t1:ordinal:1", startedAt: "2026-12-03T01:01:00Z", nativeSessionId: "seg-a" },
    { ordinal: 2, runId: "run:thread:t1:ordinal:2", startedAt: "2026-12-03T01:02:00Z", nativeSessionId: "seg-a" },
  ]);
  assert.deepEqual(sorted.map((t) => t.runId), [
    "run:thread:t1:ordinal:1",
    "run:thread:t1:ordinal:2",
    "run:thread:t1:ordinal:3",
  ]);

  const turns = [
    { prompt_kind: "system", user_text: "<task-notification>bg</task-notification>", started_at: "2026-12-03T01:00:30Z" },
    { user_text: "raw-0", started_at: "2026-12-03T01:01:00Z" },
    { user_text: "<user_request>Steer inline</user_request>", started_at: "2026-12-03T01:01:30Z" },
    { user_text: "raw-extra-unmatched", started_at: "2026-12-03T01:02:00Z" },
  ];
  const metas = [
    { runId: "run:1", nodeId: "node:1", startedAt: "2026-12-03T01:01:00Z" },
    { runId: "run:2", nodeId: "node:2", startedAt: "2026-12-03T01:02:00Z" },
  ];
  const alignedMeta = matchSegmentTurnMeta(turns, metas);
  assert.equal(alignedMeta[0], null, "system turn must never bind provider_turn meta");
  assert.equal(alignedMeta[1]?.runId, "run:1");
  assert.equal(alignedMeta[2], null, "steer turn must not inherit turnMeta[0] or shift next turn");
  assert.equal(alignedMeta[3]?.runId, "run:2");

  const matched = alignCleanUserMessages(turns, alignedMeta, [
    { runId: "run:1", nodeId: "node:1", text: "Clean prompt 1" },
    { runId: "run:1", nodeId: "node:1", text: "Steer inline" },
  ]);
  assert.equal(turns[0].user_text, "<task-notification>bg</task-notification>");
  assert.equal(turns[1].user_text, "Clean prompt 1");
  assert.equal(turns[2].user_text, "Steer inline");
  assert.equal(turns[3].user_text, "raw-extra-unmatched", "consumed DB message must never duplicate onto extra turn");
  assert.deepEqual([...matched].sort((a, b) => a - b), [1, 2]);

  assert.equal(
    buildT3CodeDelegatePurpose(
      {
        parentThreadId: "parent-1",
        delegatedFrom: null,
        relationshipToParent: "fork",
        creationSource: "mobile",
      },
      (id) => `t3code:${id}`,
    ),
    null,
    "user-forked T3 threads must never emit parent_external_id or delegate_task metadata",
  );
  assert.deepEqual(
    t3CodeLineageVersionParts({
      parentThreadId: "parent-1",
      delegatedFrom: null,
      relationshipToParent: "fork",
    }),
    ["lineage:fork:parent-1:"],
  );
  assert.deepEqual(t3CodeLineageVersionParts(null), []);
});
