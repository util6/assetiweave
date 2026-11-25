import { spawnSync } from "node:child_process";

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

export function querySqliteRows(dbPath, sql) {
  if (DatabaseSync) {
    let db;
    try {
      db = new DatabaseSync(dbPath, { readOnly: true });
      return db.prepare(sql).all();
    } finally {
      if (db) db.close();
    }
  }
  const res = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", dbPath, sql], {
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
  });
  if (res.status === 0 && res.stdout) {
    return JSON.parse(res.stdout);
  }
  return [];
}
