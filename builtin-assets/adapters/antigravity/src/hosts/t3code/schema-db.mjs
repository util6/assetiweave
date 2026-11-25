import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, getHomeDir, isUuidDir } from "../../lib/paths.mjs";
import { listTables, queryAll, tableColumns } from "../../lib/sqlite.mjs";
import { firstNonEmptyString } from "../../lib/protocol.mjs";

function parseJsonSafe(raw) {
  if (typeof raw !== "string" || !raw.trim()) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

function extractUuidFromText(text) {
  if (typeof text !== "string") return null;
  const decoded = (() => {
    try {
      return decodeURIComponent(text);
    } catch {
      return text;
    }
  })();
  const match = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})(?::turn:(\d+))?$/i);
  if (match && isUuidDir(match[1])) {
    return {
      uuid: match[1].toLowerCase(),
      turnNumber: match[2] ? parseInt(match[2], 10) : null,
    };
  }
  const threadMatch = decoded.match(/native-thread:([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i);
  if (threadMatch && isUuidDir(threadMatch[1])) {
    return { uuid: threadMatch[1].toLowerCase(), turnNumber: null };
  }
  const turnMatch = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}):turn:(\d+)/i);
  if (turnMatch && isUuidDir(turnMatch[1])) {
    return { uuid: turnMatch[1].toLowerCase(), turnNumber: parseInt(turnMatch[2], 10) };
  }
  return null;
}

function extractProviderInstanceFromId(rawId) {
  if (typeof rawId !== "string") return null;
  const decoded = (() => {
    try {
      return decodeURIComponent(rawId);
    } catch {
      return rawId;
    }
  })();
  const match = decoded.match(/provider-instance:([^:]+):/i);
  return match?.[1]?.trim() || null;
}

function extractRunIdFromTurn(row, payload) {
  const candidates = [payload?.runId, row?.run_id, payload?.runAttemptId, row?.run_attempt_id, payload?.nodeId, row?.node_id];
  for (const candidate of candidates) {
    if (typeof candidate !== "string") continue;
    const decoded = (() => {
      try {
        return decodeURIComponent(candidate);
      } catch {
        return candidate;
      }
    })();
    const match = decoded.match(/(run:thread:[^:]+:ordinal:\d+)/);
    if (match) return match[1];
  }
  return null;
}

function buildSelectColumns(available, wanted) {
  return wanted.filter((col) => available.has(col)).join(", ");
}

function readV2OrchestrationData(dbPath, tables) {
  const threadCols = tableColumns(dbPath, "orchestration_v2_projection_threads");
  const selectThreadCols = buildSelectColumns(threadCols, [
    "thread_id", "project_id", "title", "default_provider", "runtime_mode",
    "interaction_mode", "active_provider_thread_id", "created_at", "updated_at",
    "archived_at", "deleted_at", "payload_json", "provider_instance_id", "worktree_path",
  ]);
  if (!selectThreadCols) return null;

  const whereDeleted = threadCols.has("deleted_at") ? "WHERE deleted_at IS NULL" : "";
  const threadRows = queryAll(
    dbPath,
    `SELECT ${selectThreadCols} FROM orchestration_v2_projection_threads ${whereDeleted};`,
  );

  const projectMap = new Map();
  if (tables.has("projection_projects")) {
    const projCols = tableColumns(dbPath, "projection_projects");
    const selectProjCols = buildSelectColumns(projCols, ["project_id", "title", "workspace_root", "deleted_at"]);
    if (selectProjCols) {
      for (const row of queryAll(dbPath, `SELECT ${selectProjCols} FROM projection_projects;`)) {
        if (row?.project_id) projectMap.set(row.project_id, row);
      }
    }
  }

  const providerThreadMap = new Map();
  const providerThreadsByThread = new Map();
  if (tables.has("orchestration_v2_projection_provider_threads")) {
    const ptCols = tableColumns(dbPath, "orchestration_v2_projection_provider_threads");
    const selectPt = buildSelectColumns(ptCols, [
      "provider_thread_id", "thread_id", "provider", "driver",
      "provider_instance_id", "provider_session_id", "updated_at", "payload_json",
    ]);
    if (selectPt) {
      for (const row of queryAll(dbPath, `SELECT ${selectPt} FROM orchestration_v2_projection_provider_threads;`)) {
        const payload = parseJsonSafe(row.payload_json);
        const info = {
          providerThreadId: row.provider_thread_id,
          threadId: row.thread_id || payload?.appThreadId || null,
          provider: row.provider || payload?.driver || null,
          driver: row.driver || payload?.driver || null,
          providerInstanceId: firstNonEmptyString(row.provider_instance_id, payload?.providerInstanceId),
          nativeId: firstNonEmptyString(payload?.nativeThreadRef?.nativeId),
          createdAt: payload?.createdAt ?? null,
          updatedAt: row.updated_at ?? payload?.updatedAt ?? null,
        };
        if (info.providerThreadId) providerThreadMap.set(info.providerThreadId, info);
        if (info.threadId) {
          const list = providerThreadsByThread.get(info.threadId) ?? [];
          list.push(info);
          providerThreadsByThread.set(info.threadId, list);
        }
      }
    }
  }

  const providerSessionCwds = new Map();
  if (tables.has("orchestration_v2_projection_provider_sessions")) {
    const psCols = tableColumns(dbPath, "orchestration_v2_projection_provider_sessions");
    const selectPs = buildSelectColumns(psCols, ["thread_id", "provider", "driver", "payload_json"]);
    if (selectPs) {
      for (const row of queryAll(dbPath, `SELECT ${selectPs} FROM orchestration_v2_projection_provider_sessions;`)) {
        const payload = parseJsonSafe(row.payload_json);
        const cwd = firstNonEmptyString(payload?.cwd);
        if (row.thread_id && cwd && !providerSessionCwds.has(row.thread_id)) {
          providerSessionCwds.set(row.thread_id, cwd);
        }
      }
    }
  }

  const turnsByThread = new Map();
  const otherProvidersByThread = new Set();
  if (tables.has("orchestration_v2_projection_provider_turns")) {
    const turnCols = tableColumns(dbPath, "orchestration_v2_projection_provider_turns");
    const selectTurnCols = buildSelectColumns(turnCols, [
      "provider_turn_id", "thread_id", "provider_thread_id", "node_id",
      "run_attempt_id", "ordinal", "status", "started_at", "completed_at", "payload_json",
    ]);
    if (selectTurnCols) {
      const orderClause = turnCols.has("ordinal") ? "ORDER BY ordinal ASC, started_at ASC" : "";
      for (const row of queryAll(dbPath, `SELECT ${selectTurnCols} FROM orchestration_v2_projection_provider_turns ${orderClause};`)) {
        const payload = parseJsonSafe(row.payload_json);
        const pt = providerThreadMap.get(row.provider_thread_id);
        const driver = firstNonEmptyString(
          payload?.nativeTurnRef?.driver,
          pt?.driver,
          pt?.provider,
        );
        const isAntigravity = driver === "antigravity"
          || String(row.provider_turn_id ?? "").includes(":provider:antigravity:")
          || String(row.provider_thread_id ?? "").includes(":provider:antigravity:");

        if (!isAntigravity) {
          if (row.thread_id) otherProvidersByThread.add(row.thread_id);
          continue;
        }

        const extracted = extractUuidFromText(payload?.nativeTurnRef?.nativeId)
          || extractUuidFromText(row.provider_turn_id)
          || extractUuidFromText(pt?.nativeId)
          || extractUuidFromText(row.provider_thread_id);
        if (!extracted?.uuid) continue;

        const providerInstanceId = firstNonEmptyString(
          pt?.providerInstanceId,
          extractProviderInstanceFromId(row.provider_turn_id),
          extractProviderInstanceFromId(row.provider_thread_id),
        );

        const list = turnsByThread.get(row.thread_id) ?? [];
        list.push({
          ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
          nativeSessionId: extracted.uuid,
          nativeTurnNumber: extracted.turnNumber,
          providerInstanceId,
          nodeId: row.node_id ?? payload?.nodeId ?? null,
          runId: extractRunIdFromTurn(row, payload),
          startedAt: row.started_at ?? payload?.startedAt ?? null,
          completedAt: row.completed_at ?? payload?.completedAt ?? null,
        });
        turnsByThread.set(row.thread_id, list);
      }
    }
  }

  if (tables.has("orchestration_v2_projection_runs")) {
    const runCols = tableColumns(dbPath, "orchestration_v2_projection_runs");
    const selectRunCols = buildSelectColumns(runCols, ["thread_id", "provider"]);
    if (selectRunCols) {
      for (const row of queryAll(dbPath, `SELECT ${selectRunCols} FROM orchestration_v2_projection_runs;`)) {
        if (row.thread_id && row.provider && row.provider !== "antigravity") {
          otherProvidersByThread.add(row.thread_id);
        }
      }
    }
  }

  const userMessagesByThread = new Map();
  if (tables.has("orchestration_v2_projection_messages")) {
    const msgCols = tableColumns(dbPath, "orchestration_v2_projection_messages");
    const selectMsgCols = buildSelectColumns(msgCols, [
      "message_id", "thread_id", "run_id", "node_id", "role", "text", "created_at", "payload_json",
    ]);
    if (selectMsgCols) {
      const whereRole = msgCols.has("role") ? "WHERE role = 'user'" : "";
      const orderMsg = msgCols.has("created_at") ? "ORDER BY created_at ASC, message_id ASC" : "";
      for (const row of queryAll(dbPath, `SELECT ${selectMsgCols} FROM orchestration_v2_projection_messages ${whereRole} ${orderMsg};`)) {
        if (row.role && row.role !== "user") continue;
        const payload = parseJsonSafe(row.payload_json);
        const text = firstNonEmptyString(row.text, payload?.text);
        if (!row.thread_id || !text) continue;
        const list = userMessagesByThread.get(row.thread_id) ?? [];
        list.push({
          messageId: row.message_id,
          runId: firstNonEmptyString(row.run_id, payload?.runId),
          nodeId: firstNonEmptyString(row.node_id, payload?.nodeId),
          text,
          createdAt: row.created_at ?? payload?.createdAt ?? null,
        });
        userMessagesByThread.set(row.thread_id, list);
      }
    }
  }

  const threads = [];
  for (const row of threadRows) {
    const payload = parseJsonSafe(row.payload_json);
    if (row.deleted_at || payload?.deletedAt) continue;

    const project = projectMap.get(row.project_id);
    const ptList = providerThreadsByThread.get(row.thread_id) ?? [];
    const agProviderThreads = ptList.filter(
      (pt) => pt.provider === "antigravity" || pt.driver === "antigravity",
    );
    const agTurns = turnsByThread.get(row.thread_id) ?? [];

    if (agTurns.length === 0) {
      for (const pt of agProviderThreads) {
        const extracted = extractUuidFromText(pt.nativeId) || extractUuidFromText(pt.providerThreadId);
        if (extracted?.uuid) {
          agTurns.push({
            ordinal: agTurns.length + 1,
            nativeSessionId: extracted.uuid,
            nativeTurnNumber: extracted.turnNumber,
            providerInstanceId: pt.providerInstanceId,
            nodeId: null,
            runId: null,
            startedAt: pt.createdAt,
            completedAt: pt.updatedAt,
          });
        }
      }
    }

    const hasAntigravity = agTurns.length > 0 || agProviderThreads.length > 0;
    if (!hasAntigravity) continue;

    threads.push({
      threadId: row.thread_id,
      projectId: row.project_id,
      title: firstNonEmptyString(row.title, payload?.title),
      defaultProvider: row.default_provider ?? null,
      providerInstanceId: firstNonEmptyString(
        row.provider_instance_id,
        payload?.providerInstanceId,
        agTurns[0]?.providerInstanceId,
        agProviderThreads[0]?.providerInstanceId,
      ) ?? "antigravity",
      worktreePath: firstNonEmptyString(row.worktree_path, payload?.worktreePath),
      workspaceRoot: firstNonEmptyString(project?.workspace_root, providerSessionCwds.get(row.thread_id)),
      createdAt: row.created_at ?? payload?.createdAt ?? null,
      updatedAt: row.updated_at ?? payload?.updatedAt ?? null,
      archivedAt: row.archived_at ?? payload?.archivedAt ?? null,
      antigravityTurns: agTurns,
      userMessages: userMessagesByThread.get(row.thread_id) ?? [],
      hasOtherProviders: otherProvidersByThread.has(row.thread_id),
    });
  }

  return { dialect: "v2", threads };
}

const SCHEMA_DIALECTS = [
  {
    name: "v2",
    matches(tables) {
      return tables.has("orchestration_v2_projection_threads")
        && (tables.has("orchestration_v2_projection_provider_turns")
          || tables.has("orchestration_v2_projection_provider_threads"));
    },
    read: readV2OrchestrationData,
  },
];

export function detectT3CodeSchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return null;
  try {
    if (!statSync(dbPath).isFile()) return null;
  } catch {
    return null;
  }
  const tables = listTables(dbPath);
  for (const dialect of SCHEMA_DIALECTS) {
    if (dialect.matches(tables)) return { dialect, tables };
  }
  return null;
}

export function resolveT3CodeSourceFromLocation(location) {
  if (!location) return null;
  const resolved = path.resolve(expandPath(location));
  if (!existsSync(resolved)) return null;
  try {
    const stat = statSync(resolved);
    if (stat.isFile()) {
      if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
      if (detectT3CodeSchemaDialect(resolved)) {
        return { dbPath: resolved, stateRoot: path.dirname(resolved), explicit: true };
      }
      return null;
    }
    if (stat.isDirectory()) {
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: resolved, explicit: true };
        }
      }
      const nestedUserdata = path.join(resolved, "userdata");
      for (const candidateDb of [
        path.join(nestedUserdata, "statev2.sqlite"),
        path.join(nestedUserdata, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: nestedUserdata, explicit: true };
        }
      }
    }
  } catch {}
  return null;
}

export function resolveDefaultT3CodeSource() {
  const envHome = process.env.ASSETIWEAVE_T3CODE_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    if (existsSync(resolved)) {
      try {
        if (statSync(resolved).isFile() && detectT3CodeSchemaDialect(resolved)) {
          return { dbPath: resolved, stateRoot: path.dirname(resolved), explicit: false };
        }
      } catch {}
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: resolved, explicit: false };
        }
      }
    }
    return null;
  }

  const prodRoot = path.join(getHomeDir(), ".t3", "userdata");
  const prodDb = path.join(prodRoot, "statev2.sqlite");
  if (detectT3CodeSchemaDialect(prodDb)) {
    return { dbPath: prodDb, stateRoot: prodRoot, explicit: false };
  }
  return null;
}

export function readT3CodeOrchestration(dbPath) {
  const detected = detectT3CodeSchemaDialect(dbPath);
  if (!detected) return null;
  return detected.dialect.read(dbPath, detected.tables);
}
