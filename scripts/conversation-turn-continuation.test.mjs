import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  loadContinuationPolicy,
  mergeInterruptedTurns,
  validateSafeRegexPattern,
} from "../builtin-assets/adapters/common/payload-policy.mjs";
import {
  turnAwaitsUserInput,
  turnHasAnswer,
} from "../builtin-assets/adapters/common/payload-policy/turn-continuation-engine.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const enginePath = path.join(
  repositoryRoot,
  "builtin-assets/adapters/common/payload-policy/turn-continuation-engine.mjs",
);
const policyPath = path.join(
  repositoryRoot,
  "builtin-assets/adapters/common/payload-policy/turn-continuation-policy.mjs",
);

const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-turn-continuation-"));
const defaultTestHome = path.join(tempRoot, "default-home");
fs.mkdirSync(defaultTestHome, { recursive: true });
const previousHome = process.env.ASSETIWEAVE_HOME;
process.env.ASSETIWEAVE_HOME = defaultTestHome;

test.after(() => {
  if (previousHome === undefined) delete process.env.ASSETIWEAVE_HOME;
  else process.env.ASSETIWEAVE_HOME = previousHome;
  fs.rmSync(tempRoot, { force: true, recursive: true });
});

const missingOverridePath = path.join(tempRoot, "does-not-exist", "turn-continuation.json");
const defaultRulesJson = JSON.parse(
  fs.readFileSync(
    path.join(repositoryRoot, "builtin-assets/adapters/common/payload-policy/turn-continuation-rules.json"),
    "utf8",
  ),
);

function loadDefaultPolicy() {
  return loadContinuationPolicy({ overridePath: missingOverridePath });
}

function answerPart(text = "已完成。", extra = {}) {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: "codex.answer",
      semantic_role: "answer",
      renderer: "markdown",
    },
    metadata_json: null,
    ...extra,
  };
}

function reasoningPart(text = "正在分析问题...") {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: "codex.reasoning",
      semantic_role: "reasoning",
      renderer: "markdown",
    },
    metadata_json: null,
  };
}

function commandPart(command = "pnpm test", extra = {}) {
  return {
    role: "tool",
    kind: "command",
    text: null,
    command,
    cwd: "/tmp/project",
    status: "completed",
    exit_code: 0,
    source_execution_id: "exec-1",
    content_card: {
      schema_version: 1,
      kind: "codex.command",
      semantic_role: "command",
      renderer: "terminal",
    },
    metadata_json: null,
    ...extra,
  };
}

function toolPart(name, metadata = {}, extra = {}) {
  return {
    role: "tool",
    kind: "tool",
    text: `tool:${name}`,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: "codex.tool",
      semantic_role: "tool",
      renderer: "markdown",
    },
    metadata_json: JSON.stringify({ name, tool_name: name, ...metadata }),
    ...extra,
  };
}

function usageValues({
  input = 0,
  cacheRead = 0,
  cacheWrite = 0,
  reasoning = 0,
  output = 0,
  cost,
} = {}) {
  const value = {
    input_tokens: input,
    cache_read_tokens: cacheRead,
    cache_write_tokens: cacheWrite,
    reasoning_tokens: reasoning,
    output_tokens: output,
  };
  if (cost !== undefined) value.host_reported_cost = cost;
  return value;
}

function makeTurn({
  text = "",
  parts = [],
  index = 0,
  started_at = "2026-12-24T10:00:00Z",
  ended_at = "2026-12-24T10:00:05Z",
  model = "gpt-test",
  usage,
  rest = {},
} = {}) {
  const turn = {
    external_id: `turn-${index}`,
    turn_index: index,
    user_text: text,
    title: null,
    started_at,
    ended_at,
    model,
    parts,
    ...rest,
  };
  if (usage !== undefined) turn.usage = usage;
  return turn;
}

function makeSession(turns, extra = {}) {
  return {
    external_id: "session-1",
    title: "Fixture session",
    started_at: "2026-12-24T09:59:00Z",
    updated_at: "2026-12-24T11:00:00Z",
    execution_origin: "user",
    turns,
    ...extra,
  };
}

function separatorParts(turn) {
  return (Array.isArray(turn?.parts) ? turn.parts : []).filter((part) => {
    if (typeof part?.metadata_json !== "string") return false;
    try {
      return JSON.parse(part.metadata_json).continuation_merged === true;
    } catch {
      return false;
    }
  });
}

function withEnvHome(homeDir, callback) {
  const prior = process.env.ASSETIWEAVE_HOME;
  if (homeDir === undefined) delete process.env.ASSETIWEAVE_HOME;
  else process.env.ASSETIWEAVE_HOME = homeDir;
  try {
    return callback();
  } finally {
    if (prior === undefined) delete process.env.ASSETIWEAVE_HOME;
    else process.env.ASSETIWEAVE_HOME = prior;
  }
}

function captureStderr(callback) {
  const messages = [];
  const originalWrite = process.stderr.write;
  process.stderr.write = (chunk, ...args) => {
    messages.push(String(chunk));
    const trailing = args.at(-1);
    if (typeof trailing === "function") trailing();
    return true;
  };
  try {
    const result = callback();
    return { result, messages };
  } finally {
    process.stderr.write = originalWrite;
  }
}

test("Default continuation policy is loaded from JSON with a deterministic hash", () => {
  const first = loadDefaultPolicy();
  const second = loadDefaultPolicy();

  assert.match(first.policyHash, /^[0-9a-f]{12}$/);
  assert.equal(first.policyHash, second.policyHash);
  assert.deepEqual(first.rules, second.rules);
  assert.deepEqual(first.rules, defaultRulesJson);
  assert.equal(first.source.overrideApplied, false);
  assert.equal(first.source.fallbackReason, "missing");
  assert.equal(first.rules.enabled, true);
  assert.equal(first.rules.max_prompt_chars, 48);
  assert.equal(first.rules.separator_mode, "ambient_folded");
  assert.ok(first.rules.protocol_resume_prefixes.includes("Continue where you left off. Your last turn was cut short"));
  assert.ok(first.rules.exact_phrases.includes("继续"));
  assert.ok(first.rules.safe_regex_patterns.length === 2);
  assert.ok(first.rules.reject_if_contains.includes("，"));
});

test("Engine and policy sources stay data-driven with no hardcoded vocabulary or forbidden loaders", () => {
  const rules = defaultRulesJson;
  const engineSource = fs.readFileSync(enginePath, "utf8");
  const policySource = fs.readFileSync(policyPath, "utf8");
  const forbiddenLiterals = [
    ...rules.protocol_resume_prefixes,
    ...rules.exact_phrases,
    ...rules.safe_regex_patterns,
    ...rules.reject_if_contains,
  ].filter((literal) => typeof literal === "string" && literal.length >= 2);

  const containsLiteral = (source, literal) => (
    source.includes(`"${literal}"`)
    || source.includes(`'${literal}'`)
    || source.includes(`\`${literal}\``)
  );

  for (const [name, source] of [["engine", engineSource], ["policy", policySource]]) {
    for (const literal of forbiddenLiterals) {
      assert.equal(
        containsLiteral(source, literal),
        false,
        `${name} source must not hardcode continuation literal ${JSON.stringify(literal)}`,
      );
    }
    assert.equal(/\bcreateRequire\b/.test(source), false, `${name} must not use createRequire`);
    assert.equal(/\brequire\s*\(/.test(source), false, `${name} must not call require()`);
    const lineCount = source.length === 0 ? 0 : source.replace(/\r?\n$/, "").split(/\r?\n/).length;
    assert.ok(lineCount <= 500, `${name} file must stay at or below 500 lines (got ${lineCount})`);
  }
  assert.equal(/5\s*\*\s*60\s*\*\s*1000/.test(engineSource), false);
  assert.equal(/time\s*window|gapMs\s*<=/.test(engineSource), false);
});

test("ProtocolResume merges long T3 Code continuation prompts beyond max_prompt_chars", () => {
  const policy = loadDefaultPolicy();
  const resumeText = "Continue where you left off. Your last turn was cut short by a network error. Please inspect the partially written files and finish the migration without dropping existing changes.";
  assert.ok(resumeText.length > policy.rules.max_prompt_chars);

  const prev = makeTurn({
    text: "实现登录接口",
    parts: [reasoningPart(), commandPart()],
    index: 0,
    started_at: "2026-12-24T09:00:00Z",
    ended_at: "2026-12-24T09:01:00Z",
    model: null,
  });
  const next = makeTurn({
    text: resumeText,
    parts: [answerPart("登录接口已完成。")],
    index: 1,
    started_at: "2026-12-24T10:29:00Z",
    ended_at: "2026-12-24T10:30:00Z",
    model: "claude-sonnet-4",
  });
  const session = makeSession([prev, next]);

  const returned = mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });

  assert.equal(returned, session);
  assert.equal(session.turns.length, 1);
  const merged = session.turns[0];
  assert.equal(merged.turn_index, 0);
  assert.equal(merged.user_text, "实现登录接口");
  assert.equal(merged.started_at, "2026-12-24T09:00:00Z");
  assert.equal(merged.ended_at, "2026-12-24T10:30:00Z");
  assert.equal(merged.model, "claude-sonnet-4");
  assert.equal(merged.parts.at(-1).text, "登录接口已完成。");

  const separators = separatorParts(merged);
  assert.equal(separators.length, 1);
  const separator = separators[0];
  assert.equal(separator.role, "assistant");
  assert.equal(separator.kind, "text");
  assert.deepEqual(separator.content_card, {
    schema_version: 1,
    kind: "codex.ambient",
    semantic_role: "ambient",
    renderer: "compact_action",
  });
  const metadata = JSON.parse(separator.metadata_json);
  assert.equal(metadata.continuation_merged, true);
  assert.equal(metadata.continuation_strategy, "ProtocolResume");
  assert.ok(metadata.merged_prompt_preview.startsWith("Continue where you left off."));
  assert.ok(metadata.merged_prompt_preview.length <= 100);
  assert.equal(metadata.merged_started_at, "2026-12-24T10:29:00Z");
});

test("DuplicateDeadTurn merges whitespace-normalized repeated dead turns and honors policy flags", () => {
  const policy = loadDefaultPolicy();
  const prev = makeTurn({
    text: "帮我修复登录页面的样式\n问题",
    parts: [reasoningPart()],
    index: 0,
  });
  const next = makeTurn({
    text: "帮我修复登录页面的样式    问题",
    parts: [],
    index: 1,
  });
  const session = makeSession([prev, next]);

  mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });

  assert.equal(session.turns.length, 1);
  assert.equal(session.turns[0].user_text, "帮我修复登录页面的样式\n问题");
  assert.equal(separatorParts(session.turns[0]).length, 1);
  assert.equal(
    JSON.parse(separatorParts(session.turns[0])[0].metadata_json).continuation_strategy,
    "DuplicateDeadTurn",
  );

  const disabledRules = {
    ...policy.rules,
    duplicate_dead_turn: { ...policy.rules.duplicate_dead_turn, enabled: false },
  };
  const disabledSession = makeSession([
    makeTurn({ text: "同样的死轮问题", parts: [], index: 0 }),
    makeTurn({ text: "同样的死轮问题", parts: [], index: 1 }),
  ]);
  mergeInterruptedTurns(disabledSession, { adapterPrefix: "codex", policy: disabledRules });
  assert.equal(disabledSession.turns.length, 2);

  const differentSession = makeSession([
    makeTurn({ text: "帮我修复样式", parts: [], index: 0 }),
    makeTurn({ text: "帮我修复样式。", parts: [], index: 1 }),
  ]);
  mergeInterruptedTurns(differentSession, { adapterPrefix: "codex", policy });
  assert.equal(differentSession.turns.length, 2);
});

test("ExactPhrase matches normalized Chinese and English short continuation prompts", () => {
  const policy = loadDefaultPolicy();
  const phrases = [
    "继续",
    "请继续",
    "继续吧",
    "接着做",
    "继续中断的任务",
    "请继续完成未完成的任务",
    "continue",
    "Continue!",
    "  Go On.  ",
    "resume",
    "KEEP GOING",
    "please continue！",
  ];

  for (const phrase of phrases) {
    const session = makeSession([
      makeTurn({ text: "重构导出模块", parts: [reasoningPart()], index: 0 }),
      makeTurn({ text: phrase, parts: [answerPart("已完成重构。")], index: 1 }),
    ]);
    mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });
    assert.equal(session.turns.length, 1, `expected exact phrase ${JSON.stringify(phrase)} to merge`);
    assert.equal(
      JSON.parse(separatorParts(session.turns[0])[0].metadata_json).continuation_strategy,
      "ExactPhrase",
    );
  }

  const nonMatching = makeSession([
    makeTurn({ text: "重构导出模块", parts: [], index: 0 }),
    makeTurn({ text: "继续推进", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(nonMatching, { adapterPrefix: "codex", policy });
  assert.equal(nonMatching.turns.length, 2);
});

test("ExactPhrase wins over SafeRegex and ProtocolResume wins over DuplicateDeadTurn", () => {
  const policy = loadDefaultPolicy();

  const phraseSession = makeSession([
    makeTurn({ text: "整理文档", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(phraseSession, { adapterPrefix: "codex", policy });
  assert.equal(
    JSON.parse(separatorParts(phraseSession.turns[0])[0].metadata_json).continuation_strategy,
    "ExactPhrase",
  );

  const protocolText = "Continue where you left off. Your last turn was cut short";
  const duplicateAndProtocol = makeSession([
    makeTurn({ text: protocolText, parts: [], index: 0 }),
    makeTurn({ text: protocolText, parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(duplicateAndProtocol, { adapterPrefix: "codex", policy });
  assert.equal(duplicateAndProtocol.turns.length, 1);
  assert.equal(
    JSON.parse(separatorParts(duplicateAndProtocol.turns[0])[0].metadata_json).continuation_strategy,
    "ProtocolResume",
  );
});

test("SafeRegex matches bounded patterns and enforces max_prompt_chars", () => {
  const policy = loadDefaultPolicy();
  const positive = [
    "请继续完成上面的任务",
    "继续完成任务",
    "Continue work",
    "Please continue the task.",
  ];
  for (const phrase of positive) {
    const session = makeSession([
      makeTurn({ text: "分析日志", parts: [], index: 0 }),
      makeTurn({ text: phrase, parts: [answerPart("分析完成。")], index: 1 }),
    ]);
    mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });
    assert.equal(session.turns.length, 1, `expected regex phrase ${JSON.stringify(phrase)} to merge`);
    assert.equal(
      JSON.parse(separatorParts(session.turns[0])[0].metadata_json).continuation_strategy,
      "SafeRegex",
    );
  }

  const tightRules = { ...policy.rules, max_prompt_chars: 4 };
  const tooLong = makeSession([
    makeTurn({ text: "分析日志", parts: [], index: 0 }),
    makeTurn({ text: "请继续完成上面的任务", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(tooLong, { adapterPrefix: "codex", policy: tightRules });
  assert.equal(tooLong.turns.length, 2);
});

test("Constraint-bearing short prompts are rejected and never merged", () => {
  const policy = loadDefaultPolicy();
  const constrained = [
    "继续，数据应该从后往前读",
    "不要推进落地，先看日志",
    "继续 but validate first",
    "Continue instead",
    "继续完成上面的任务，先备份",
    "继续但是先别提交",
    "请继续不过我还没准备好",
    "resume 改为只读模式",
    "continue with do not change code",
  ];

  for (const phrase of constrained) {
    const session = makeSession([
      makeTurn({ text: "推进迁移", parts: [], index: 0 }),
      makeTurn({ text: phrase, parts: [answerPart("收到。")], index: 1 }),
    ]);
    mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });
    assert.equal(
      session.turns.length,
      2,
      `expected constraint-bearing prompt ${JSON.stringify(phrase)} to stay separate`,
    );
    assert.equal(turnHasAnswer(session.turns[0]), false);
  }
});

test("Chained folding merges three interrupted turns, accumulates usage, and renumbers turns", () => {
  const policy = loadDefaultPolicy();
  const t0 = makeTurn({
    text: "实现登录接口",
    parts: [reasoningPart("先梳理接口"), commandPart("pnpm test")],
    index: 0,
    started_at: "2026-12-24T10:00:00Z",
    ended_at: "2026-12-24T10:00:05Z",
    model: null,
    usage: usageValues({ input: 100, cacheRead: 5, cacheWrite: 2, reasoning: 7, output: 20, cost: 0.1 }),
  });
  const t1 = makeTurn({
    text: "继续",
    parts: [reasoningPart("继续执行")],
    index: 1,
    started_at: "2026-12-24T10:05:00Z",
    ended_at: "2026-12-24T10:05:02Z",
    model: "claude-model-a",
    usage: undefined,
  });
  const t2 = makeTurn({
    text: "继续",
    parts: [answerPart("最终完成。")],
    index: 2,
    started_at: "2026-12-24T10:10:00Z",
    ended_at: "2026-12-24T10:10:30Z",
    model: "claude-model-b",
    usage: usageValues({ input: 50, cacheRead: 1, cacheWrite: 1, reasoning: 3, output: 30, cost: 0.2 }),
  });
  const t3 = makeTurn({
    text: "另一个问题",
    parts: [answerPart("另一个回答")],
    index: 3,
    started_at: "2026-12-24T11:00:00Z",
    ended_at: "2026-12-24T11:00:10Z",
    model: "gpt-other",
  });
  const session = makeSession([t0, t1, t2, t3]);

  mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });

  assert.equal(session.turns.length, 2);
  const merged = session.turns[0];
  assert.equal(merged.turn_index, 0);
  assert.equal(merged.user_text, "实现登录接口");
  assert.equal(merged.started_at, "2026-12-24T10:00:00Z");
  assert.equal(merged.ended_at, "2026-12-24T10:10:30Z");
  assert.equal(merged.model, "claude-model-a");
  assert.deepEqual(merged.usage, {
    input_tokens: 150,
    cache_read_tokens: 6,
    cache_write_tokens: 3,
    reasoning_tokens: 10,
    output_tokens: 50,
    host_reported_cost: 0.3,
  });

  const separators = separatorParts(merged);
  assert.equal(separators.length, 2);
  assert.deepEqual(
    separators.map((part) => JSON.parse(part.metadata_json).continuation_strategy),
    ["ExactPhrase", "ExactPhrase"],
  );
  assert.deepEqual(
    separators.map((part) => JSON.parse(part.metadata_json).merged_prompt_preview),
    ["继续", "继续"],
  );
  assert.deepEqual(
    separators.map((part) => JSON.parse(part.metadata_json).merged_started_at),
    ["2026-12-24T10:05:00Z", "2026-12-24T10:10:00Z"],
  );
  assert.equal(merged.parts.length, t0.parts.length + 1 + t1.parts.length + 1 + t2.parts.length);
  assert.equal(merged.parts.at(-1).text, "最终完成。");

  const untouched = session.turns[1];
  assert.equal(untouched.turn_index, 1);
  assert.equal(untouched.external_id, "turn-3");
  assert.equal(untouched.user_text, "另一个问题");
  assert.deepEqual(untouched.parts, t3.parts);
  assert.equal(t0.parts.length, 2, "source turns are not mutated in place");
});

test("Usage merging preserves one-sided usage, ignores all-zero usage, and falls back model", () => {
  const policy = loadDefaultPolicy();
  const nonzeroUsage = usageValues({ input: 10, cacheRead: 2, cacheWrite: 1, reasoning: 4, output: 6, cost: 0.25 });

  const nextOnly = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0, model: null, usage: undefined }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1, model: "next-model", usage: nonzeroUsage }),
  ]);
  mergeInterruptedTurns(nextOnly, { adapterPrefix: "codex", policy });
  assert.deepEqual(nextOnly.turns[0].usage, nonzeroUsage);
  assert.equal(nextOnly.turns[0].model, "next-model");

  const prevOnly = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0, model: "prev-model", usage: nonzeroUsage }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1, model: null, usage: undefined }),
  ]);
  mergeInterruptedTurns(prevOnly, { adapterPrefix: "codex", policy });
  assert.deepEqual(prevOnly.turns[0].usage, nonzeroUsage);
  assert.equal(prevOnly.turns[0].model, "prev-model");

  const zeroUsage = usageValues();
  const allZero = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0, usage: zeroUsage }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1, usage: zeroUsage }),
  ]);
  mergeInterruptedTurns(allZero, { adapterPrefix: "codex", policy });
  assert.equal("usage" in allZero.turns[0], false);

  const zeroWithMissing = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0, usage: zeroUsage }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1, usage: undefined }),
  ]);
  mergeInterruptedTurns(zeroWithMissing, { adapterPrefix: "codex", policy });
  assert.equal("usage" in zeroWithMissing.turns[0], false);
});

test("Long intervals and negative time deltas still merge, choosing the latest ended_at", () => {
  const policy = loadDefaultPolicy();

  const longGap = makeSession([
    makeTurn({
      text: "跑迁移脚本",
      parts: [],
      index: 0,
      started_at: "2026-12-24T10:00:00Z",
      ended_at: "2026-12-24T10:00:00Z",
    }),
    makeTurn({
      text: "继续",
      parts: [answerPart()],
      index: 1,
      started_at: "2026-12-24T11:29:00Z",
      ended_at: "2026-12-24T11:29:40Z",
    }),
  ]);
  mergeInterruptedTurns(longGap, { adapterPrefix: "codex", policy });
  assert.equal(longGap.turns.length, 1);
  assert.equal(longGap.turns[0].ended_at, "2026-12-24T11:29:40Z");

  const negativeDelta = makeSession([
    makeTurn({
      text: "跑迁移脚本",
      parts: [],
      index: 0,
      started_at: "2026-12-24T10:00:00Z",
      ended_at: "2026-12-24T10:00:05Z",
    }),
    makeTurn({
      text: "请继续",
      parts: [answerPart()],
      index: 1,
      started_at: "2026-12-24T09:58:30Z",
      ended_at: "2026-12-24T09:58:40Z",
    }),
  ]);
  mergeInterruptedTurns(negativeDelta, { adapterPrefix: "codex", policy });
  assert.equal(negativeDelta.turns.length, 1);
  assert.equal(negativeDelta.turns[0].started_at, "2026-12-24T10:00:00Z");
  assert.equal(negativeDelta.turns[0].ended_at, "2026-12-24T10:00:05Z");
});

test("Silent separator mode concatenates parts without an ambient card", () => {
  const policy = loadDefaultPolicy();
  const silentRules = { ...policy.rules, separator_mode: "silent" };
  const prevParts = [reasoningPart()];
  const nextParts = [answerPart("静默完成。")];
  const session = makeSession([
    makeTurn({ text: "执行任务", parts: prevParts, index: 0 }),
    makeTurn({ text: "继续", parts: nextParts, index: 1 }),
  ]);

  mergeInterruptedTurns(session, { adapterPrefix: "codex", policy: silentRules });

  assert.equal(session.turns.length, 1);
  const merged = session.turns[0];
  assert.equal(separatorParts(merged).length, 0);
  assert.equal(merged.parts.length, prevParts.length + nextParts.length);
  assert.equal(merged.parts[0], prevParts[0]);
  assert.equal(merged.parts.at(-1).text, "静默完成。");
});

test("Structural gate refuses to merge when the previous turn already has an answer", () => {
  const policy = loadDefaultPolicy();

  const answered = makeSession([
    makeTurn({ text: "问题", parts: [answerPart("已经给出答案")], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart("下一轮")], index: 1 }),
  ]);
  mergeInterruptedTurns(answered, { adapterPrefix: "codex", policy });
  assert.equal(answered.turns.length, 2);
  assert.equal(answered.turns[0].turn_index, 0);
  assert.equal(turnHasAnswer(answered.turns[0]), true);

  const plainAssistant = makeTurn({
    text: "问题",
    parts: [{
      role: "assistant",
      kind: "text",
      text: "已经回答",
      content_card: null,
      metadata_json: null,
    }],
  });
  assert.equal(turnHasAnswer(plainAssistant), true);

  const explicitFinal = makeTurn({
    text: "问题",
    parts: [
      {
        ...reasoningPart("思考"),
        metadata_json: JSON.stringify({ is_final_answer: true }),
      },
      toolPart("ask_question"),
    ],
  });
  assert.equal(turnHasAnswer(explicitFinal), true);
  const explicitSession = makeSession([
    explicitFinal,
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(explicitSession, { adapterPrefix: "codex", policy });
  assert.equal(explicitSession.turns.length, 2);

  const explicitEmpty = makeTurn({
    text: "问题",
    parts: [{
      role: "assistant",
      kind: "text",
      text: "   ",
      content_card: { schema_version: 1, kind: "codex.reasoning", semantic_role: "reasoning" },
      metadata_json: JSON.stringify({ is_final_answer: true }),
    }],
  });
  assert.equal(turnHasAnswer(explicitEmpty), false);

  const afterCommand = makeTurn({
    text: "问题",
    parts: [commandPart(), answerPart("命令后的回答")],
  });
  assert.equal(turnHasAnswer(afterCommand), true);

  const beforeCommand = makeTurn({
    text: "问题",
    parts: [{
      role: "assistant",
      kind: "text",
      text: "我先检查一下配置",
      content_card: null,
      metadata_json: null,
    }, commandPart()],
  });
  assert.equal(turnHasAnswer(beforeCommand), false);

  const reasoningOnly = makeTurn({
    text: "问题",
    parts: [reasoningPart("分析中"), commandPart()],
  });
  assert.equal(turnHasAnswer(reasoningOnly), false);

  const reasoningSession = makeSession([
    reasoningOnly,
    makeTurn({ text: "继续", parts: [answerPart("完成。")], index: 1 }),
  ]);
  mergeInterruptedTurns(reasoningSession, { adapterPrefix: "codex", policy });
  assert.equal(reasoningSession.turns.length, 1);
});

test("Structural gate refuses to merge when the previous turn awaits user input", () => {
  const policy = loadDefaultPolicy();
  const toolNames = ["ask_question", "question", "ask_user", "request_user_input", "AskUserQuestion"];
  const followUps = ["可以", "ok", "all", "继续"];

  for (const toolName of toolNames) {
    for (const followUp of followUps) {
      const prev = makeTurn({
        text: "需要确认是否继续推进",
        parts: [reasoningPart("准备提问"), toolPart(toolName)],
        index: 0,
      });
      assert.equal(turnAwaitsUserInput(prev), true, `expected ${toolName} to await input`);
      const session = makeSession([
        prev,
        makeTurn({ text: followUp, parts: [answerPart("收到。")], index: 1 }),
      ]);
      mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });
      assert.equal(
        session.turns.length,
        2,
        `must not merge ${JSON.stringify(followUp)} after ${toolName}`,
      );
    }
  }

  const metadataOnly = makeTurn({
    text: "等待人类决策",
    parts: [{
      role: "tool",
      kind: "tool",
      text: "choose an option",
      content_card: { schema_version: 1, kind: "codex.tool", semantic_role: "tool" },
      metadata_json: JSON.stringify({ tool_name: "question" }),
    }],
  });
  assert.equal(turnAwaitsUserInput(metadataOnly), true);

  const camelTool = makeTurn({
    text: "等待确认",
    parts: [{
      role: "tool",
      kind: "tool",
      text: "pick one",
      tool_name: "AskUserQuestion",
      content_card: null,
      metadata_json: null,
    }],
  });
  assert.equal(turnAwaitsUserInput(camelTool), true);

  const awaitingFlagTurn = makeTurn({ text: "等待中", parts: [], rest: { awaiting_user_input: true } });
  assert.equal(turnAwaitsUserInput(awaitingFlagTurn), true);
  const awaitingFlagSession = makeSession([
    awaitingFlagTurn,
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(awaitingFlagSession, { adapterPrefix: "codex", policy });
  assert.equal(awaitingFlagSession.turns.length, 2);

  const awaitingFlagPart = makeTurn({
    text: "等待中",
    parts: [{
      role: "tool",
      kind: "tool",
      text: "pending decision",
      content_card: { schema_version: 1, kind: "codex.tool", semantic_role: "tool" },
      metadata_json: JSON.stringify({ awaiting_user_input: true }),
    }],
  });
  assert.equal(turnAwaitsUserInput(awaitingFlagPart), true);

  const questionCardKind = makeTurn({
    text: "等待中",
    parts: [{
      role: "tool",
      kind: "tool",
      text: "confirm?",
      content_card: { schema_version: 1, kind: "opencode.question", semantic_role: "question" },
      metadata_json: null,
    }],
  });
  assert.equal(turnAwaitsUserInput(questionCardKind), true);

  const normalTool = makeTurn({ text: "正常工具", parts: [toolPart("read_file")] });
  assert.equal(turnAwaitsUserInput(normalTool), false);
});

test("System-triggered turns and child sessions are protected, except ProtocolResume", () => {
  const policy = loadDefaultPolicy();

  const systemNext = makeSession([
    makeTurn({ text: "普通任务", parts: [], index: 0 }),
    makeTurn({
      text: "继续",
      parts: [answerPart()],
      index: 1,
      rest: { prompt_kind: "system" },
    }),
  ]);
  mergeInterruptedTurns(systemNext, { adapterPrefix: "codex", policy });
  assert.equal(systemNext.turns.length, 2);

  const systemPrev = makeSession([
    makeTurn({
      text: "系统触发",
      parts: [],
      index: 0,
      rest: { prompt_kind: "system" },
    }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(systemPrev, { adapterPrefix: "codex", policy });
  assert.equal(systemPrev.turns.length, 2);

  const systemProtocolResume = makeSession([
    makeTurn({ text: "普通任务", parts: [], index: 0 }),
    makeTurn({
      text: "Continue where you left off. Your last turn was cut short by timeout",
      parts: [answerPart()],
      index: 1,
      rest: { prompt_kind: "system" },
    }),
  ]);
  mergeInterruptedTurns(systemProtocolResume, { adapterPrefix: "codex", policy });
  assert.equal(systemProtocolResume.turns.length, 1);
  assert.equal(
    JSON.parse(separatorParts(systemProtocolResume.turns[0])[0].metadata_json).continuation_strategy,
    "ProtocolResume",
  );

  const childSession = makeSession([
    makeTurn({ text: "子代理任务", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ], { execution_origin: "subagent" });
  const childSnapshot = structuredClone(childSession);
  mergeInterruptedTurns(childSession, { adapterPrefix: "codex", policy });
  assert.deepEqual(childSession, childSnapshot);

  const hiddenSession = makeSession([
    makeTurn({ text: "隐藏任务", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ], { user_visible: false });
  mergeInterruptedTurns(hiddenSession, { adapterPrefix: "codex", policy });
  assert.equal(hiddenSession.turns.length, 2);

  const delegatedSession = makeSession([
    makeTurn({ text: "委派任务", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ], { execution_purpose: JSON.stringify({ kind: "delegate_task", parent_external_id: "p-1" }) });
  mergeInterruptedTurns(delegatedSession, { adapterPrefix: "codex", policy });
  assert.equal(delegatedSession.turns.length, 2);

  const subagentTurnSession = makeSession([
    makeTurn({ text: "子代理轮", parts: [], index: 0, rest: { turn_kind: "subagent" } }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(subagentTurnSession, { adapterPrefix: "codex", policy });
  assert.equal(subagentTurnSession.turns.length, 2);
});

test("Unrelated prompts, malformed sessions, and missing parts never crash or over-merge", () => {
  const policy = loadDefaultPolicy();

  const unrelated = makeSession([
    makeTurn({ text: "修复构建", parts: [], index: 0 }),
    makeTurn({
      text: "帮我分析一下为什么测试套件在 Windows 上偶发超时",
      parts: [answerPart()],
      index: 1,
    }),
  ]);
  mergeInterruptedTurns(unrelated, { adapterPrefix: "codex", policy });
  assert.equal(unrelated.turns.length, 2);

  for (const nextText of ["好的", "继续完成任务并顺便重构整个项目模块结构吧", "   "]) {
    const session = makeSession([
      makeTurn({ text: "修复构建", parts: [], index: 0 }),
      makeTurn({ text: nextText, parts: [answerPart()], index: 1 }),
    ]);
    mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });
    assert.equal(session.turns.length, 2, `expected ${JSON.stringify(nextText)} not to merge`);
  }

  assert.equal(mergeInterruptedTurns(null, { policy }), null);
  const malformed = { turns: "not-an-array" };
  assert.equal(mergeInterruptedTurns(malformed, { policy }), malformed);

  const missingParts = makeSession([
    makeTurn({ text: "任务", parts: undefined, index: 0 }),
    makeTurn({ text: "继续", parts: null, index: 1 }),
  ]);
  mergeInterruptedTurns(missingParts, { adapterPrefix: "codex", policy });
  assert.equal(missingParts.turns.length, 1);
  assert.equal(separatorParts(missingParts.turns[0]).length, 1);

  const nullTurn = makeSession([
    null,
    makeTurn({ text: "任务", parts: [], index: 1 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 2 }),
  ]);
  mergeInterruptedTurns(nullTurn, { adapterPrefix: "codex", policy });
  assert.equal(nullTurn.turns.length, 2);
  assert.equal(nullTurn.turns[0], null);
  assert.equal(nullTurn.turns[1].turn_index, 1);
  assert.equal(separatorParts(nullTurn.turns[1]).length, 1);
});

test("Local override layers over builtin defaults, changes policyHash, and hot reloads", () => {
  const defaults = loadDefaultPolicy();
  const overrideHome = path.join(tempRoot, "override-home");
  const overridePath = path.join(overrideHome, "adapter-rules", "turn-continuation.json");
  fs.mkdirSync(path.dirname(overridePath), { recursive: true });
  fs.writeFileSync(
    overridePath,
    JSON.stringify({
      max_prompt_chars: 12,
      duplicate_dead_turn: { enabled: false },
      exact_phrases: ["推进"],
    }),
  );

  const first = loadContinuationPolicy({ overridePath });
  assert.equal(first.source.overrideApplied, true);
  assert.equal(first.source.overridePath, path.resolve(overridePath));
  assert.notEqual(first.policyHash, defaults.policyHash);
  assert.equal(first.rules.max_prompt_chars, 12);
  assert.equal(first.rules.duplicate_dead_turn.enabled, false);
  assert.equal(first.rules.duplicate_dead_turn.require_zero_answer, true);
  assert.equal(first.rules.duplicate_dead_turn.normalize_whitespace, true);
  assert.deepEqual(first.rules.exact_phrases, ["推进"]);
  assert.deepEqual(first.rules.protocol_resume_prefixes, defaults.rules.protocol_resume_prefixes);
  assert.equal(first.rules.separator_mode, "ambient_folded");

  const repeated = loadContinuationPolicy({ overridePath });
  assert.equal(repeated.policyHash, first.policyHash);

  fs.writeFileSync(
    overridePath,
    JSON.stringify({
      max_prompt_chars: 12,
      duplicate_dead_turn: { enabled: false },
      exact_phrases: ["推进", "继续跟进"],
    }),
  );
  const second = loadContinuationPolicy({ overridePath });
  assert.notEqual(second.policyHash, first.policyHash);
  assert.deepEqual(second.rules.exact_phrases, ["推进", "继续跟进"]);

  fs.writeFileSync(
    overridePath,
    JSON.stringify({
      max_prompt_chars: 12,
      duplicate_dead_turn: { enabled: false },
      exact_phrases: ["推进"],
    }),
  );
  assert.equal(loadContinuationPolicy({ overridePath }).policyHash, first.policyHash);

  const mergedPromoted = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "推进", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(mergedPromoted, { adapterPrefix: "codex", policy: first });
  assert.equal(mergedPromoted.turns.length, 1);

  const defaultPhraseDisabled = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "继续吧", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(defaultPhraseDisabled, { adapterPrefix: "codex", policy: first });
  assert.equal(defaultPhraseDisabled.turns.length, 2);

  const duplicateDisabled = makeSession([
    makeTurn({ text: "重复内容", parts: [], index: 0 }),
    makeTurn({ text: "重复内容", parts: [], index: 1 }),
  ]);
  mergeInterruptedTurns(duplicateDisabled, { adapterPrefix: "codex", policy: first });
  assert.equal(duplicateDisabled.turns.length, 2);
});

test("Original prompt and user_text fields are preserved across folds", () => {
  const policy = loadDefaultPolicy();

  const promptOnly = {
    external_id: "turn-0",
    turn_index: 0,
    prompt: "原始提问字段",
    started_at: "2026-12-24T10:00:00Z",
    ended_at: "2026-12-24T10:00:05Z",
    model: null,
    parts: [],
  };
  const promptSession = makeSession([
    promptOnly,
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(promptSession, { adapterPrefix: "codex", policy });
  assert.equal(promptSession.turns.length, 1);
  assert.equal(promptSession.turns[0].prompt, "原始提问字段");
  assert.equal("user_text" in promptSession.turns[0], false);
  assert.equal(promptSession.turns[0].parts.at(-1).text, "已完成。");

  const bothFields = makeTurn({
    text: "用户侧提问",
    parts: [],
    index: 0,
    rest: { prompt: "提示字段原值" },
  });
  const bothSession = makeSession([
    bothFields,
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(bothSession, { adapterPrefix: "codex", policy });
  assert.equal(bothSession.turns.length, 1);
  assert.equal(bothSession.turns[0].user_text, "用户侧提问");
  assert.equal(bothSession.turns[0].prompt, "提示字段原值");
});

test("Policy hash is canonical across JSON key order and home fallback resolves ~/.assetiweave", () => {
  const orderA = path.join(tempRoot, "order-a.json");
  const orderB = path.join(tempRoot, "order-b.json");
  fs.writeFileSync(orderA, '{"max_prompt_chars":20,"exact_phrases":["冲刺"],"duplicate_dead_turn":{"enabled":false}}');
  fs.writeFileSync(orderB, '{"duplicate_dead_turn":{"enabled":false},"exact_phrases":["冲刺"],"max_prompt_chars":20}');
  const first = loadContinuationPolicy({ overridePath: orderA });
  const second = loadContinuationPolicy({ overridePath: orderB });
  assert.equal(first.policyHash, second.policyHash);
  assert.deepEqual(first.rules, second.rules);

  withEnvHome(undefined, () => {
    const loaded = loadContinuationPolicy();
    assert.equal(
      loaded.source.overridePath,
      path.join(os.homedir(), ".assetiweave", "adapter-rules", "turn-continuation.json"),
    );
  });
});

test("ASSETIWEAVE_HOME resolves the local override and mergeInterruptedTurns reloads it per call", () => {
  const overrideHome = path.join(tempRoot, "env-home");
  const overridePath = path.join(overrideHome, "adapter-rules", "turn-continuation.json");
  fs.mkdirSync(path.dirname(overridePath), { recursive: true });
  fs.writeFileSync(overridePath, JSON.stringify({ exact_phrases: ["推进"] }));

  withEnvHome(overrideHome, () => {
    const loaded = loadContinuationPolicy();
    assert.equal(loaded.source.overrideApplied, true);
    assert.deepEqual(loaded.rules.exact_phrases, ["推进"]);

    const session = makeSession([
      makeTurn({ text: "任务", parts: [], index: 0 }),
      makeTurn({ text: "推进", parts: [answerPart()], index: 1 }),
    ]);
    mergeInterruptedTurns(session, { adapterPrefix: "codex" });
    assert.equal(session.turns.length, 1);

    fs.writeFileSync(overridePath, JSON.stringify({ exact_phrases: ["冲刺"] }));
    const secondSession = makeSession([
      makeTurn({ text: "任务", parts: [], index: 0 }),
      makeTurn({ text: "冲刺", parts: [answerPart()], index: 1 }),
    ]);
    mergeInterruptedTurns(secondSession, { adapterPrefix: "codex" });
    assert.equal(secondSession.turns.length, 1);
  });
});

test("Malformed override JSON falls back safely with a stderr diagnostic and sanitizes bad fields", () => {
  const defaults = loadDefaultPolicy();
  const brokenHome = path.join(tempRoot, "broken-home");
  const brokenPath = path.join(brokenHome, "adapter-rules", "turn-continuation.json");
  fs.mkdirSync(path.dirname(brokenPath), { recursive: true });
  fs.writeFileSync(brokenPath, "{not valid json");

  const captured = captureStderr(() => loadContinuationPolicy({ overridePath: brokenPath }));
  assert.equal(captured.result.source.overrideApplied, false);
  assert.equal(captured.result.source.fallbackReason, "invalid-json");
  assert.equal(captured.result.policyHash, defaults.policyHash);
  assert.deepEqual(captured.result.rules, defaults.rules);
  assert.ok(captured.messages.some((line) => line.includes("turn-continuation") && line.includes("invalid")));

  fs.writeFileSync(brokenPath, JSON.stringify(["not", "an", "object"]));
  const arrayCaptured = captureStderr(() => loadContinuationPolicy({ overridePath: brokenPath }));
  assert.equal(arrayCaptured.result.source.overrideApplied, false);
  assert.equal(arrayCaptured.result.policyHash, defaults.policyHash);

  withEnvHome(brokenHome, () => {
    const session = makeSession([
      makeTurn({ text: "任务", parts: [], index: 0 }),
      makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
    ]);
    const capturedFallback = captureStderr(() => mergeInterruptedTurns(session, { adapterPrefix: "codex" }));
    assert.ok(capturedFallback.messages.some((line) => line.includes("turn-continuation")));
    assert.equal(session.turns.length, 1);
  });

  const sanitizedPath = path.join(tempRoot, "sanitized", "turn-continuation.json");
  fs.mkdirSync(path.dirname(sanitizedPath), { recursive: true });
  fs.writeFileSync(
    sanitizedPath,
    JSON.stringify({
      max_prompt_chars: "oops",
      exact_phrases: "not-an-array",
      safe_regex_patterns: ["(a+)+$", "\\1", "^推进$"],
    }),
  );
  const sanitized = loadContinuationPolicy({ overridePath: sanitizedPath });
  assert.equal(sanitized.source.overrideApplied, true);
  assert.equal(sanitized.rules.max_prompt_chars, defaults.rules.max_prompt_chars);
  assert.deepEqual(sanitized.rules.exact_phrases, defaults.rules.exact_phrases);
  assert.deepEqual(sanitized.rules.safe_regex_patterns, ["^推进$"]);
});

test("validateSafeRegexPattern rejects ReDoS, backreferences, oversize, and invalid syntax", () => {
  const badPatterns = [
    "(a+)+$",
    "(.*)*x",
    "([^x]+)+",
    "(a\\w+)+",
    "(\\w)\\1",
    "\\1",
    "(?:a+)*",
    "(?:a?)+",
    "(a+){2,5}",
    "a".repeat(161),
    "(",
    "*invalid",
    "[unclosed",
    "",
  ];
  for (const pattern of badPatterns) {
    assert.equal(validateSafeRegexPattern(pattern), false, `expected unsafe: ${pattern}`);
  }

  const goodPatterns = [
    ...defaultRulesJson.safe_regex_patterns,
    "^foo$",
    "^(?:a|b)+$",
    "[a-z]+",
    "(?:the\\s+)?",
    "a".repeat(160),
    "^(?:please\\s+)?(?:continue|resume)(?:\\s+(?:the\\s+)?(?:task|work|from\\s+where\\s+you\\s+left\\s+off))?[.!]?$",
  ];
  for (const pattern of goodPatterns) {
    assert.equal(validateSafeRegexPattern(pattern), true, `expected safe: ${pattern}`);
  }
  assert.equal(validateSafeRegexPattern(null), false);
  assert.equal(validateSafeRegexPattern(123), false);
});

test("Unsafe regex patterns inside policy rules are ignored without blocking safe patterns", () => {
  const policy = loadDefaultPolicy();

  const maliciousOnly = {
    ...policy.rules,
    safe_regex_patterns: ["(a+)+$"],
  };
  const maliciousSession = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "aaaaa", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(maliciousSession, { adapterPrefix: "codex", policy: maliciousOnly });
  assert.equal(maliciousSession.turns.length, 2);

  const unanchoredRules = {
    ...policy.rules,
    exact_phrases: [],
    safe_regex_patterns: ["推进"],
  };
  const substringSession = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "请推进一下", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(substringSession, { adapterPrefix: "codex", policy: unanchoredRules });
  assert.equal(substringSession.turns.length, 2);
  const fullMatchSession = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "推进", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(fullMatchSession, { adapterPrefix: "codex", policy: unanchoredRules });
  assert.equal(fullMatchSession.turns.length, 1);

  const mixed = {
    ...policy.rules,
    safe_regex_patterns: ["(a+)+$", "^推进$"],
  };
  const mixedSession = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "推进", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(mixedSession, { adapterPrefix: "codex", policy: mixed });
  assert.equal(mixedSession.turns.length, 1);
  assert.equal(
    JSON.parse(separatorParts(mixedSession.turns[0])[0].metadata_json).continuation_strategy,
    "SafeRegex",
  );
});

test("mergeInterruptedTurns derives adapter prefix and loads policy when none is provided", () => {
  const session = makeSession([
    makeTurn({
      text: "排查问题",
      parts: [{
        role: "assistant",
        kind: "text",
        text: "先看日志",
        content_card: { schema_version: 1, kind: "opencode.reasoning", semantic_role: "reasoning" },
        metadata_json: null,
      }],
      index: 0,
    }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);

  mergeInterruptedTurns(session);

  assert.equal(session.turns.length, 1);
  const separator = separatorParts(session.turns[0])[0];
  assert.equal(separator.content_card.kind, "opencode.ambient");

  const explicitPrefix = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  mergeInterruptedTurns(explicitPrefix, { adapterPrefix: "claude-code" });
  assert.equal(separatorParts(explicitPrefix.turns[0])[0].content_card.kind, "claude-code.ambient");
});

test("Renumbering keeps system turns intact while shifting merged indices", () => {
  const policy = loadDefaultPolicy();
  const systemTurn = makeTurn({
    text: "系统通知",
    parts: [answerPart("系统消息")],
    index: 0,
    rest: { prompt_kind: "system", prompt_tag: "task-notification" },
  });
  const session = makeSession([
    systemTurn,
    makeTurn({ text: "任务", parts: [], index: 1 }),
    makeTurn({ text: "继续", parts: [answerPart("已完成")], index: 2 }),
  ]);

  mergeInterruptedTurns(session, { adapterPrefix: "codex", policy });

  assert.equal(session.turns.length, 2);
  assert.equal(session.turns[0].turn_index, 0);
  assert.equal(session.turns[0].prompt_kind, "system");
  assert.equal(session.turns[0].prompt_tag, "task-notification");
  assert.deepEqual(session.turns[0].parts, systemTurn.parts);
  assert.equal(session.turns[1].turn_index, 1);
  assert.equal(session.turns[1].user_text, "任务");
  assert.equal(session.turns[1].parts.at(-1).text, "已完成");
});

test("Generated adapter copy ships the continuation engine, rules JSON, and matching policy hash", async () => {
  const adapterModule = await import("../builtin-assets/adapters/codex/payload-policy.mjs");
  assert.equal(typeof adapterModule.loadContinuationPolicy, "function");
  assert.equal(typeof adapterModule.mergeInterruptedTurns, "function");
  assert.equal(typeof adapterModule.validateSafeRegexPattern, "function");

  const defaults = loadDefaultPolicy();
  const adapterPolicy = adapterModule.loadContinuationPolicy({
    overridePath: path.join(tempRoot, "missing-adapter-override.json"),
  });
  assert.equal(adapterPolicy.policyHash, defaults.policyHash);
  assert.deepEqual(adapterPolicy.rules, defaults.rules);

  const session = makeSession([
    makeTurn({ text: "任务", parts: [], index: 0 }),
    makeTurn({ text: "继续", parts: [answerPart()], index: 1 }),
  ]);
  adapterModule.mergeInterruptedTurns(session, { adapterPrefix: "codex", policy: adapterPolicy });
  assert.equal(session.turns.length, 1);
  assert.equal(separatorParts(session.turns[0])[0].content_card.kind, "codex.ambient");
});

test("validateSafeRegexPattern rejects JS empty character class ReDoS bypasses while allowing escaped brackets", async () => {
  const { validateSafeRegexPattern } = await import("../builtin-assets/adapters/common/payload-policy.mjs");
  assert.equal(validateSafeRegexPattern("[]|(a+)+]"), false);
  assert.equal(validateSafeRegexPattern("[^]|(a+)+]"), false);
  assert.equal(validateSafeRegexPattern("[\\]]+"), true);
});

test("syncChildParentTurnIndices updates subagent execution_purpose.parent_turn_index after parent turn folding", async () => {
  const { mergeInterruptedTurns, syncChildParentTurnIndices } = await import("../builtin-assets/adapters/common/payload-policy.mjs");
  const parent = {
    external_id: "parent-1",
    user_visible: true,
    execution_origin: "user",
    turns: [
      makeTurn({ text: "第一步", parts: [], index: 0 }),
      makeTurn({ text: "继续", parts: [answerPart("第一步完成")], index: 1 }),
      makeTurn({
        text: "派发子代理",
        index: 2,
        parts: [{
          role: "assistant",
          kind: "subagent",
          text: "dispatch",
          status: "completed",
          metadata_json: JSON.stringify({ child_external_id: "child-1", spawn_anchor: "call-1" }),
        }],
      }),
    ],
  };
  const child = {
    external_id: "child-1",
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: JSON.stringify({ parent_external_id: "parent-1", parent_turn_index: 2, agent_role: "reviewer" }),
    turns: [makeTurn({ text: "子任务", parts: [answerPart("子任务完成")], index: 0 })],
  };
  mergeInterruptedTurns(parent, { adapterPrefix: "codex", policy: loadDefaultPolicy() });
  assert.equal(parent.turns.length, 2);
  syncChildParentTurnIndices([parent, child]);
  assert.equal(JSON.parse(child.execution_purpose).parent_turn_index, 1);
});
