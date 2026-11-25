import { existsSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { querySqliteRows } from "../../lib/sqlite.mjs";

export function queryWorkbuddyDbTitles(candidateRoots = []) {
  const dbPaths = new Set();
  const defaultDb = path.join(homedir(), ".workbuddy", "workbuddy.db");
  const hasEcological = candidateRoots.some((r) => r.includes(".workbuddy") || r.includes(".codebuddy"));
  if (hasEcological && existsSync(defaultDb)) {
    dbPaths.add(defaultDb);
  }
  for (const root of candidateRoots) {
    const candidate = path.join(root, "workbuddy.db");
    if (existsSync(candidate)) dbPaths.add(candidate);
  }

  const map = new Map();
  for (const dbPath of dbPaths) {
    try {
      const sql = "SELECT id, title, custom_title, cwd FROM sessions WHERE deleted_at IS NULL;";
      const rows = querySqliteRows(dbPath, sql);
      for (const row of rows) {
        if (row.id && !map.has(row.id)) {
          map.set(row.id, {
            title: row.custom_title || row.title || null,
            projectPath: row.cwd || null,
          });
        }
      }
    } catch {}
  }
  return map;
}
