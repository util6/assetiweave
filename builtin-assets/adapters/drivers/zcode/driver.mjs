import {
  configuredLimit,
  sessionRows,
  sessionVersionToken,
  sourceDatabase,
  validateSchema,
} from "./sqlite-sessions.mjs";
import { sanitizeSessionShortTitle, timestamp } from "./raw/payload-fields.mjs";
import { loadTurns } from "./raw/turns.mjs";

export function probe(_host, _context) {
  return { session_count: 0 };
}

export function listSessions(host, source, _context) {
  if (!source || typeof source !== "object" || typeof source.location !== "string") {
    throw new Error("source.location is required");
  }
  const dbPath = sourceDatabase(host, source.location);
  const maxSessions = configuredLimit(source.config);
  validateSchema(host, dbPath);

  const rows = sessionRows(host, dbPath, null, maxSessions);
  host.progress({ stage: "reading", operation: "list_sessions" });

  const descriptors = [];
  for (let i = 0; i < rows.length; i += 1) {
    const row = rows[i];
    if (i === 0 || i === rows.length - 1 || (i + 1) % 10 === 0) {
      host.progress({
        stage: "reading",
        operation: "list_sessions",
        current: i + 1,
        total: rows.length,
        path: String(row.id),
      });
    }
    descriptors.push({
      external_id: String(row.id),
      updated_at: timestamp(row.time_updated),
      source_locator: dbPath,
      version_token: sessionVersionToken(host, row),
    });
  }

  return {
    descriptors,
    snapshot_complete: true,
  };
}

export function readSession(host, source, params, _context) {
  if (!source || typeof source !== "object" || typeof source.location !== "string") {
    throw new Error("source.location is required");
  }
  const safeParams = params && typeof params === "object" ? params : {};
  const sessionId = safeParams.session_id ?? null;
  if (sessionId !== null && typeof sessionId !== "string") {
    throw new Error("params.session_id must be a string or null");
  }

  const dbPath = sourceDatabase(host, source.location);
  const maxSessions = configuredLimit(source.config);
  validateSchema(host, dbPath);

  const rows = sessionRows(host, dbPath, sessionId, maxSessions);
  host.progress({ stage: "reading", operation: "read_session" });

  const sessions = [];
  const skippedSessions = [];

  for (let i = 0; i < rows.length; i += 1) {
    const row = rows[i];
    const rowId = String(row.id);
    const beforeToken = sessionVersionToken(host, row);
    const turns = loadTurns(host, dbPath, rowId);
    let fingerprint = beforeToken;

    if (sessionId) {
      const freshRows = sessionRows(host, dbPath, rowId, maxSessions);
      const afterToken = freshRows[0] ? sessionVersionToken(host, freshRows[0]) : "missing";
      if (afterToken !== beforeToken) {
        host.warn(`ZCode session changed while reading: ${rowId}`);
        throw new Error(`ZCode session changed while it was being read: ${rowId}`);
      }
      fingerprint = afterToken;
    }

    if (!turns.length) {
      skippedSessions.push({
        external_id: rowId,
        reason: "empty_session",
      });
      continue;
    }

    host.progress({
      stage: "reading",
      operation: "read_session",
      current: i + 1,
      total: rows.length,
      path: rowId,
    });

    sessions.push({
      external_id: rowId,
      title: row.title != null && String(row.title).trim()
        ? String(row.title).trim()
        : sanitizeSessionShortTitle(turns[0]?.user_text) || null,
      project_path: row.project_path != null ? String(row.project_path) : null,
      started_at: turns[0]?.started_at ?? null,
      updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? timestamp(row.time_updated),
      source_locator: dbPath,
      source_fingerprint: fingerprint,
      turns,
    });
  }

  return {
    sessions,
    skipped_sessions: skippedSessions,
  };
}
