import assert from "node:assert/strict";
import { chmodSync, mkdtempSync, mkdirSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import {
  LOCAL_SESSION_ADAPTERS,
  WEB_ADAPTERS,
  computeConversationSessionId,
  detectChangedAdapters,
  detectCurrentRuntimeAdapter,
  parseArgs,
  resolveAiwcBinary,
  verifyAdapterToggleContract,
  verifyAdaptersLive,
} from "./verify-adapter-live.mjs";

const AVAILABLE_ADAPTERS = [...LOCAL_SESSION_ADAPTERS, ...WEB_ADAPTERS];

const HASH_NEW = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const HASH_OLD = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

function makeEntry(adapterId, overrides = {}) {
  return {
    adapter_id: adapterId,
    package_id: `com.assetiweave.${adapterId}`,
    status: "upgraded",
    upgraded: true,
    installed: false,
    skipped: false,
    reason: null,
    version: "1.8.1",
    previous_version: "1.8.0",
    activated_version: "1.8.1",
    content_hash: HASH_NEW,
    activated_hash: HASH_NEW,
    source_dir: `/repo/builtin-assets/adapters/${adapterId}`,
    managed_dir: "/home/.assetiweave/conversation-adapters",
    snapshot_path: `/home/.assetiweave/conversation-adapters/packages/${adapterId}/1.8.1`,
    cleanup_warning: null,
    file_diff: {
      added: [],
      modified: ["adapter.mjs"],
      removed: [],
      added_count: 0,
      modified_count: 1,
      removed_count: 0,
      identical: false,
      truncated: false,
      overflow_count: 0,
      summary_limit: 10,
    },
    ...overrides,
  };
}

function makeUpgradeResponse(adapterId, overrides = {}) {
  return {
    ok: true,
    data: {
      dry_run: false,
      developer: true,
      developer_synced: true,
      source_root: "/repo/builtin-assets/adapters",
      managed_root: "/home/.assetiweave/conversation-adapters",
      summary: {
        total: 1,
        upgraded: 1,
        installed: 0,
        unchanged: 0,
        skipped: 0,
        actionable: 1,
      },
      upgraded: [makeEntry(adapterId, overrides)],
    },
  };
}

function makeSyncResponse(sourceId, externalIds = []) {
  return {
    ok: true,
    data: {
      errors: [],
      results: [
        {
          source_id: sourceId,
          status: "completed",
          failed_session_count: 0,
          session_count: 10,
          changed_session_count: 1,
          skipped_session_count: 9,
          succeeded_external_ids: externalIds,
        },
      ],
    },
  };
}

function makeInspectResponse(overrides = {}) {
  return {
    ok: true,
    data: {
      adapter: { id: "antigravity", trust_state: "trusted" },
      package: { runtime_ready: true, installed_content_hash: HASH_NEW },
      ...overrides,
    },
  };
}

test("parseArgs 解析重复/逗号分隔 adapter 与常用选项", () => {
  const parsed = parseArgs([
    "--adapter",
    "antigravity,codex",
    "--adapter=claude-code",
    "--dry-run",
    "--thread-id=thread-123",
    "--require-t3",
  ]);

  assert.deepEqual(parsed.adapters, ["antigravity", "codex", "claude-code"]);
  assert.equal(parsed.dryRun, true);
  assert.equal(parsed.threadId, "thread-123");
  assert.equal(parsed.explicitThreadId, true);
  assert.equal(parsed.requireT3, true);
  assert.equal(parsed.noT3Check, false);
});

test("parseArgs 支持 --all 与 --no-t3-check 并拒绝未知参数", () => {
  const parsed = parseArgs(["--", "--all", "--no-t3-check"]);
  assert.equal(parsed.all, true);
  assert.equal(parsed.noT3Check, true);

  assert.throws(() => parseArgs(["--unknown-flag"]), /未知参数/);
  assert.throws(() => parseArgs(["--require-t3", "--no-t3-check"]), /不能同时使用/);
});

test("detectChangedAdapters 识别驱动、wrappers、cleaning 扩散", () => {
  assert.deepEqual(detectChangedAdapters("", AVAILABLE_ADAPTERS), []);

  assert.deepEqual(
    detectChangedAdapters(" M builtin-assets/adapters/drivers/codex/driver.mjs\n", AVAILABLE_ADAPTERS),
    ["codex"],
  );

  assert.deepEqual(
    detectChangedAdapters(
      [
        " M builtin-assets/adapters/drivers/antigravity/driver.mjs",
        "R  builtin-assets/adapters/old-name/x.mjs -> builtin-assets/adapters/drivers/opencode/src/x.mjs",
        "?? builtin-assets/adapters/drivers/zcode/src/new.mjs",
      ].join("\n"),
      AVAILABLE_ADAPTERS,
    ),
    ["antigravity", "opencode", "zcode"],
  );

  assert.deepEqual(
    detectChangedAdapters(
      " M builtin-assets/adapters/cleaning/pipeline.mjs\n",
      AVAILABLE_ADAPTERS,
    ),
    [...LOCAL_SESSION_ADAPTERS, ...WEB_ADAPTERS].sort(),
  );

  assert.deepEqual(
    detectChangedAdapters(
      " M builtin-assets/adapters/wrappers/t3code/wrapper.mjs\n",
      AVAILABLE_ADAPTERS,
    ),
    ["antigravity", "claude-code", "codebuddy", "codex", "opencode"],
  );

  assert.deepEqual(
    detectChangedAdapters(
      " M builtin-assets/adapters/wrappers/web/wrapper.mjs\n",
      AVAILABLE_ADAPTERS,
    ),
    [...WEB_ADAPTERS].sort(),
  );
});

test("detectCurrentRuntimeAdapter 识别各宿主环境变量", () => {
  assert.equal(detectCurrentRuntimeAdapter({}), null);
  assert.equal(
    detectCurrentRuntimeAdapter({ ANTIGRAVITY_CONVERSATION_ID: "abc" }),
    "antigravity",
  );
  assert.equal(detectCurrentRuntimeAdapter({ CLAUDECODE: "1" }), "claude-code");
  assert.equal(detectCurrentRuntimeAdapter({ CODEX_THREAD_ID: "t1" }), "codex");
  assert.equal(detectCurrentRuntimeAdapter({ OPENCODE_SESSION_ID: "s1" }), "opencode");
  assert.equal(detectCurrentRuntimeAdapter({ CODEBUDDY_SESSION: "c1" }), "codebuddy");
});

test("computeConversationSessionId 与 Rust stable_id 算法完全一致", () => {
  assert.equal(
    computeConversationSessionId(
      "antigravity-live",
      "t3code:311f3f3d-8ef7-49f0-b8a7-f12a7e046515",
    ),
    "conversation-session-5377e7b6f4993f7e6e45e8514c3c6a0ea3d67e69d2d1829f55edb93f07b71003",
  );
});

test("resolveAiwcBinary 优先读取有效 ASSETIWEAVE_CLI 或较新的 target 编译产物", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "verify-adapter-live-bin-"));
  try {
    const debugDir = path.join(sandbox, "target", "debug");
    const releaseDir = path.join(sandbox, "target", "release");
    mkdirSync(debugDir, { recursive: true });
    mkdirSync(releaseDir, { recursive: true });
    const debugBin = path.join(debugDir, "aiwc");
    const releaseBin = path.join(releaseDir, "aiwc");
    writeFileSync(debugBin, "#!/bin/sh\n");
    writeFileSync(releaseBin, "#!/bin/sh\n");
    chmodSync(debugBin, 0o755);
    chmodSync(releaseBin, 0o755);
    utimesSync(debugBin, new Date(1000), new Date(1000));
    utimesSync(releaseBin, new Date(2000), new Date(2000));

    assert.equal(resolveAiwcBinary({ repoRoot: sandbox, env: {}, platform: "darwin" }), releaseBin);
    assert.equal(
      resolveAiwcBinary({
        repoRoot: sandbox,
        env: { ASSETIWEAVE_CLI: debugBin },
        platform: "darwin",
      }),
      debugBin,
    );
  } finally {
    rmSync(sandbox, { recursive: true, force: true });
  }
});

test("verifyAdaptersLive 完整通过：upgrade --developer -> inspect 哈希一致 -> sync -> T3 outline 核验", () => {
  const calls = [];
  const expectedSessionId = computeConversationSessionId(
    "antigravity-live",
    "t3code:thread-42",
  );

  const summaries = verifyAdaptersLive({
    adapters: ["antigravity"],
    dryRun: false,
    threadId: "thread-42",
    runtimeAdapter: "antigravity",
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      calls.push(args);
      if (args[2] === "upgrade") {
        assert.deepEqual(args, [
          "conversation",
          "adapter",
          "upgrade",
          "--developer",
          "antigravity",
          "--format",
          "json",
        ]);
        return makeUpgradeResponse("antigravity");
      }
      if (args[2] === "inspect") {
        return makeInspectResponse();
      }
      if (args[1] === "sync") {
        return makeSyncResponse("antigravity-live", ["t3code:thread-42"]);
      }
      if (args[1] === "outline" && args[2] === expectedSessionId) {
        return {
          ok: true,
          data: {
            level: "session",
            session_id: "abcd1234",
            total_turns: 3,
          },
        };
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });

  assert.equal(calls.length, 4);
  assert.equal(summaries.length, 1);
  assert.equal(summaries[0].upgrade.version, "1.8.1");
  assert.equal(summaries[0].upgrade.status, "upgraded");
  assert.equal(summaries[0].upgrade.activatedHash, HASH_NEW);
  assert.equal(summaries[0].inspect.runtimeReady, true);
  assert.equal(summaries[0].t3Check.status, "verified");
  assert.equal(summaries[0].t3Check.syncedInThisRun, true);
  assert.equal(summaries[0].t3Check.matchedOutline.totalTurns, 3);
});

test("verifyAdaptersLive 在 data.upgraded 缺失或目标条目缺失时明确失败", () => {
  const baseOptions = {
    adapters: ["antigravity"],
    dryRun: false,
    noT3Check: true,
    logger: { log() {}, warn() {} },
  };

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => ({ ok: true, data: { dry_run: false, developer: true } }),
      }),
    /未返回 data\.upgraded/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => ({ ok: true, data: { upgraded: [] } }),
      }),
    /未返回 data\.upgraded/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => ({
          ok: true,
          data: { upgraded: [makeEntry("codex")] },
        }),
      }),
    /未找到 adapter_id="antigravity"/,
  );
});

test("verifyAdaptersLive 在未变更且 file_diff 自相矛盾时失败", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: false,
        noT3Check: true,
        logger: { log() {}, warn() {} },
        runAiwc: () =>
          makeUpgradeResponse("antigravity", {
            status: "unchanged",
            upgraded: false,
            skipped: true,
            reason: "unchanged",
            file_diff: { added_count: 1, modified_count: 0, removed_count: 0, identical: false },
          }),
      }),
    /自相矛盾/,
  );
});

test("verifyAdaptersLive 在哈希非 64 位十六进制或状态非法时失败", () => {
  const baseOptions = {
    adapters: ["antigravity"],
    dryRun: false,
    noT3Check: true,
    logger: { log() {}, warn() {} },
  };

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => makeUpgradeResponse("antigravity", { activated_hash: "hash-new-1234" }),
      }),
    /activated_hash/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => makeUpgradeResponse("antigravity", { activated_hash: null }),
      }),
    /activated_hash/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        dryRun: true,
        runAiwc: () =>
          makeUpgradeResponse("antigravity", { status: "preview", content_hash: "not-a-hash" }),
      }),
    /content_hash/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        runAiwc: () => makeUpgradeResponse("antigravity", { status: "version_downgrade" }),
      }),
    /状态异常/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        ...baseOptions,
        dryRun: true,
        runAiwc: () => makeUpgradeResponse("antigravity", { status: "upgraded" }),
      }),
    /状态异常/,
  );
});

test("verifyAdaptersLive 拒绝运行时哈希不一致或未受信任的激活状态", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: false,
        threadId: "thread-42",
        runtimeAdapter: "antigravity",
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("antigravity");
          }
          return makeInspectResponse({
            package: { runtime_ready: true, installed_content_hash: HASH_OLD },
          });
        },
      }),
    /哈希不一致/,
  );

  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: false,
        threadId: "thread-42",
        runtimeAdapter: "antigravity",
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("antigravity");
          }
          return makeInspectResponse({
            adapter: { trust_state: "untrusted" },
            package: { runtime_ready: true },
          });
        },
      }),
    /trust_state="trusted"/,
  );
});

test("verifyAdaptersLive 拒绝 sync 报错或失败会话", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: true,
        noT3Check: true,
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("antigravity", { status: "preview" });
          }
          return {
            ok: true,
            data: {
              errors: [],
              results: [
                {
                  source_id: "antigravity-live",
                  status: "completed",
                  failed_session_count: 1,
                },
              ],
            },
          };
        },
      }),
    /failed_session_count=1/,
  );
});

test("verifyAdaptersLive 当当前宿主 T3 会话缺失时报错；跨宿主默认跳过，--require-t3 强校验", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: false,
        threadId: "thread-missing",
        runtimeAdapter: "antigravity",
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("antigravity");
          }
          if (args[2] === "inspect") {
            return makeInspectResponse({ package: { runtime_ready: true } });
          }
          if (args[1] === "sync") {
            return {
              ok: true,
              data: {
                errors: [],
                results: [
                  {
                    source_id: "antigravity-live",
                    status: "completed",
                    failed_session_count: 0,
                    succeeded_external_ids: [],
                  },
                ],
              },
            };
          }
          return { ok: false, error: { code: "OUTLINE_NOT_FOUND", message: "not found" } };
        },
      }),
    /未命中当前 T3 会话 t3code:thread-missing/,
  );

  const crossSummaries = verifyAdaptersLive({
    adapters: ["codex"],
    dryRun: false,
    threadId: "thread-agy-only",
    runtimeAdapter: "antigravity",
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      if (args[2] === "upgrade") {
        return makeUpgradeResponse("codex");
      }
      if (args[2] === "inspect") {
        return makeInspectResponse({ package: { runtime_ready: true } });
      }
      if (args[1] === "sync") {
        return {
          ok: true,
          data: {
            errors: [],
            results: [
              {
                source_id: "codex-live",
                status: "completed",
                failed_session_count: 0,
                succeeded_external_ids: [],
              },
            ],
          },
        };
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });
  assert.equal(crossSummaries[0].t3Check.status, "skipped_other_runtime_adapter");

  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["codex"],
        dryRun: false,
        threadId: "thread-agy-only",
        runtimeAdapter: "antigravity",
        requireT3: true,
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("codex");
          }
          if (args[2] === "inspect") {
            return makeInspectResponse({ package: { runtime_ready: true } });
          }
          if (args[1] === "sync") {
            return {
              ok: true,
              data: {
                errors: [],
                results: [
                  {
                    source_id: "codex-live",
                    status: "completed",
                    failed_session_count: 0,
                    succeeded_external_ids: [],
                  },
                ],
              },
            };
          }
          return { ok: false, error: { code: "OUTLINE_NOT_FOUND", message: "not found" } };
        },
      }),
    /未命中当前 T3 会话 t3code:thread-agy-only/,
  );
});

test("verifyAdaptersLive dry-run 向 upgrade 透传 --dry-run、不再追加 --yes 且跳过 inspect", () => {
  const calls = [];
  const summaries = verifyAdaptersLive({
    adapters: ["antigravity"],
    dryRun: true,
    threadId: "thread-42",
    runtimeAdapter: "antigravity",
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      calls.push(args);
      if (args[2] === "upgrade") {
        assert.deepEqual(args, [
          "conversation",
          "adapter",
          "upgrade",
          "--developer",
          "antigravity",
          "--dry-run",
          "--format",
          "json",
        ]);
        return makeUpgradeResponse("antigravity", { status: "preview" });
      }
      if (args[1] === "sync") {
        assert.ok(args.includes("--dry-run"));
        return {
          ok: true,
          data: {
            errors: [],
            results: [
              {
                source_id: "antigravity-live",
                status: "completed",
                failed_session_count: 0,
                succeeded_external_ids: ["t3code:thread-42"],
              },
            ],
          },
        };
      }
      if (args[1] === "outline") {
        return { ok: false, error: { code: "OUTLINE_NOT_FOUND", message: "not synced yet" } };
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });

  assert.equal(calls.some((args) => args[2] === "inspect"), false);
  assert.equal(summaries[0].t3Check.status, "dry_run_discovered");
});

function makeTogglePayload(adapterId, enabled, overrides = {}) {
  return {
    ok: true,
    data: {
      adapterId,
      enabled,
      pluginId: `com.assetiweave.${adapterId}`,
      source: "sqlite",
      ...overrides,
    },
  };
}

test("verifyAdapterToggleContract disable -> list 断言未启用 -> enable 恢复", () => {
  const calls = [];
  const result = verifyAdapterToggleContract({
    adapterId: "claude-code",
    logger: { log() {} },
    runAiwc: (args) => {
      calls.push(args);
      if (args[2] === "disable") {
        return makeTogglePayload("claude-code", false);
      }
      if (args[2] === "list") {
        return {
          ok: true,
          data: [
            { id: "codex", enabled: true },
            { id: "claude-code", enabled: false },
          ],
        };
      }
      if (args[2] === "enable") {
        return makeTogglePayload("claude-code", true);
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });

  assert.deepEqual(
    calls.map((args) => args[2]),
    ["disable", "list", "enable"],
  );
  assert.deepEqual(calls[0], [
    "conversation",
    "adapter",
    "disable",
    "claude-code",
    "--format",
    "json",
  ]);
  assert.equal(result.disabledSeenInList, true);
  assert.equal(result.pluginId, "com.assetiweave.claude-code");
});

test("verifyAdapterToggleContract 拒绝幽灵字段", () => {
  assert.throws(
    () =>
      verifyAdapterToggleContract({
        adapterId: "codex",
        logger: { log() {} },
        runAiwc: (args) => {
          if (args[2] === "disable") {
            return makeTogglePayload("codex", false, { hint: "extra" });
          }
          if (args[2] === "enable") {
            return makeTogglePayload("codex", true);
          }
          return { ok: true, data: [{ id: "codex", enabled: false }] };
        },
      }),
    /字段不稳定/,
  );
});

test("verifyAdapterToggleContract 在 list 仍显示启用时失败，但仍会恢复启用", () => {
  const calls = [];
  assert.throws(
    () =>
      verifyAdapterToggleContract({
        adapterId: "codex",
        logger: { log() {} },
        runAiwc: (args) => {
          calls.push(args);
          if (args[2] === "disable") {
            return makeTogglePayload("codex", false);
          }
          if (args[2] === "list") {
            return { ok: true, data: [{ id: "codex", enabled: true }] };
          }
          if (args[2] === "enable") {
            return makeTogglePayload("codex", true);
          }
          throw new Error(`unexpected command: ${args.join(" ")}`);
        },
      }),
    /仍报告 enabled=true/,
  );
  assert.deepEqual(
    calls.map((args) => args[2]),
    ["disable", "list", "enable"],
  );
});

test("verifyAdaptersLive 支持无本地快照的 web 适配器（离线重投 + 无感伴侣账号核验）", () => {
  const calls = [];
  const summaries = verifyAdaptersLive({
    adapters: ["gemini-web"],
    dryRun: false,
    noT3Check: true,
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      calls.push(args);
      if (args[2] === "upgrade") {
        return makeUpgradeResponse("gemini-web");
      }
      if (args[2] === "inspect") {
        return makeInspectResponse({
          adapter: { id: "gemini-web", trust_state: "trusted" },
        });
      }
      if (args[0] === "conversation" && args[1] === "sync") {
        return { ok: true, data: { errors: [], results: [] } };
      }
      if (args[0] === "conversation" && args[1] === "list") {
        return { ok: true, data: { sessions: [] } };
      }
      if (args[0] === "account" && args[1] === "list") {
        return {
          ok: true,
          data: [
            {
              id: "acc-gem-1",
              domain: "web",
              auth_type: "companion_bridge",
              status: "active",
            },
          ],
        };
      }
      if (args[0] === "account" && args[1] === "verify") {
        return { ok: true, data: { account_id: "acc-gem-1", status: "active" } };
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });

  assert.equal(summaries[0].adapterId, "gemini-web");
  assert.deepEqual(summaries[0].webVerification, {
    mode: "companion_offline_reprojection",
    cachedSources: 0,
    companionAccountCount: 1,
    verifiedAccountCount: 1,
  });
  assert.ok(calls.some((args) => args[0] === "account" && args[1] === "verify"));
});

test("verifyAdaptersLive 允许已启用的 web 适配器在尚无伴侣数据源时继续完成核验", () => {
  const summaries = verifyAdaptersLive({
    adapters: ["doubao-web"],
    dryRun: false,
    noT3Check: true,
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      if (args[2] === "upgrade") {
        return makeUpgradeResponse("doubao-web");
      }
      if (args[2] === "inspect") {
        return makeInspectResponse({
          adapter: { id: "doubao-web", trust_state: "trusted", enabled: true },
        });
      }
      if (args[0] === "conversation" && args[1] === "sync") {
        return {
          ok: false,
          error: {
            code: "SYNC_FAILED",
            message:
              "failed to synchronize conversations: no matching conversation sources for adapter 'doubao-web'; install or enable the plugin first",
          },
        };
      }
      if (args[0] === "conversation" && args[1] === "list") {
        return { ok: true, data: { sessions: [] } };
      }
      if (args[0] === "account" && args[1] === "list") {
        return { ok: true, data: [] };
      }
      throw new Error(`unexpected command: ${args.join(" ")}`);
    },
  });

  assert.equal(summaries[0].adapterId, "doubao-web");
  assert.deepEqual(summaries[0].webVerification, {
    mode: "companion_offline_reprojection",
    cachedSources: 0,
    companionAccountCount: 0,
    verifiedAccountCount: 0,
  });
});

test("verifyAdaptersLive 对未启用的 web 适配器遇到 no matching conversation sources 时仍 fail-closed 报错", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["doubao-web"],
        dryRun: false,
        noT3Check: true,
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "upgrade") {
            return makeUpgradeResponse("doubao-web");
          }
          if (args[2] === "inspect") {
            return makeInspectResponse({
              adapter: { id: "doubao-web", trust_state: "trusted", enabled: false },
            });
          }
          if (args[0] === "conversation" && args[1] === "sync") {
            return {
              ok: false,
              error: {
                code: "SYNC_FAILED",
                message:
                  "failed to synchronize conversations: no matching conversation sources for adapter 'doubao-web'; install or enable the plugin first",
              },
            };
          }
          throw new Error(`unexpected command: ${args.join(" ")}`);
        },
      }),
    /conversation sync 返回失败/,
  );
});

test("verifyAdapterToggleContract disable 失败时直接暴露错误且不写回", () => {
  const calls = [];
  assert.throws(
    () =>
      verifyAdapterToggleContract({
        adapterId: "codex",
        logger: { log() {} },
        runAiwc: (args) => {
          calls.push(args);
          return { ok: false, error: { code: "INVALID_PARAMETER", message: "bad id" } };
        },
      }),
    /adapter disable 返回失败/,
  );
  assert.equal(calls.length, 1);
});
