/**
 * @file 只读 SQLite 查表：统一委托包内共享 `sqlite.mjs`。
 */
export {
  listTables,
  queryAll,
  queryOne,
  sleepSync,
  tableColumns,
} from "../../sqlite.mjs";
