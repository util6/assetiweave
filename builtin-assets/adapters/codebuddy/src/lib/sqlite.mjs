import {
  listTables,
  queryAll,
  sleepSync,
  tableColumns,
} from "../../sqlite.mjs";

export { listTables, queryAll, sleepSync, tableColumns };

export function querySqliteRows(dbPath, sql, params = [], options = {}) {
  return queryAll(dbPath, sql, params, options);
}
