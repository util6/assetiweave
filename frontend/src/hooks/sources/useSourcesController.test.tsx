// @vitest-environment jsdom

import { act, renderHook, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Asset, Source } from "../../types";
import type { TaskView } from "../../types/taskCenter";

const catalogService = vi.hoisted(() => ({
  createSource: vi.fn(),
  deleteSource: vi.fn(),
  listSkillSources: vi.fn(),
  listSourceAssets: vi.fn(),
  revealPath: vi.fn(),
  scanSkillSources: vi.fn(),
  startSourceScan: vi.fn(),
  updateSource: vi.fn(),
}));

vi.mock("../../services/catalog", () => catalogService);

import { useSourcesController } from "./useSourcesController";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";

describe("useSourcesController", () => {
  let queryClient: QueryClient;

  function createWrapper() {
    queryClient = new QueryClient({
      defaultOptions: {
        queries: {
          retry: false,
        },
      },
    });
    return ({ children }: { children: React.ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
  }

  beforeEach(() => {
    vi.clearAllMocks();
    resetWorkspaceUiStores();
  });

  it("keeps duplicate source copies visible after a scan refreshes the global catalog", async () => {
    const source = createSource("local-system-copy");
    const sourceAsset = createAsset("local-system-asset", source.id);
    const canonicalAsset = createAsset(
      "system-asset",
      "assetiweave-system-skills",
    );
    const onCatalogRefresh = vi.fn().mockResolvedValue(undefined);
    catalogService.listSkillSources.mockResolvedValue([source]);
    catalogService.listSourceAssets.mockResolvedValue([sourceAsset]);
    catalogService.scanSkillSources.mockResolvedValue([canonicalAsset]);

    const { result } = renderHook(
      () => useSourcesController(onCatalogRefresh),
      {
        wrapper: createWrapper(),
      },
    );

    await waitFor(() =>
      expect(result.current.sourceAssets).toEqual([sourceAsset]),
    );

    await act(async () => {
      await result.current.scanAllSources();
    });

    expect(onCatalogRefresh).toHaveBeenCalledWith([canonicalAsset]);
    expect(result.current.sourceAssets).toEqual([sourceAsset]);
  });

  it("returns after background scan start and refreshes when the task settles", async () => {
    const source = createSource("local-system-copy");
    catalogService.listSkillSources.mockResolvedValue([source]);
    catalogService.listSourceAssets.mockResolvedValue([]);
    const onCatalogRefresh = vi.fn().mockResolvedValue(undefined);
    const task = runningSourceScan();
    const terminal: TaskView = {
      ...task,
      state: "succeeded",
      finished_at: "2026-08-21T00:00:02Z",
    };
    const startBackgroundScan = vi.fn().mockResolvedValue(task);

    const { result, rerender } = renderHook(
      ({ snapshot }) =>
        useSourcesController(onCatalogRefresh, startBackgroundScan, snapshot),
      {
        initialProps: { snapshot: null as TaskView | null },
        wrapper: createWrapper(),
      },
    );
    await waitFor(() => expect(result.current.sources).toEqual([source]));

    await act(async () => {
      await result.current.scanAllSources();
    });

    expect(startBackgroundScan).toHaveBeenCalledWith("skill", "skills");
    expect(onCatalogRefresh).not.toHaveBeenCalled();
    rerender({ snapshot: terminal });
    await waitFor(() => expect(onCatalogRefresh).toHaveBeenCalled());
  });
});

function runningSourceScan(): TaskView {
  return {
    id: "scan-task",
    kind: "scan",
    state: "running",
    title: "Scan sources",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
    started_at: "2026-08-21T00:00:00Z",
    finished_at: null,
  };
}

function createSource(id: string): Source {
  return {
    id,
    name: ".system",
    kind: "local",
    root_path: "~/.assetiweave/skills/.system",
    scanner_kind: "skill",
    source_origin: "local_folder",
    repo_root: null,
    scan_root: "",
    origin_app_kind: null,
    include_globs: ["**/SKILL.md"],
    exclude_globs: [],
    default_kind: "skill",
    enabled: true,
    priority: 0,
    last_scanned_at: null,
    last_scan_status: "ok: 4 assets",
  };
}

function createAsset(id: string, sourceId: string): Asset {
  return {
    id,
    source_id: sourceId,
    name: "assetiweave-memory",
    kind: "skill",
    format: "directory",
    relative_path: "assetiweave-memory",
    stored_path: "~/.assetiweave/skills/.system/assetiweave-memory",
    entry_file: "SKILL.md",
    description: null,
    content_hash: "same-content",
    discovered_at: "2026-07-28T00:00:00Z",
    updated_at: "2026-07-28T00:00:00Z",
  };
}
