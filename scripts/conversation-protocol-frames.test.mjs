import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import {
  PROTOCOL_PLANES,
  SHARED_REQUEST_TAGS,
  SHARED_T3_WRAPPER_TAGS,
  TURN_DISPOSITIONS,
  TURN_STATES,
  buildAbsorbedProtocolPart,
  buildPromptEnvelopePart,
  classifyFrame,
  createTurnFsm,
  loadProtocolProfile,
  runTurnFsm,
  scanProtocolBlocks,
} from "../builtin-assets/adapters/common/protocol-frames/index.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const commonFramesDir = path.join(repositoryRoot, "builtin-assets/adapters/common/protocol-frames");

const PROFILE = {
  schema_version: 1,
  host: "test-host",
  wireRules: [
    {
      match: { role: "developer" },
      plane: "harness",
      whenIdle: "AttachToSession",
      whenUnanswered: "AbsorbIntoActiveTurn",
      whenAnswered: "AttachToSession",
    },
    {
      match: { synthetic: true },
      plane: "agent_tool",
      whenIdle: "AttachToSession",
      whenUnanswered: "AbsorbIntoActiveTurn",
      whenAnswered: "AbsorbIntoActiveTurn",
    },
    {
      match: { ignored: true },
      plane: "harness",
      whenIdle: "Drop",
      whenUnanswered: "Drop",
      whenAnswered: "Drop",
    },
  ],
  envelopeTags: [
    "system-reminder",
    "environment_context",
    "context_summary",
    "t3_code_instructions",
  ],
  systemTags: [
    "task-notification",
    "subagent_notification",
    "teammate-message",
    "local-command-stdout",
  ],
  requestTags: ["user_request", "user_query"],
  markdownSectionHeaders: ["agents.md"],
  htmlCommentMarkers: ["omo_internal_initiator"],
  bracketMarkers: ["Request interrupted by user"],
  unclosedWrapperTags: ["t3_code_instructions", "cb_summary", "context_summary"],
  tagDispositions: {
    subagent_notification: {
      plane: "subagent",
      whenIdle: "OpenSystemTurn",
      whenUnanswered: "AbsorbIntoActiveTurn",
      whenAnswered: "OpenSystemTurn",
    },
    "teammate-message": {
      plane: "subagent",
      whenIdle: "OpenSystemTurn",
      whenUnanswered: "AbsorbIntoActiveTurn",
      whenAnswered: "OpenSystemTurn",
    },
    "local-command-stdout": {
      plane: "harness",
      whenIdle: "Drop",
      whenUnanswered: "Drop",
      whenAnswered: "Drop",
    },
  },
};

test("lexer: quoted attributes may contain > and / and alternate quotes", () => {
  const raw = `<system-reminder note="a > b / c" single='x "y" z' flag data-empty="">body</system-reminder>`;
  const { blocks, remainderText } = scanProtocolBlocks(raw, PROFILE);
  assert.equal(blocks.length, 1);
  const [block] = blocks;
  assert.equal(block.kind, "tag");
  assert.equal(block.name.toLowerCase(), "system-reminder");
  assert.deepEqual(block.attrs, { note: "a > b / c", single: 'x "y" z', flag: "", "data-empty": "" });
  assert.equal(block.start, 0);
  assert.equal(block.end, raw.length);
  assert.equal(block.raw, raw);
  assert.equal(block.innerText, "body");
  assert.equal(block.closed, true);
  assert.equal(remainderText, "");
});

test("lexer: same-name nested tags and self-closing nested tags count depth", () => {
  const nested = "<system-reminder>outer<system-reminder>inner</system-reminder>tail</system-reminder>";
  const nestedResult = scanProtocolBlocks(nested, PROFILE);
  assert.equal(nestedResult.blocks.length, 1);
  assert.equal(nestedResult.blocks[0].closed, true);
  assert.equal(nestedResult.blocks[0].innerText, "outer<system-reminder>inner</system-reminder>tail");
  assert.equal(nestedResult.blocks[0].end, nested.length);
  assert.equal(nestedResult.remainderText, "");

  const selfClosed = "<system-reminder>a<system-reminder/>b</system-reminder>";
  const selfResult = scanProtocolBlocks(selfClosed, PROFILE);
  assert.equal(selfResult.blocks.length, 1);
  assert.equal(selfResult.blocks[0].closed, true);
  assert.equal(selfResult.blocks[0].innerText, "a<system-reminder/>b");
});

test("lexer: unclosedWrapperTags close at EOF while other unclosed tags stay text", () => {
  const unclosedWrapper = "<t3_code_instructions>do things";
  const wrapperResult = scanProtocolBlocks(unclosedWrapper, PROFILE);
  assert.equal(wrapperResult.blocks.length, 1);
  assert.equal(wrapperResult.blocks[0].name, "t3_code_instructions");
  assert.equal(wrapperResult.blocks[0].closed, false);
  assert.equal(wrapperResult.blocks[0].end, unclosedWrapper.length);
  assert.equal(wrapperResult.blocks[0].innerText, "do things");
  assert.equal(wrapperResult.remainderText, "");

  const unclosedSystem = "prefix <system-reminder>without close";
  const systemResult = scanProtocolBlocks(unclosedSystem, PROFILE);
  assert.equal(systemResult.blocks.length, 0);
  assert.equal(systemResult.remainderText, unclosedSystem);
});

test("lexer: HTML comment markers match case-insensitively and ignore other comments", () => {
  const marker = "<!-- OMO_INTERNAL_INITIATOR -->";
  const result = scanProtocolBlocks(`before ${marker} after`, PROFILE);
  assert.equal(result.blocks.length, 1);
  assert.equal(result.blocks[0].kind, "html_comment");
  assert.equal(result.blocks[0].name, "omo_internal_initiator");
  assert.equal(result.blocks[0].innerText, "OMO_INTERNAL_INITIATOR");
  assert.equal(result.blocks[0].closed, true);
  assert.equal(result.remainderText, "before  after");

  const noisyMatch = scanProtocolBlocks("<!-- note omo_Internal_Initiator here -->", PROFILE);
  assert.equal(noisyMatch.blocks.length, 1);

  assert.equal(scanProtocolBlocks("<!-- TODO -->", PROFILE).blocks.length, 0);
  assert.equal(scanProtocolBlocks("<!-- OMO_INTERNAL_INITIATOR", PROFILE).blocks.length, 0);
});

test("lexer: markdown section headers stop at the next same-level heading or block", () => {
  const raw = "# AGENTS.md instructions for /repo\n\nline one\n## nested\nline two\n# Next heading\nuser text";
  const { blocks, remainderText } = scanProtocolBlocks(raw, PROFILE);
  assert.equal(blocks.length, 1);
  const [block] = blocks;
  assert.equal(block.kind, "markdown_section");
  assert.equal(block.name, "agents.md");
  assert.equal(block.start, 0);
  assert.ok(block.raw.includes("line two"));
  assert.ok(!block.raw.includes("Next heading"));
  assert.ok(block.innerText.includes("line one"));
  assert.ok(block.innerText.includes("## nested"));
  assert.equal(block.closed, true);
  assert.ok(remainderText.includes("# Next heading"));
  assert.ok(remainderText.includes("user text"));
});

test("lexer: 1-3 space indented headings, fences, protocol tags and bracket markers still terminate markdown sections", () => {
  const cases = [
    ["same-level heading", "   ## Next topic"],
    ["higher-level heading", "   # Next topic"],
    ["indented fence", "   ```\n<system-reminder>in fence</system-reminder>\n   ```"],
    ["indented protocol tag", "   <system-reminder>ctx</system-reminder>"],
    ["indented bracket marker", "   [Request interrupted by user]"],
  ];
  for (const [name, terminator] of cases) {
    const raw = `# AGENTS.md instructions for /repo\n\nUse Rust.\n\n${terminator}\n\n这是真实的人类提问`;
    const { blocks, remainderText } = scanProtocolBlocks(raw, PROFILE);
    const section = blocks.find((block) => block.kind === "markdown_section");
    assert.ok(section, `missing markdown section for ${name}`);
    assert.ok(section.raw.includes("Use Rust."), `section lost body for ${name}: ${section.raw}`);
    const headingEnd = raw.indexOf("\n\n", 0);
    assert.ok(section.end <= raw.indexOf(terminator), `section did not stop at ${name}: ${section.raw}`);
    assert.ok(headingEnd > 0);
    assert.ok(!section.raw.includes("这是真实的人类提问"), `section swallowed human text for ${name}`);
    assert.ok(remainderText.includes("这是真实的人类提问"), `remainder lost human text for ${name}`);
    const terminatorExposed = remainderText.includes(terminator.trim().split("\n")[0])
      || blocks.some((block) => block !== section && block.start >= section.end);
    assert.ok(terminatorExposed, `terminator was swallowed by section for ${name}`);
  }

  const repro = "# AGENTS.md instructions\n\nUse Rust.\n\n   ## Next topic\n\n这是真实的人类提问";
  const reproScan = scanProtocolBlocks(repro, PROFILE);
  const reproSection = reproScan.blocks.find((block) => block.kind === "markdown_section");
  assert.ok(reproSection);
  assert.equal(reproSection.raw, "# AGENTS.md instructions\n\nUse Rust.\n\n");
  assert.ok(reproScan.remainderText.includes("这是真实的人类提问"));
  const classified = classifyFrame({ text: repro }, "idle", PROFILE);
  assert.equal(classified.disposition, "StripAndOpenHumanTurn");
  assert.equal(classified.plane, "human");
  assert.ok(classified.prompt.includes("这是真实的人类提问"));
  assert.ok(!String(classified.envelope ?? "").includes("这是真实的人类提问"));
});

test("lexer: bracket markers match configured phrases and leave other brackets alone", () => {
  const raw = "before [Request interrupted by user] after";
  const { blocks, remainderText } = scanProtocolBlocks(raw, PROFILE);
  assert.equal(blocks.length, 1);
  assert.equal(blocks[0].kind, "bracket");
  assert.equal(blocks[0].name, "Request interrupted by user");
  assert.equal(blocks[0].innerText, "Request interrupted by user");
  assert.equal(blocks[0].start, raw.indexOf("["));
  assert.equal(blocks[0].end, raw.indexOf("]") + 1);
  assert.equal(blocks[0].closed, true);
  assert.equal(remainderText, "before  after");

  const extended = scanProtocolBlocks("[Request interrupted by user for tool use]", PROFILE);
  assert.equal(extended.blocks.length, 1);
  assert.equal(scanProtocolBlocks("[NOTE] something", PROFILE).blocks.length, 0);
});

test("lexer: request tags unpack inner human text", () => {
  const raw = "<user_request>real question</user_request>";
  const { blocks, remainderText } = scanProtocolBlocks(raw, PROFILE);
  assert.equal(blocks.length, 1);
  assert.equal(blocks[0].kind, "request_tag");
  assert.equal(blocks[0].name, "user_request");
  assert.equal(blocks[0].innerText, "real question");
  assert.equal(blocks[0].closed, true);
  assert.equal(remainderText, "");
});

test("lexer: fenced code blocks are skipped for backticks, tildes, nested fences and EOF", () => {
  const backtickFence = "```js\n<system-reminder>inside</system-reminder>\n<!-- OMO_INTERNAL_INITIATOR -->\n```\nafter <system-reminder>real</system-reminder>";
  const result = scanProtocolBlocks(backtickFence, PROFILE);
  assert.equal(result.blocks.length, 1);
  assert.equal(result.blocks[0].innerText, "real");
  assert.ok(result.remainderText.includes("```js"));
  assert.ok(result.remainderText.includes("inside"));

  const tildeFence = "~~~\n<system-reminder>inside</system-reminder>\n~~~";
  assert.equal(scanProtocolBlocks(tildeFence, PROFILE).blocks.length, 0);

  const unclosedFence = "```\n<system-reminder>inside</system-reminder>";
  assert.equal(scanProtocolBlocks(unclosedFence, PROFILE).blocks.length, 0);

  const nestedFence = "````md\n```\n<system-reminder>inside</system-reminder>\n```\n````";
  assert.equal(scanProtocolBlocks(nestedFence, PROFILE).blocks.length, 0);
});

test("lexer: inline backtick spans of any length are skipped", () => {
  assert.equal(scanProtocolBlocks("什么是 `<!-- OMO_INTERNAL_INITIATOR -->` 标记？", PROFILE).blocks.length, 0);
  assert.equal(scanProtocolBlocks("讨论 `<system-reminder>` 标签", PROFILE).blocks.length, 0);
  assert.equal(scanProtocolBlocks("``code `<system-reminder>x</system-reminder>` here``", PROFILE).blocks.length, 0);
  assert.equal(scanProtocolBlocks("```<system-reminder>x</system-reminder>```", PROFILE).blocks.length, 0);

  const mixed = "a `code` <system-reminder>real</system-reminder>";
  const mixedResult = scanProtocolBlocks(mixed, PROFILE);
  assert.equal(mixedResult.blocks.length, 1);
  assert.equal(mixedResult.blocks[0].innerText, "real");

  const unmatched = "stray ` tick then <system-reminder>real</system-reminder>";
  const unmatchedResult = scanProtocolBlocks(unmatched, PROFILE);
  assert.equal(unmatchedResult.blocks.length, 1);
  assert.equal(unmatchedResult.blocks[0].innerText, "real");
});

test("lexer: closing tags inside inline code do not terminate a protocol block", () => {
  const raw = "<system-reminder>text `</system-reminder>` more</system-reminder>";
  const result = scanProtocolBlocks(raw, PROFILE);
  assert.equal(result.blocks.length, 1);
  assert.equal(result.blocks[0].closed, true);
  assert.equal(result.blocks[0].innerText, "text `</system-reminder>` more");
});

test("lexer: multiple blocks expose ordered offsets and exact remainder gaps", () => {
  const text = "intro <system-reminder>a</system-reminder> middle [Request interrupted by user] tail";
  const { blocks, remainderText } = scanProtocolBlocks(text, PROFILE);
  assert.equal(blocks.length, 2);
  assert.ok(blocks[0].start < blocks[1].start);
  assert.ok(blocks[0].end <= blocks[1].start);
  for (const block of blocks) {
    assert.equal(text.slice(block.start, block.end), block.raw);
  }
  assert.equal(blocks[0].innerText, "a");
  assert.equal(remainderText, "intro  middle  tail");
});

// User-pasted custom markup, prose and inline examples must never be misclassified.
const ADVERSARIAL_CASES = [
  ["user-card", "<user-card>hello</user-card>"],
  ["my_custom_widget", `<my_custom_widget data-x=">">content</my_custom_widget>`],
  ["app-shell", "<app-shell><app-shell>nested</app-shell></app-shell>"],
  ["ns:data-grid", `<ns:data-grid rows="3">cells</ns:data-grid>`],
  ["html TODO comment", "<!-- TODO -->"],
  ["data_table", "<data_table><tr><td>x</td></tr></data_table>"],
  ["user_component", `<user_component prop="a / b">hi</user_component>`],
  ["plain div", `<div class="card">hello</div>`],
  ["generic Option", "<Option<T>>value</Option>"],
  ["unknown self closing", "<custom-widget />"],
  ["unknown closing tag", "</user-card>"],
  ["plain Chinese prose", "请帮我写一个函数，返回数组里的最大值"],
  ["unclosed system mention", "I use <system-reminder> in my docs"],
  ["partial system mention", "看看 <system-reminder 这个标签"],
  ["similar tag prefix", "<task-notification-card>done</task-notification-card>"],
  ["tag name substring", "<not-task-notification>x</not-task-notification>"],
  ["fenced backtick tag", "```\n<system-reminder>no</system-reminder>\n```"],
  ["fenced tilde marker", "~~~\n<!-- OMO_INTERNAL_INITIATOR -->\n~~~"],
  ["fenced bracket", "```\n[Request interrupted by user]\n```"],
  ["inline marker", "什么是 `<!-- OMO_INTERNAL_INITIATOR -->` 标记？"],
  ["inline system tag", "讨论 `<system-reminder>` 标签"],
  ["double backtick marker", "`` <!-- OMO_INTERNAL_INITIATOR --> ``"],
  ["triple inline tag", "```<system-reminder>x</system-reminder>```"],
  ["inline request sample", "示例 `<user_request>hi</user_request>` 写法"],
  ["inline subagent name", "用 `subagent_notification` 标记"],
  ["unknown square bracket", "[TODO] fix this"],
  ["inline bracket marker", "示例 `[Request interrupted by user]`"],
  ["prose agents md", "Set up agents.md for your repo"],
  ["unrelated html comment", "<!-- some other comment -->"],
  ["malformed marker comment", "<!-- OMO_INTERNAL_INITIATOR"],
  ["similar environment tag", "<environment_context_copy>x</environment_context_copy>"],
  ["namespaced tag", "<system:reminder>x</system:reminder>"],
  ["math angle brackets", "当 x < y 且 y > z 时成立"],
  ["stray closing tag", "don't write </system-reminder> here"],
  ["escaped markup", "&lt;system-reminder&gt; is escaped"],
  ["bracket phrase without brackets", "Request interrupted by user happened"],
];

test("adversarial: at least 30 user-pasted samples produce zero protocol false positives", () => {
  assert.ok(ADVERSARIAL_CASES.length >= 30, `need >= 30 adversarial cases, got ${ADVERSARIAL_CASES.length}`);
  for (const [name, text] of ADVERSARIAL_CASES) {
    const scanned = scanProtocolBlocks(text, PROFILE);
    assert.equal(scanned.blocks.length, 0, `false positive block for ${name}: ${JSON.stringify(scanned.blocks)}`);
    assert.equal(scanned.remainderText, text, `remainder changed for ${name}`);
    const classified = classifyFrame({ text }, "idle", PROFILE);
    assert.equal(classified.disposition, "StripAndOpenHumanTurn", `false classification for ${name}`);
    assert.equal(classified.plane, "human", `wrong plane for ${name}`);
    assert.equal(classified.prompt, text.trim(), `prompt changed for ${name}`);
    assert.equal(classified.envelope, null, `unexpected envelope for ${name}`);
  }
});

test("lexer: 200 KiB mixed input stays linear and keeps parsing blocks", () => {
  const chunk = "The user asks about <user-card> and `<!-- OMO_INTERNAL_INITIATOR -->` and [TODO].\n"
    + "<!-- OMO_INTERNAL_INITIATOR -->\n<system-reminder>ctx</system-reminder>\n";
  const repetitions = Math.ceil((200 * 1024) / chunk.length);
  const text = chunk.repeat(repetitions);
  assert.ok(text.length >= 200 * 1024);
  const started = performance.now();
  const result = scanProtocolBlocks(text, PROFILE);
  const elapsed = performance.now() - started;
  assert.equal(result.blocks.length, repetitions * 2);
  assert.ok(elapsed < 1000, `200 KiB scan took ${elapsed.toFixed(1)}ms`);
});

test("lexer: pathological unmatched delimiters stay bounded", () => {
  const payloads = [
    "<".repeat(200 * 1024),
    "[".repeat(100 * 1024) + "]".repeat(100 * 1024),
    "<system-reminder>".repeat(6000),
    "`".repeat(200 * 1024),
  ];
  for (const payload of payloads) {
    const started = performance.now();
    const result = scanProtocolBlocks(payload, PROFILE);
    const elapsed = performance.now() - started;
    assert.ok(Array.isArray(result.blocks));
    assert.ok(elapsed < 1000, `pathological scan took ${elapsed.toFixed(1)}ms for ${payload.slice(0, 16)}`);
  }
});

test("profile: loadProtocolProfile reads JSON via fs and rejects invalid shapes", () => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-protocol-profile-"));
  try {
    const profilePath = path.join(fixture, "protocol-profile.json");
    fs.writeFileSync(profilePath, `${JSON.stringify(PROFILE, null, 2)}\n`);
    const loadedFromUrl = loadProtocolProfile(pathToFileURL(profilePath));
    assert.deepEqual(loadedFromUrl, PROFILE);
    const loadedFromPath = loadProtocolProfile(profilePath);
    assert.deepEqual(loadedFromPath, PROFILE);

    const invalidVersionPath = path.join(fixture, "invalid-version.json");
    fs.writeFileSync(invalidVersionPath, JSON.stringify({ ...PROFILE, schema_version: 2 }));
    assert.throws(() => loadProtocolProfile(invalidVersionPath), /schema_version/);

    const invalidDispositionPath = path.join(fixture, "invalid-disposition.json");
    fs.writeFileSync(invalidDispositionPath, JSON.stringify({
      ...PROFILE,
      tagDispositions: { bad: { whenIdle: "Explode" } },
    }));
    assert.throws(() => loadProtocolProfile(invalidDispositionPath), /disposition/i);

    const invalidPlanePath = path.join(fixture, "invalid-plane.json");
    fs.writeFileSync(invalidPlanePath, JSON.stringify({
      ...PROFILE,
      wireRules: [{ match: { role: "developer" }, plane: "nowhere" }],
    }));
    assert.throws(() => loadProtocolProfile(invalidPlanePath), /plane/i);

    const malformedPath = path.join(fixture, "malformed.json");
    fs.writeFileSync(malformedPath, "{not json");
    assert.throws(() => loadProtocolProfile(malformedPath));
  } finally {
    fs.rmSync(fixture, { force: true, recursive: true });
  }
});

test("engine: modules stay under 500 lines, carry no dynamic loaders or host-specific tags", () => {
  const modules = ["envelope-lexer.mjs", "frame-classifier.mjs", "turn-fsm.mjs", "index.mjs"];
  const forbiddenHostTags = [
    "teammate-message",
    "task-notification",
    "subagent_notification",
    "omo_internal_initiator",
    "agents.md",
    "system-reminder",
    "local-command",
  ];
  for (const moduleName of modules) {
    const file = path.join(commonFramesDir, moduleName);
    const source = fs.readFileSync(file, "utf8");
    const lineCount = source.replace(/\r?\n$/, "").split(/\r?\n/).length;
    assert.ok(lineCount <= 500, `${moduleName} has ${lineCount} lines`);
    assert.ok(!/\bcreateRequire\b/.test(source), `${moduleName} must not mention createRequire`);
    assert.ok(!/\brequire\s*\(/.test(source), `${moduleName} must not call require()`);
    assert.ok(!/\bimport\s*\(/.test(source), `${moduleName} must not use dynamic import()`);
    assert.ok(!/from\s+["']\.\.\//.test(source), `${moduleName} must not import outside protocol-frames`);
    for (const hostTag of forbiddenHostTags) {
      assert.ok(!source.includes(hostTag), `${moduleName} hardcodes host tag ${hostTag}`);
    }
  }
  assert.ok(SHARED_T3_WRAPPER_TAGS.includes("t3_code_instructions"));
  assert.ok(SHARED_T3_WRAPPER_TAGS.includes("runtime_info"));
  assert.deepEqual([...SHARED_REQUEST_TAGS], ["user_request", "user_query"]);
  assert.deepEqual([...PROTOCOL_PLANES], ["human", "harness", "agent_tool", "subagent"]);
  assert.deepEqual([...TURN_STATES], ["idle", "active_unanswered", "active_answered"]);
  assert.equal(TURN_DISPOSITIONS.length, 5);
});

test("packaging: protocol-frames is synchronised into every payload-policy adapter", () => {
  const payloadPolicyAdapters = ["antigravity", "claude-code", "codebuddy", "codex", "opencode", "zcode"];
  for (const adapterId of payloadPolicyAdapters) {
    const targetDir = path.join(repositoryRoot, "builtin-assets/adapters", adapterId, "protocol-frames");
    assert.ok(fs.existsSync(targetDir), `missing generated protocol-frames copy for ${adapterId}`);
    for (const moduleName of ["envelope-lexer.mjs", "frame-classifier.mjs", "turn-fsm.mjs", "index.mjs"]) {
      const source = fs.readFileSync(path.join(commonFramesDir, moduleName));
      const copy = fs.readFileSync(path.join(targetDir, moduleName));
      assert.ok(source.equals(copy), `drifted generated copy ${adapterId}/protocol-frames/${moduleName}`);
    }
  }
});

test("classifier: plain human text defaults to StripAndOpenHumanTurn", () => {
  const result = classifyFrame({ text: "  hello there  " }, "idle", PROFILE);
  assert.deepEqual(result, {
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    source: "text",
    tag: null,
    attrs: {},
    prompt: "hello there",
    envelope: null,
    title: null,
  });
});

test("classifier: stage-1 wire rules outrank lexical text heuristics", () => {
  const text = "<user_request>real ask</user_request>";
  const idle = classifyFrame({ role: "developer", text }, "idle", PROFILE);
  assert.equal(idle.disposition, "AttachToSession");
  assert.equal(idle.plane, "harness");
  assert.equal(idle.source, "wire");

  const unanswered = classifyFrame({ role: "developer", text }, "active_unanswered", PROFILE);
  assert.equal(unanswered.disposition, "AbsorbIntoActiveTurn");
  assert.equal(unanswered.plane, "harness");
  assert.equal(unanswered.source, "wire");

  const answered = classifyFrame({ role: "developer", text }, "active_answered", PROFILE);
  assert.equal(answered.disposition, "AttachToSession");
  assert.equal(answered.plane, "harness");

  const synthetic = classifyFrame({ synthetic: true, text: "plain looking user text" }, "active_unanswered", PROFILE);
  assert.equal(synthetic.disposition, "AbsorbIntoActiveTurn");
  assert.equal(synthetic.plane, "agent_tool");
  assert.equal(synthetic.source, "wire");

  const ignored = classifyFrame({ ignored: true, text: "noise" }, "active_answered", PROFILE);
  assert.equal(ignored.disposition, "Drop");
  assert.equal(ignored.prompt, "");
});

test("classifier: request tags unpack human text and place the outer shell in envelope", () => {
  const result = classifyFrame({
    text: "<user_request>\n<system-reminder>ctx</system-reminder>\nreal question\n</user_request>",
  }, "active_answered", PROFILE);
  assert.equal(result.disposition, "StripAndOpenHumanTurn");
  assert.equal(result.plane, "human");
  assert.equal(result.source, "profile");
  assert.equal(result.prompt, "real question");
  assert.match(result.envelope, /<user_request><\/user_request>/);
  assert.match(result.envelope, /<system-reminder>ctx<\/system-reminder>/);
  assert.ok(!result.prompt.includes("system-reminder"));
});

test("classifier: envelope tags around human text are stripped into envelope", () => {
  const result = classifyFrame({
    text: "<system-reminder>hidden context</system-reminder>\nActual user question.",
  }, "idle", PROFILE);
  assert.equal(result.disposition, "StripAndOpenHumanTurn");
  assert.equal(result.plane, "human");
  assert.equal(result.prompt, "Actual user question.");
  assert.equal(result.envelope, "<system-reminder>hidden context</system-reminder>");
  assert.equal(result.tag, "system-reminder");
});

test("classifier: pure envelope and harness frames follow state-based dispositions", () => {
  const text = "<system-reminder>just context</system-reminder>";
  const idle = classifyFrame({ text }, "idle", PROFILE);
  assert.equal(idle.disposition, "AttachToSession");
  assert.equal(idle.plane, "harness");
  assert.equal(idle.source, "profile");
  assert.equal(idle.tag, "system-reminder");
  assert.equal(idle.prompt, "just context");

  const unanswered = classifyFrame({ text }, "active_unanswered", PROFILE);
  assert.equal(unanswered.disposition, "AbsorbIntoActiveTurn");
  assert.equal(unanswered.plane, "harness");

  const answered = classifyFrame({ text }, "active_answered", PROFILE);
  assert.equal(answered.disposition, "AttachToSession");
});

test("classifier: subagent tagDispositions route plane and state machine entries", () => {
  const text = `<subagent_notification teammate_id="res-1"><result>done</result></subagent_notification>`;
  const idle = classifyFrame({ text }, "idle", PROFILE);
  assert.equal(idle.disposition, "OpenSystemTurn");
  assert.equal(idle.plane, "subagent");
  assert.equal(idle.tag, "subagent_notification");
  assert.equal(idle.title, "done");
  assert.deepEqual(idle.attrs, { teammate_id: "res-1" });

  const unanswered = classifyFrame({ text }, "active_unanswered", PROFILE);
  assert.equal(unanswered.disposition, "AbsorbIntoActiveTurn");
  assert.equal(unanswered.plane, "subagent");

  const answered = classifyFrame({ text }, "active_answered", PROFILE);
  assert.equal(answered.disposition, "OpenSystemTurn");
  assert.equal(answered.plane, "subagent");
});

test("classifier: system tags derive titles and Drop disposes local commands", () => {
  const notification = "<task-notification><summary>Background task completed.</summary><body>done</body></task-notification>";
  const idle = classifyFrame({ text: notification }, "idle", PROFILE);
  assert.equal(idle.disposition, "OpenSystemTurn");
  assert.equal(idle.plane, "harness");
  assert.equal(idle.title, "Background task completed.");
  assert.equal(idle.tag, "task-notification");

  const answered = classifyFrame({ text: notification }, "active_answered", PROFILE);
  assert.equal(answered.disposition, "OpenSystemTurn");

  const unanswered = classifyFrame({ text: notification }, "active_unanswered", PROFILE);
  assert.equal(unanswered.disposition, "AbsorbIntoActiveTurn");

  const dropped = classifyFrame({ text: "<local-command-stdout>noise</local-command-stdout>" }, "idle", PROFILE);
  assert.equal(dropped.disposition, "Drop");
  assert.equal(dropped.prompt, "");
  assert.equal(dropped.envelope, null);
  assert.equal(dropped.plane, "harness");
});

test("classifier: resolver callbacks distinguish agent_tool from subagent task notifications", () => {
  const text = "<task-notification><tool-use-id>Bash-1</tool-use-id>Background task completed.</task-notification>";
  const viaEvent = classifyFrame({
    text,
    resolvePlane: ({ tag, event }) => (tag === "task-notification" && event.text.includes("Bash-1") ? "agent_tool" : "subagent"),
  }, "active_unanswered", PROFILE);
  assert.equal(viaEvent.disposition, "AbsorbIntoActiveTurn");
  assert.equal(viaEvent.plane, "agent_tool");

  const profileWithResolver = {
    ...PROFILE,
    resolvePlane: ({ tag }) => (tag === "task-notification" ? "subagent" : undefined),
  };
  const viaProfile = classifyFrame({ text }, "idle", profileWithResolver);
  assert.equal(viaProfile.disposition, "OpenSystemTurn");
  assert.equal(viaProfile.plane, "subagent");

  const invalidPlaneIgnored = classifyFrame({
    text,
    resolvePlane: () => "not-a-plane",
  }, "idle", PROFILE);
  assert.equal(invalidPlaneIgnored.plane, "harness");
});

test("classifier: brackets and markdown sections integrate with surrounding human text", () => {
  const interrupted = classifyFrame({
    text: "please continue\n[Request interrupted by user]",
  }, "active_unanswered", PROFILE);
  assert.equal(interrupted.disposition, "StripAndOpenHumanTurn");
  assert.equal(interrupted.prompt, "please continue");
  assert.equal(interrupted.envelope, "[Request interrupted by user]");

  const markdownOnly = classifyFrame({
    text: "# AGENTS.md instructions for /repo\nfollow the rules\n",
  }, "idle", PROFILE);
  assert.equal(markdownOnly.disposition, "AttachToSession");
  assert.equal(markdownOnly.plane, "harness");
  assert.equal(markdownOnly.tag, "agents.md");
  assert.ok(markdownOnly.prompt.includes("follow the rules"));
});

test("cards: buildPromptEnvelopePart mirrors prompt_envelope accordion shape", () => {
  assert.equal(buildPromptEnvelopePart("  "), null);
  assert.equal(buildPromptEnvelopePart(null), null);
  const part = buildPromptEnvelopePart("  host context  ");
  assert.deepEqual(part, {
    role: "system",
    kind: "metadata",
    text: "host context",
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  });
});

test("cards: buildAbsorbedProtocolPart emits adapter-prefixed ambient cards", () => {
  const part = buildAbsorbedProtocolPart({
    adapterPrefix: "codex",
    tag: "task-notification",
    plane: "agent_tool",
    text: "  bg done  ",
    metadata: { tool_use_id: "Bash-1" },
  });
  assert.equal(part.role, "system");
  assert.equal(part.kind, "metadata");
  assert.equal(part.text, "bg done");
  assert.equal(part.content_card.kind, "codex.ambient");
  assert.equal(part.content_card.semantic_role, "ambient");
  assert.equal(part.content_card.renderer, "compact_action");
  const metadata = JSON.parse(part.metadata_json);
  assert.equal(metadata.tag, "task-notification");
  assert.equal(metadata.plane, "agent_tool");
  assert.equal(metadata.tool_use_id, "Bash-1");

  const fallback = buildAbsorbedProtocolPart({});
  assert.equal(fallback.content_card.kind, "agent.ambient");
  assert.equal(fallback.text, "");
});

test("fsm: createTurnFsm drives all five dispositions and three states", () => {
  const fsm = createTurnFsm({ adapterPrefix: "codex" });
  assert.equal(fsm.state, "idle");
  assert.equal(fsm.currentTurn(), null);

  let record = fsm.applyClassification(classifyFrame({ text: "first question" }, fsm.state, PROFILE));
  assert.equal(record.from, "idle");
  assert.equal(record.to, "active_unanswered");
  assert.equal(fsm.state, "active_unanswered");
  assert.equal(fsm.turns.length, 1);
  assert.equal(fsm.turns[0].kind, "human");
  assert.equal(fsm.turns[0].prompt, "first question");

  // active_unanswered + envelope -> AbsorbIntoActiveTurn process card
  record = fsm.applyClassification(classifyFrame({
    text: "<system-reminder>ctx</system-reminder>",
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "AbsorbIntoActiveTurn");
  assert.equal(fsm.state, "active_unanswered");
  assert.equal(fsm.turns.length, 1);
  assert.equal(fsm.turns[0].parts.length, 1);
  assert.equal(fsm.turns[0].parts[0].content_card.kind, "codex.ambient");
  assert.equal(JSON.parse(fsm.turns[0].parts[0].metadata_json).plane, "harness");

  // active_unanswered + subagent notification -> absorbed with subagent anchor route
  record = fsm.applyClassification(classifyFrame({
    text: `<subagent_notification teammate_id="res-2">report</subagent_notification>`,
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "AbsorbIntoActiveTurn");
  assert.equal(record.plane, "subagent");
  assert.equal(fsm.turns[0].parts.length, 2);
  const subagentMeta = JSON.parse(fsm.turns[0].parts[1].metadata_json);
  assert.equal(subagentMeta.plane, "subagent");
  assert.equal(subagentMeta.route, "subagent_anchor");

  // answer -> active_answered
  assert.equal(fsm.markAnswered(), "active_answered");
  assert.equal(fsm.state, "active_answered");
  assert.equal(fsm.turns[0].answered, true);

  // active_answered + developer wire -> AttachToSession
  record = fsm.applyClassification(classifyFrame({
    role: "developer",
    text: "<user_request>do not open a human turn</user_request>",
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "AttachToSession");
  assert.equal(record.from, "active_answered");
  assert.equal(record.to, "active_answered");
  assert.equal(fsm.attachments.length, 1);
  assert.equal(fsm.attachments[0].plane, "harness");
  assert.equal(fsm.turns.length, 1);

  // active_answered + subagent notification -> OpenSystemTurn opens a new turn
  record = fsm.applyClassification(classifyFrame({
    text: `<subagent_notification teammate_id="res-3">summary</subagent_notification>`,
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "OpenSystemTurn");
  assert.equal(record.to, "active_unanswered");
  assert.equal(fsm.state, "active_unanswered");
  assert.equal(fsm.turns.length, 2);
  assert.equal(fsm.turns[0].settled, true);
  assert.equal(fsm.turns[1].kind, "system");
  assert.equal(fsm.turns[1].plane, "subagent");
  assert.equal(fsm.turns[1].title, "summary");

  // Drop leaves state and turns untouched
  record = fsm.applyClassification(classifyFrame({
    text: "<local-command-stdout>noise</local-command-stdout>",
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "Drop");
  assert.equal(record.from, "active_unanswered");
  assert.equal(record.to, "active_unanswered");
  assert.equal(fsm.turns.length, 2);

  // StripAndOpenHumanTurn settles the system turn and starts a clean human turn with envelope card
  record = fsm.applyClassification(classifyFrame({
    text: "<system-reminder>ctx</system-reminder>\nsecond question",
  }, fsm.state, PROFILE));
  assert.equal(record.disposition, "StripAndOpenHumanTurn");
  assert.equal(record.to, "active_unanswered");
  assert.equal(fsm.turns.length, 3);
  assert.equal(fsm.turns[1].settled, true);
  assert.equal(fsm.turns[2].prompt, "second question");
  assert.equal(fsm.turns[2].envelope, "<system-reminder>ctx</system-reminder>");
  assert.equal(fsm.turns[2].parts[0].content_card.kind, "prompt_envelope");

  // Waiting for tool/user interaction flips active_answered back to active_unanswered
  fsm.markAnswered();
  assert.equal(fsm.state, "active_answered");
  assert.equal(fsm.markUnanswered(), "active_unanswered");
  assert.equal(fsm.state, "active_unanswered");

  const dispositions = new Set(fsm.transitions.map((entry) => entry.disposition));
  for (const disposition of TURN_DISPOSITIONS) {
    assert.ok(dispositions.has(disposition), `missing FSM transition for ${disposition}`);
  }
});

test("fsm: AbsorbIntoActiveTurn from idle opens a protocol turn instead of dropping content", () => {
  const customProfile = {
    ...PROFILE,
    tagDispositions: {
      ...PROFILE.tagDispositions,
      "task-notification": {
        plane: "agent_tool",
        whenIdle: "AbsorbIntoActiveTurn",
        whenUnanswered: "AbsorbIntoActiveTurn",
        whenAnswered: "AbsorbIntoActiveTurn",
      },
    },
  };
  const fsm = createTurnFsm({ adapterPrefix: "claude-code" });
  const record = fsm.applyClassification(classifyFrame({
    text: "<task-notification>late callback</task-notification>",
  }, fsm.state, customProfile));
  assert.equal(record.disposition, "AbsorbIntoActiveTurn");
  assert.equal(record.from, "idle");
  assert.equal(record.to, "active_unanswered");
  assert.equal(fsm.turns.length, 1);
  assert.equal(fsm.turns[0].plane, "agent_tool");
  assert.equal(fsm.turns[0].parts[0].content_card.kind, "claude-code.ambient");
});

test("fsm: runTurnFsm processes a mixed event stream through classifyFrame", () => {
  const events = [
    { text: "first question" },
    { text: "<system-reminder>ctx</system-reminder>" },
    { text: `<subagent_notification teammate_id="res-1">done</subagent_notification>` },
    { role: "developer", text: "<user_request>wire signal with human-looking text</user_request>" },
    { text: "<local-command-stdout>noise</local-command-stdout>" },
    { text: "second question" },
  ];
  const fsm = runTurnFsm(events, (event, state) => classifyFrame(event, state, PROFILE), { adapterPrefix: "codex" });
  assert.equal(fsm.state, "active_unanswered");
  assert.equal(fsm.turns.length, 2);
  assert.equal(fsm.turns[0].kind, "human");
  assert.equal(fsm.turns[0].prompt, "first question");
  assert.equal(fsm.turns[0].parts.length, 3);
  assert.equal(fsm.turns[0].settled, true);
  assert.equal(fsm.turns[1].kind, "human");
  assert.equal(fsm.turns[1].prompt, "second question");
  const dispositions = fsm.transitions.map((entry) => entry.disposition);
  assert.deepEqual(dispositions, [
    "StripAndOpenHumanTurn",
    "AbsorbIntoActiveTurn",
    "AbsorbIntoActiveTurn",
    "AbsorbIntoActiveTurn",
    "Drop",
    "StripAndOpenHumanTurn",
  ]);

  const empty = runTurnFsm([], (event, state) => classifyFrame(event, state, PROFILE));
  assert.equal(empty.state, "idle");
  assert.equal(empty.turns.length, 0);
});

test("lexer & classifier: apostrophe, unclosed quote, unmatched bracket, nested directive, and multi-block plane priority", async () => {
  const omoProfile = {
    ...PROFILE,
    bracketMarkers: ["Request interrupted by user", "SYSTEM DIRECTIVE: OH-MY-OPENCODE"],
    tagDispositions: {
      ...PROFILE.tagDispositions,
      "system-reminder": { plane: "harness", whenIdle: "AttachToSession", whenUnanswered: "AbsorbIntoActiveTurn", whenAnswered: "AttachToSession" },
      "task-notification": { plane: "agent_tool", whenIdle: "OpenSystemTurn", whenUnanswered: "AbsorbIntoActiveTurn", whenAnswered: "OpenSystemTurn" },
    },
  };

  const apostrophe = scanProtocolBlocks("<T where T doesn't match\n<system-reminder>secret</system-reminder>", omoProfile);
  assert.ok(apostrophe.blocks.some((b) => b.name === "system-reminder" && b.innerText === "secret"));

  const unclosedQuote = scanProtocolBlocks('<foo attr="unclosed\n<system-reminder>secret2</system-reminder>', omoProfile);
  assert.ok(unclosedQuote.blocks.some((b) => b.name === "system-reminder" && b.innerText === "secret2"));

  const unmatchedBracket = scanProtocolBlocks("Fix [WIP\n<system-reminder>secret3</system-reminder>\narr[0]", omoProfile);
  assert.ok(unmatchedBracket.blocks.some((b) => b.name === "system-reminder" && b.innerText === "secret3"));

  const nestedDirective = scanProtocolBlocks("[[SYSTEM DIRECTIVE: OH-MY-OPENCODE - TODO]]", omoProfile);
  assert.ok(nestedDirective.blocks.some((b) => b.kind === "bracket" && /SYSTEM DIRECTIVE: OH-MY-OPENCODE/.test(b.innerText)));

  const multiBlock = classifyFrame(
    "<system-reminder>ctx</system-reminder>\n<task-notification><summary>done</summary></task-notification>",
    "idle",
    omoProfile,
  );
  assert.equal(multiBlock.tag, "task-notification");
  assert.equal(multiBlock.plane, "agent_tool");

  const claudeRuntime = await import("../builtin-assets/adapters/claude-code/src/domain/protocol-runtime.mjs");
  const zcodeRuntime = await import("../builtin-assets/adapters/zcode/src/domain/protocol-runtime.mjs");
  assert.equal(claudeRuntime.classifyPromptText("<user_request>Hello</user_request>").envelope, null);
  assert.equal(zcodeRuntime.classifyPromptText("<user_request>Hello</user_request>").envelope, null);
});

test("cards & lexer: buildAbsorbedProtocolPart promotes large/multiline/summary harness frames to accordion and scanProtocolBlocks reports budgetExceeded", () => {
  const summaryPart = buildAbsorbedProtocolPart({
    adapterPrefix: "codebuddy",
    tag: "cb_summary",
    plane: "harness",
    text: "short summary",
  });
  assert.equal(summaryPart.content_card.renderer, "accordion");
  assert.equal(summaryPart.command_label, "上下文摘要");

  const multiLinePart = buildAbsorbedProtocolPart({
    adapterPrefix: "codebuddy",
    tag: "custom-harness",
    plane: "harness",
    text: "first line\nsecond line",
  });
  assert.equal(multiLinePart.content_card.renderer, "accordion");
  assert.equal(multiLinePart.command_label, "custom-harness");

  const longPart = buildAbsorbedProtocolPart({
    adapterPrefix: "codebuddy",
    tag: "system-reminder",
    plane: "harness",
    text: "a".repeat(241),
  });
  assert.equal(longPart.content_card.renderer, "accordion");

  const shortPart = buildAbsorbedProtocolPart({
    adapterPrefix: "codebuddy",
    tag: "system-reminder",
    plane: "harness",
    text: "short single line",
  });
  assert.equal(shortPart.content_card.renderer, "compact_action");

  const normalScan = scanProtocolBlocks("<system-reminder>ok</system-reminder> hello", PROFILE);
  assert.equal(normalScan.budgetExceeded, false);

  for (const adapterId of ["antigravity", "claude-code", "codebuddy", "codex", "opencode", "zcode"]) {
    const manifestPath = path.join(repositoryRoot, "builtin-assets/adapters", adapterId, "conversation-adapter.json");
    const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    const ambientCard = manifest.card_kinds.find((entry) => entry.id === `${adapterId}.ambient`);
    assert.ok(ambientCard, `${adapterId}: missing ${adapterId}.ambient card_kind declaration`);
    assert.equal(ambientCard.default_renderer, "compact_action");
    assert.ok(
      ambientCard.allowed_renderers.includes("accordion"),
      `${adapterId}: ${adapterId}.ambient must allow "accordion" renderer in manifest`,
    );
  }
});
