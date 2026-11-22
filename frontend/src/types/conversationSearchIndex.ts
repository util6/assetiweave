export interface ConversationSearchIndexStatus {
  health: "missing" | "ready" | "stale" | "failed" | "disabled";
  schema_version: number;
  tokenizer_version: string;
  source_revision: number;
  indexed_revision: number | null;
  active_generation: string | null;
  document_count: number;
  /** 活跃代体积；历史字段，等同于 `active_size_bytes`。 */
  size_bytes: number;
  /** 活跃代目录的磁盘体积。 */
  active_size_bytes: number;
  /** 索引根目录（含所有代际与临时目录）的全量磁盘实占。 */
  total_disk_bytes: number;
  /** 既非活跃代、也非保留上一代的孤儿代际数量。 */
  orphan_generation_count: number;
  last_built_at: string | null;
  last_error: string | null;
  lease_owner: string | null;
  lease_expires_at: string | null;
  is_rebuilding: boolean;
  updated_at: string;
  supported_modes: Array<"lexical" | "semantic" | "hybrid">;
}
