import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { readStableValue } from "../../../stable-read.mjs";
import {
  emit,
  emitProgress,
  sanitizeSessionShortTitle,
  sessionVersionToken,
  timestamp,
} from "../../lib/protocol.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { loadTurns } from "../../raw/turns.mjs";
import { configuredLimit, sessionRows, sourceDatabase, validateSchema } from "./sqlite-sessions.mjs";

export function listSessions(dbPath, rows) {
  emitProgress({ stage: "reading", operation: "list_sessions" });
  for (let i = 0; i < rows.length; i += 1) {
    const row = rows[i];
    if (i === 0 || i === rows.length - 1 || (i + 1) % 10 === 0) {
      emitProgress({
        stage: "reading",
        operation: "list_sessions",
        current: i + 1,
        total: rows.length,
        path: String(row.id),
      });
    }
    emit({
      type: "item",
      item: {
        kind: "session_descriptor",
        external_id: String(row.id),
        updated_at: timestamp(row.time_updated),
        source_locator: dbPath,
        version_token: appendPolicyFingerprint(sessionVersionToken(row)),
      },
    });
  }
  emit({
    type: "complete",
    item: {
      session_count: rows.length,
      turn_count: 0,
      snapshot_complete: true,
    },
  });
}

export function readSession(dbPath, rows, sessionId, maxSessions = null) {
  emitProgress({ stage: "reading", operation: "read_session" });
  const sessions = [];
  for (const row of rows) {
    let turns = [];
    let fingerprint = appendPolicyFingerprint(sessionVersionToken(row));
    if (sessionId) {
      const readCurrentToken = () => {
        const freshRow = sessionRows(dbPath, String(row.id), maxSessions)[0] ?? null;
        return freshRow ? appendPolicyFingerprint(sessionVersionToken(freshRow)) : "missing";
      };
      let stable;
      try {
        stable = readStableValue({
          readToken: readCurrentToken,
          readValue: () => loadTurns(dbPath, String(row.id)),
          label: String(sessionId),
        });
      } catch {
        throw new Error(`ZCode session changed while it was being read: ${sessionId}`);
      }
      turns = stable.value;
      fingerprint = stable.versionToken;
    } else {
      turns = loadTurns(dbPath, String(row.id));
    }
    if (!turns.length) continue;
    sessions.push({
      external_id: String(row.id),
      title: (row.title != null && String(row.title).trim())
        ? String(row.title).trim()
        : (sanitizeSessionShortTitle(turns[0]?.user_text) || null),
      project_path: row.project_path != null ? String(row.project_path) : null,
      started_at: turns[0]?.started_at ?? null,
      updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? timestamp(row.time_updated),
      source_locator: dbPath,
      source_fingerprint: fingerprint,
      turns,
    });
  }

  let turnCount = 0;
  for (let i = 0; i < sessions.length; i += 1) {
    const finalized = finalizeStructuredContentCards(sessions[i]);
    emitProgress({
      stage: "reading",
      operation: "read_session",
      current: i + 1,
      total: sessions.length,
      path: finalized.external_id,
    });
    turnCount += finalized.turns.length;
    emit({
      type: "item",
      item: {
        kind: "session",
        session: finalized,
      },
    });
  }

  emit({
    type: "complete",
    item: {
      session_count: sessions.length,
      turn_count: turnCount,
      snapshot_complete: null,
    },
  });
}

export function createZcodeHost() {
  function run(request) {
    if (request.protocol_version !== 1) {
      throw new Error("unsupported protocol_version");
    }
    const method = String(request.method || "");
    if (!["probe", "list_sessions", "read_session"].includes(method)) {
      throw new Error(`unsupported method: ${method}`);
    }
    if (method === "probe") {
      emit({ type: "complete", item: { session_count: 0, turn_count: 0 } });
      return;
    }
    const source = request.source;
    if (!source || typeof source !== "object" || typeof source.location !== "string") {
      throw new Error("source.location is required");
    }
    const params = request.params && typeof request.params === "object" ? request.params : {};
    const sessionId = params.session_id ?? null;
    if (sessionId !== null && typeof sessionId !== "string") {
      throw new Error("params.session_id must be a string or null");
    }
    const dbPath = sourceDatabase(source.location);
    const maxSessions = configuredLimit(source.config);

    validateSchema(dbPath);
    const rows = sessionRows(dbPath, sessionId, maxSessions);

    if (method === "list_sessions") {
      listSessions(dbPath, rows);
      return;
    }

    readSession(dbPath, rows, sessionId, maxSessions);
  }

  return { run };
}
