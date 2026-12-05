import { describe, expect, it } from "vitest";
import {
  buildSearchIndexHeaderMetrics,
  buildSearchIndexStorageMetrics,
  formatByteSize,
  isSearchIndexBloated,
  SEARCH_INDEX_BLOAT_RATIO,
} from "./searchIndexStorage";
import type { ConversationSearchIndexStatus } from "../../services/conversations";

function status(
  overrides: Partial<ConversationSearchIndexStatus> = {},
): ConversationSearchIndexStatus {
  return {
    health: "ready",
    schema_version: 1,
    tokenizer_version: "v1",
    source_revision: 10,
    indexed_revision: 10,
    active_generation: "generation-a",
    document_count: 100,
    size_bytes: 1024,
    active_size_bytes: 1024,
    total_disk_bytes: 2048,
    orphan_generation_count: 0,
    last_built_at: null,
    last_error: null,
    lease_owner: null,
    lease_expires_at: null,
    is_rebuilding: false,
    updated_at: "2026-01-01T00:00:00Z",
    supported_modes: ["lexical"],
    ...overrides,
  };
}

const t = (key: string, options?: Record<string, unknown>) =>
  options ? `${key}:${JSON.stringify(options)}` : key;

describe("formatByteSize", () => {
  it("keeps small sizes in bytes", () => {
    expect(formatByteSize(0)).toBe("0 B");
    expect(formatByteSize(512)).toBe("512 B");
  });

  it("scales to the largest unit that fits", () => {
    expect(formatByteSize(1024)).toBe("1 KB");
    expect(formatByteSize(1024 * 1024 * 1.5)).toBe("1.5 MB");
    expect(formatByteSize(48.3 * 1024 * 1024 * 1024)).toBe("48.3 GB");
  });

  it("treats negative and non-finite input as zero", () => {
    expect(formatByteSize(-1)).toBe("0 B");
    expect(formatByteSize(Number.NaN)).toBe("0 B");
  });
});

describe("isSearchIndexBloated", () => {
  it("flags a root that is more than twice the active generation", () => {
    expect(
      isSearchIndexBloated(
        status({ active_size_bytes: 100, total_disk_bytes: 201 }),
      ),
    ).toBe(true);
  });

  it("does not flag the healthy two-generation layout", () => {
    expect(
      isSearchIndexBloated(
        status({ active_size_bytes: 100, total_disk_bytes: 200 }),
      ),
    ).toBe(false);
    expect(SEARCH_INDEX_BLOAT_RATIO).toBe(2);
  });

  it("flags an index with no active generation but occupied disk", () => {
    expect(
      isSearchIndexBloated(
        status({ active_size_bytes: 0, total_disk_bytes: 4096 }),
      ),
    ).toBe(true);
  });

  it("does not flag a completely empty index", () => {
    expect(
      isSearchIndexBloated(
        status({ active_size_bytes: 0, total_disk_bytes: 0 }),
      ),
    ).toBe(false);
  });
});

describe("buildSearchIndexStorageMetrics", () => {
  it("hides storage metrics until the index is ready", () => {
    expect(buildSearchIndexStorageMetrics(null, t)).toEqual([]);
    expect(
      buildSearchIndexStorageMetrics(status({ health: "missing" }), t),
    ).toEqual([]);
  });

  it("reports disk usage as the primary metric, not the self-reported size", () => {
    const metrics = buildSearchIndexStorageMetrics(status(), t);
    expect(metrics).toEqual([
      { label: "conversation.searchIndex.disk", value: "2 KB" },
    ]);
  });

  it("surfaces orphan generations as their own metric", () => {
    const metrics = buildSearchIndexStorageMetrics(
      status({ orphan_generation_count: 81 }),
      t,
    );
    expect(metrics).toEqual([
      { label: "conversation.searchIndex.disk", value: "2 KB" },
      { label: "conversation.searchIndex.orphans", value: 81 },
    ]);
  });

  it("names the active generation size in the label and lists it as a secondary metric", () => {
    const metrics = buildSearchIndexStorageMetrics(
      status({
        active_size_bytes: 1024 * 1024,
        total_disk_bytes: 64 * 1024 * 1024,
        orphan_generation_count: 3,
      }),
      t,
    );

    expect(metrics[0].label).toContain("conversation.searchIndex.diskBloat");
    expect(metrics[0].label).toContain('"active":"1 MB"');
    expect(metrics[0].value).toBe("64 MB");
    expect(metrics[1]).toEqual({
      label: "conversation.searchIndex.active",
      value: "1 MB",
    });
    expect(metrics[2]).toEqual({
      label: "conversation.searchIndex.orphans",
      value: 3,
    });
  });
});

describe("buildSearchIndexHeaderMetrics", () => {
  it("prepends building state while search index task is running", () => {
    const metrics = buildSearchIndexHeaderMetrics(status(), true, t);
    expect(metrics[0]).toEqual({
      label: "conversation.searchIndex.metric",
      value: "conversation.searchIndex.building",
    });
    expect(metrics[1]).toEqual({
      label: "conversation.searchIndex.disk",
      value: "2 KB",
    });
  });

  it("falls back to loading label when status is missing and idle", () => {
    const metrics = buildSearchIndexHeaderMetrics(null, false, t);
    expect(metrics).toEqual([
      {
        label: "conversation.searchIndex.metric",
        value: "common.loading",
      },
    ]);
  });
});
