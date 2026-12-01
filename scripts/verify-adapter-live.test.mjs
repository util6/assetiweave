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
  verifyAdaptersLive,
} from "./verify-adapter-live.mjs";

const AVAILABLE_ADAPTERS = [...LOCAL_SESSION_ADAPTERS, ...WEB_ADAPTERS];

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

test("detectChangedAdapters 识别单适配器、多适配器、重命名及 common 扩散", () => {
  assert.deepEqual(detectChangedAdapters("", AVAILABLE_ADAPTERS), []);

  assert.deepEqual(
    detectChangedAdapters(" M builtin-assets/adapters/codex/adapter.mjs\n", AVAILABLE_ADAPTERS),
    ["codex"],
  );

  assert.deepEqual(
    detectChangedAdapters(
      [
        " M builtin-assets/adapters/antigravity/adapter.mjs",
        "R  builtin-assets/adapters/old-name/x.mjs -> builtin-assets/adapters/opencode/src/x.mjs",
        "?? builtin-assets/adapters/zcode/src/new.mjs",
      ].join("\n"),
      AVAILABLE_ADAPTERS,
    ),
    ["antigravity", "opencode", "zcode"],
  );

  assert.deepEqual(
    detectChangedAdapters(
      " M builtin-assets/adapters/common/payload-policy.mjs\n",
      AVAILABLE_ADAPTERS,
    ),
    [...LOCAL_SESSION_ADAPTERS].sort(),
  );

  assert.deepEqual(
    detectChangedAdapters(
      " M builtin-assets/adapters/common/web-plugin-sdk.cjs\n",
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

test("verifyAdaptersLive 完整通过：register -> inspect 哈希一致 -> sync -> T3 outline 核验", () => {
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
      if (args[2] === "register") {
        return {
          ok: true,
          data: {
            registered: [
              {
                adapter_id: "antigravity",
                version: "1.8.1",
                content_hash: "hash-new-1234",
                snapshot_path: "~/.assetiweave/packages/antigravity/1.8.1",
                upgraded: true,
              },
            ],
          },
        };
      }
      if (args[2] === "inspect") {
        return {
          ok: true,
          data: {
            adapter: { id: "antigravity", trust_state: "trusted" },
            package: {
              runtime_ready: true,
              installed_content_hash: "hash-new-1234",
            },
          },
        };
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
                session_count: 10,
                changed_session_count: 1,
                skipped_session_count: 9,
                succeeded_external_ids: ["t3code:thread-42"],
              },
            ],
          },
        };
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
  assert.equal(summaries[0].t3Check.status, "verified");
  assert.equal(summaries[0].t3Check.syncedInThisRun, true);
  assert.equal(summaries[0].t3Check.matchedOutline.totalTurns, 3);
});

test("verifyAdaptersLive 拒绝运行时哈希不一致或未受信任的注册状态", () => {
  assert.throws(
    () =>
      verifyAdaptersLive({
        adapters: ["antigravity"],
        dryRun: false,
        threadId: "thread-42",
        runtimeAdapter: "antigravity",
        logger: { log() {}, warn() {} },
        runAiwc: (args) => {
          if (args[2] === "register") {
            return {
              ok: true,
              data: {
                registered: [{ adapter_id: "antigravity", content_hash: "hash-new" }],
              },
            };
          }
          return {
            ok: true,
            data: {
              adapter: { trust_state: "trusted" },
              package: { runtime_ready: true, installed_content_hash: "hash-old" },
            },
          };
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
          if (args[2] === "register") {
            return { ok: true, data: { registered: [{ adapter_id: "antigravity" }] } };
          }
          return {
            ok: true,
            data: {
              adapter: { trust_state: "untrusted" },
              package: { runtime_ready: true },
            },
          };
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
          if (args[2] === "register") {
            return { ok: true, data: { registered: [{ adapter_id: "antigravity" }] } };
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
          if (args[2] === "register") {
            return { ok: true, data: { registered: [{ adapter_id: "antigravity" }] } };
          }
          if (args[2] === "inspect") {
            return {
              ok: true,
              data: { adapter: { trust_state: "trusted" }, package: { runtime_ready: true } },
            };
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
      if (args[2] === "register") {
        return { ok: true, data: { registered: [{ adapter_id: "codex" }] } };
      }
      if (args[2] === "inspect") {
        return {
          ok: true,
          data: { adapter: { trust_state: "trusted" }, package: { runtime_ready: true } },
        };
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
          if (args[2] === "register") {
            return { ok: true, data: { registered: [{ adapter_id: "codex" }] } };
          }
          if (args[2] === "inspect") {
            return {
              ok: true,
              data: { adapter: { trust_state: "trusted" }, package: { runtime_ready: true } },
            };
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

test("verifyAdaptersLive dry-run 透传 --dry-run 且跳过 inspect", () => {
  const calls = [];
  const summaries = verifyAdaptersLive({
    adapters: ["antigravity"],
    dryRun: true,
    threadId: "thread-42",
    runtimeAdapter: "antigravity",
    logger: { log() {}, warn() {} },
    runAiwc: (args) => {
      calls.push(args);
      if (args[2] === "register") {
        assert.ok(args.includes("--dry-run"));
        assert.ok(!args.includes("--yes"));
        return {
          ok: true,
          data: { registered: [{ adapter_id: "antigravity", version: "1.8.1" }] },
        };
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
