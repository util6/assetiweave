/**
 * @file skip-cache.ts — 空草稿 `(cid, updated_at)` 跳过缓存。
 *
 * 详情解析无有效轮次的记录（空草稿）下次同步不应重复请求详情；
 * 一旦该会话 `updated_at` 变化，缓存键自然失效并重新拉取。
 */

export interface EmptyDraftSkipCache {
  /** 持久化实现需要先装载；内存实现为空操作。 */
  load(): Promise<void>;
  has(cid: string, updatedAt: string | null): boolean;
  add(cid: string, updatedAt: string | null): void;
  entries(): Array<[string, string]>;
}

const KEY_SEPARATOR = "\u0000";

function keyOf(cid: string, updatedAt: string | null): string {
  return `${cid}${KEY_SEPARATOR}${updatedAt ?? ""}`;
}

function toEntries(keys: Iterable<string>): Array<[string, string]> {
  return [...keys].map((key) => {
    const [cid, updatedAt] = key.split(KEY_SEPARATOR);
    return [cid, updatedAt] as [string, string];
  });
}

export function createMemorySkipCache(): EmptyDraftSkipCache {
  const keys = new Set<string>();
  return {
    async load() {
      // 内存实现无需装载。
    },
    has(cid, updatedAt) {
      return keys.has(keyOf(cid, updatedAt));
    },
    add(cid, updatedAt) {
      keys.add(keyOf(cid, updatedAt));
    },
    entries() {
      return toEntries(keys);
    },
  };
}

export interface KeyValueStore {
  get(key: string): Promise<unknown>;
  set(key: string, value: unknown): Promise<void>;
}

/** 基于 `chrome.storage.local` 的持久化跳过缓存。 */
export function createPersistentSkipCache(
  store: KeyValueStore,
  storageKey = "gemini-web.empty-drafts",
): EmptyDraftSkipCache {
  const keys = new Set<string>();
  return {
    async load() {
      const raw = await store.get(storageKey);
      if (!Array.isArray(raw)) return;
      for (const entry of raw) {
        if (typeof entry === "string") keys.add(entry);
      }
    },
    has(cid, updatedAt) {
      return keys.has(keyOf(cid, updatedAt));
    },
    add(cid, updatedAt) {
      const key = keyOf(cid, updatedAt);
      if (keys.has(key)) return;
      keys.add(key);
      void store.set(storageKey, [...keys]);
    },
    entries() {
      return toEntries(keys);
    },
  };
}
