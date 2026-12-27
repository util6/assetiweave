import assert from "node:assert/strict";
import test from "node:test";
import {
  MAX_COMPACTED_TOOL_TEXT_CHARS,
  MAX_ENVELOPE_PART_CHARS,
  MAX_HIGH_VALUE_PART_CHARS,
  applyTextBudgets,
  captureRawCommands,
  compactAmbientActions,
  createPromptSkillExtractorRegistry,
  extractSessionSkillMentions,
  extractTurnSkillMentions,
  normalizeSessionPayload,
  classifyExecution,
  extractLocation,
  reprojectStoredSession,
  PAYLOAD_POLICY_VERSION,
} from "../builtin-assets/adapters/common/payload-policy.mjs";

function card(type, renderer = type === "command" ? "command" : "terminal_output") {
  return { schema_version: 1, kind: `opencode.${type}`, renderer };
}

function part(input) {
  return {
    role: "tool",
    kind: input.kind ?? "tool",
    text: input.text ?? null,
    command: input.command ?? null,
    cwd: input.cwd ?? "/tmp/project",
    status: input.status ?? null,
    exit_code: input.exit_code ?? null,
    command_label: input.command_label ?? null,
    source_execution_id: input.source_execution_id ?? null,
    content_card: input.content_card ?? card(input.cardType ?? "result"),
    metadata_json: JSON.stringify(input.metadata ?? {}),
  };
}

test("payload policy removes stale display projections from persisted metadata", () => {
  const session = { turns: [{ parts: [part({
    cardType: "command",
    command: "git status --short",
    metadata: { shell_execution_projection: { schema_version: 1, nodes: [] }, keep: "raw" },
  })] }] };

  normalizeSessionPayload(session);

  const metadata = JSON.parse(session.turns[0].parts[0].metadata_json);
  assert.equal(metadata.keep, "raw");
  assert.equal(metadata.shell_execution_projection, undefined);
});

test("payload policy keeps read/search pairs positional and removes low-value bodies", () => {
  const session = { turns: [{ parts: [
    part({ cardType: "command", command: "sed -n '1,20p' ./src/main.ts", source_execution_id: "read-1" }),
    part({ text: "1: const noisy = true", source_execution_id: "read-1", status: "completed", exit_code: 0 }),
    part({ cardType: "command", command: "rg TODO ./src", source_execution_id: "search-1" }),
    part({ text: "src/main.ts:1:TODO", source_execution_id: "search-1", status: "completed", exit_code: 0 }),
  ] }] };
  const before = session.turns[0].parts.length;

  normalizeSessionPayload(session);

  const parts = session.turns[0].parts;
  assert.equal(parts.length, before);
  assert.equal(parts[0].command, "/tmp/project/src/main.ts:1-20");
  assert.equal(parts[0].status, "completed");
  assert.equal(parts[0].exit_code, 0);
  assert.equal(parts[1].text, null);
  assert.equal(parts[3].text, null);
  assert.equal(JSON.parse(parts[0].metadata_json).payload_policy_version, PAYLOAD_POLICY_VERSION);
});

test("payload policy keeps only diagnostics for failed shell executions", () => {
  const session = { turns: [{ parts: [
    part({ cardType: "command", command: "npm test", source_execution_id: "shell-1" }),
    part({ text: "stdout that is not useful\nError: failed", source_execution_id: "shell-1", status: "failed", exit_code: 1, metadata: { stderr: "\u001b[31mENOENT\u001b[0m" } }),
  ] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts[0].status, "failed");
  assert.equal(session.turns[0].parts[0].exit_code, 1);
  assert.equal(session.turns[0].parts[1].text, "ENOENT");
});

test("payload policy hides successful shell output while backfilling command status", () => {
  const session = { turns: [{ parts: [
    part({ cardType: "command", command: "pnpm test", source_execution_id: "shell-ok" }),
    part({ text: "388 tests passed", source_execution_id: "shell-ok", status: "completed", exit_code: 0 }),
  ] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts[0].status, "completed");
  assert.equal(session.turns[0].parts[0].exit_code, 0);
  assert.equal(session.turns[0].parts[1].text, null);
});

test("payload policy keeps chained shell commands raw and omits persisted projection", () => {
  const session = { turns: [{ parts: [
    part({
      cardType: "command",
      command: [
        "printf '%s\\n' '--- lint ---'",
        "pnpm lint",
        "printf '\\n--- TESTS ---\\n'",
        "pnpm test",
        "echo '=== done ==='",
      ].join(" && "),
      command_label: "exec",
      source_execution_id: "shell-chain",
    }),
    part({ text: "done", source_execution_id: "shell-chain", status: "completed", exit_code: 0 }),
  ] }] };

  normalizeSessionPayload(session);

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 2);
  assert.equal(parts[0].command, session.turns[0].parts[0].command);
  assert.equal(parts[0].source_execution_id, "shell-chain");
  assert.equal(parts[1].source_execution_id, "shell-chain");
  assert.equal(parts[1].text, null);
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).shell_execution_projection, undefined);
});

test("payload policy preserves the original execution ID without persisting a projection", () => {
  const session = { turns: [{ parts: [
    part({
      cardType: "command",
      command: "printf '%s\\n' '--- status ---'; git status --short",
      command_label: "exec",
      source_execution_id: "shell-single",
    }),
    part({ text: "clean", source_execution_id: "shell-single", status: "completed", exit_code: 0 }),
  ] }] };

  normalizeSessionPayload(session);

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 2);
  assert.equal(parts[0].command, "printf '%s\\n' '--- status ---'; git status --short");
  assert.equal(parts[0].command_label, "exec");
  assert.equal(parts[0].source_execution_id, "shell-single");
  assert.equal(parts[1].source_execution_id, "shell-single");
  assert.equal(parts[1].text, null);
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).shell_execution_projection, undefined);
});

test("payload policy retains printf and echo commands without persisting a projection", () => {
  const session = { turns: [{ parts: [part({
    cardType: "command",
    command: [
      "printf '%s\\n' '--- paths ---'",
      "printf '%s\\n' \"$tmpdir\"",
      "echo 'build completed'",
    ].join("; "),
    command_label: "exec",
    source_execution_id: "shell-output",
  })] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts.length, 1);
  assert.equal(session.turns[0].parts[0].command, [
    "printf '%s\\n' '--- paths ---'",
    "printf '%s\\n' \"$tmpdir\"",
    "echo 'build completed'",
  ].join("; "));
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).shell_execution_projection, undefined);
});

test("payload policy preserves an unlabeled divider in the raw command", () => {
  const session = { turns: [{ parts: [part({
    cardType: "command",
    command: "echo '---'; pnpm test",
    command_label: "exec",
    source_execution_id: "shell-divider",
  })] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts.length, 1);
  assert.equal(session.turns[0].parts[0].command, "echo '---'; pnpm test");
  assert.equal(session.turns[0].parts[0].command_label, "exec");
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).shell_execution_projection, undefined);
});

test("payload policy splits only top-level separators and preserves quoted operators and pipelines", () => {
  const session = { turns: [{ parts: [
    part({
      cardType: "command",
      command: `node -e "console.log('a && b')" && printf 'a;b' |\n  sed 's/;/|/'\npnpm test`,
      source_execution_id: "shell-quoted",
    }),
  ] }] };

  normalizeSessionPayload(session);

  const parts = session.turns[0].parts;
  assert.deepEqual(parts.map((item) => item.command), [
    `node -e "console.log('a && b')" && printf 'a;b' |\n  sed 's/;/|/'\npnpm test`,
  ]);
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).shell_execution_projection, undefined);
});

test("payload policy keeps heredoc and shell control-flow scripts as one command", () => {
  const scripts = [
    "python3 - <<'PY'\nprint('first; second && third')\nPY",
    "for file in a b; do echo \"$file\"; done",
  ];

  for (const [index, command] of scripts.entries()) {
    const session = { turns: [{ parts: [part({
      cardType: "command",
      command,
      source_execution_id: `shell-script-${index}`,
    })] }] };

    normalizeSessionPayload(session);

    assert.equal(session.turns[0].parts.length, 1);
    assert.equal(session.turns[0].parts[0].command, command);
  }
});

test("payload policy marks ambiguous execution results as unclassified", () => {
  const session = { turns: [{ parts: [
    part({ text: "opaque tool payload", source_execution_id: "opaque-1", metadata: {} }),
  ] }] };

  normalizeSessionPayload(session);

  const metadata = JSON.parse(session.turns[0].parts[0].metadata_json);
  assert.equal(metadata.execution_kind, "unclassified");
  assert.equal(session.turns[0].parts[0].text, "opaque tool payload");
});

test("payload policy does not mistake todowrite results for file changes", () => {
  const session = { turns: [{ parts: [part({
    text: "更新任务列表\n验证测试结果",
    source_execution_id: "todo-1",
    content_card: card("result", "plain"),
    metadata: { source_type: "tool", tool: "todowrite" },
  })] }] };

  normalizeSessionPayload(session);

  const [normalizedPart] = session.turns[0].parts;
  assert.equal(normalizedPart.kind, "tool");
  assert.equal(normalizedPart.text, "更新任务列表\n验证测试结果");
  assert.equal(normalizedPart.content_card.renderer, "plain");
  assert.equal(JSON.parse(normalizedPart.metadata_json).execution_kind, "unclassified");
});

test("payload policy preserves ambiguous completed results without an exact command ID", () => {
  const session = { turns: [{ parts: [
    part({
      text: "completed payload whose semantics are unknown",
      source_execution_id: "opaque-completed",
      status: "completed",
      exit_code: 0,
      metadata: {},
    }),
  ] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts[0].text, "completed payload whose semantics are unknown");
  assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).execution_kind, "unclassified");
});

test("payload policy splits one multi-file diff into one file-change Part per file", () => {
  const diff = [
    "Script completed",
    "diff --git a/a.txt b/a.txt",
    "--- a/a.txt",
    "+++ b/a.txt",
    "@@ -1 +1 @@",
    "-old",
    "+new",
    "diff --git a/image.png b/image.png",
    "Binary files a/image.png and b/image.png differ",
    "Wall time 0.1 seconds",
  ].join("\n");
  const session = { turns: [{ parts: [
    part({ kind: "file_change", text: diff, source_execution_id: "patch-1", content_card: card("result") }),
  ] }] };

  normalizeSessionPayload(session);

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 2);
  assert.match(parts[0].text, /^diff --git a\/a\.txt b\/a\.txt/m);
  assert.doesNotMatch(parts[0].text, /Binary files a\/image\.png and b\/image\.png differ/);
  assert.match(parts[1].text, /^diff --git a\/image\.png b\/image\.png/m);
  assert.match(parts[1].text, /Binary files a\/image\.png and b\/image\.png differ/);
  for (const [index, part] of parts.entries()) {
    assert.equal(part.content_card.kind, "opencode.file-change");
    assert.equal(part.content_card.renderer, "diff");
    assert.equal(part.source_execution_id, "patch-1");
    const metadata = JSON.parse(part.metadata_json);
    assert.equal(metadata.file_change_index, index + 1);
    assert.equal(metadata.file_change_count, 2);
    assert.equal(metadata.file_path, index === 0 ? "a.txt" : "image.png");
    assert.equal(part.text.includes("Script completed"), false);
    assert.equal(part.text.includes("Wall time"), false);
  }
});

test("payload policy splits headerless files without treating hunk content as file headers", () => {
  const session = { turns: [{ parts: [part({
    kind: "file_change",
    source_execution_id: "patch-headerless",
    content_card: card("result"),
    text: [
      "--- a/first.txt",
      "+++ b/first.txt",
      "@@ -1,2 +1,2 @@",
      "--- old content",
      "+++ new content",
      "--- a/second.txt",
      "+++ b/second.txt",
      "@@ -1 +1 @@",
      "-before",
      "+after",
    ].join("\n"),
  })] }] };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts.length, 2);
  assert.match(session.turns[0].parts[0].text, /--- old content\n\+\+\+ new content/);
  assert.doesNotMatch(session.turns[0].parts[0].text, /second\.txt/);
  assert.match(session.turns[0].parts[1].text, /second\.txt/);
});

test("payload policy keeps an empty file change hidden behind a valid Result descriptor", () => {
  const session = { turns: [{ parts: [
    part({
      kind: "file_change",
      text: "   ",
      source_execution_id: "patch-empty",
      content_card: card("result", "diff"),
    }),
  ] }] };

  normalizeSessionPayload(session);

  const result = session.turns[0].parts[0];
  assert.equal(result.text, null);
  assert.equal(result.content_card.kind, "opencode.result");
  assert.equal(result.content_card.renderer, "terminal_output");
});

test("payload policy reconstructs file headers for Antigravity diff blocks", () => {
  const session = { turns: [{ parts: [
    part({
      kind: "file_change",
      text: [
        "Created At: 2026-08-09T00:00:00Z",
        "The following changes were made by the edit tool to: /tmp/project/src/main.ts. If relevant, run checks.",
        "[diff_block_start]",
        "@@ -1 +1 @@",
        "-old",
        "+new",
        "[diff_block_end]",
        "surrounding log",
      ].join("\n"),
      content_card: card("result"),
      metadata: { source_type: "CODE_ACTION" },
    }),
  ] }] };

  normalizeSessionPayload(session);

  assert.match(session.turns[0].parts[0].text, /^diff --git a\/tmp\/project\/src\/main\.ts b\/tmp\/project\/src\/main\.ts/);
  assert.match(session.turns[0].parts[0].text, /@@ -1 \+1 @@\n-old\n\+new/);
  assert.equal(session.turns[0].parts[0].content_card.kind, "opencode.file-change");
  assert.equal(session.turns[0].parts[0].text.includes("surrounding log"), false);
});

test("payload policy reduces one-megabyte read and successful stdout payloads by at least 95 percent", () => {
  const oneMegabyte = "x".repeat(1024 * 1024);
  const diff = [
    "diff --git a/src/main.ts b/src/main.ts",
    "--- a/src/main.ts",
    "+++ b/src/main.ts",
    "@@ -1 +1 @@",
    "-old",
    "+new",
  ].join("\n");
  const session = { turns: [{ parts: [
    part({ cardType: "command", command: "cat src/main.ts", source_execution_id: "read-large" }),
    part({ text: oneMegabyte, source_execution_id: "read-large", status: "completed", exit_code: 0 }),
    part({ cardType: "command", command: "pnpm test", source_execution_id: "shell-large" }),
    part({ text: oneMegabyte, source_execution_id: "shell-large", status: "completed", exit_code: 0 }),
    part({ kind: "file_change", text: diff, source_execution_id: "patch-large", content_card: card("result") }),
  ] }] };
  const beforeBytes = session.turns[0].parts.reduce((total, candidate) => total + Buffer.byteLength(candidate.text ?? ""), 0);
  const beforeCount = session.turns[0].parts.length;

  normalizeSessionPayload(session);

  const afterBytes = session.turns[0].parts.reduce((total, candidate) => total + Buffer.byteLength(candidate.text ?? ""), 0);
  assert.equal(session.turns[0].parts.length, beforeCount);
  assert.ok(afterBytes <= beforeBytes * 0.05, `${afterBytes} bytes remained from ${beforeBytes}`);
  assert.equal(session.turns[0].parts[1].text, null);
  assert.equal(session.turns[0].parts[3].text, null);
  assert.equal(session.turns[0].parts[4].text, diff);
  assert.equal(session.turns[0].parts[4].content_card.kind, "opencode.file-change");
});

test("payload policy classifies structured tool calls and tags signal: ambient for read/search", () => {
  assert.equal(classifyExecution({ toolName: "view_file" }), "read");
  assert.equal(classifyExecution({ toolName: "grep_search" }), "search");
  assert.equal(classifyExecution({ toolName: "list_dir" }), "read");
  assert.equal(classifyExecution({ toolName: "write_to_file" }), "file_change");
  assert.equal(classifyExecution({ toolName: "update_plan" }), "plan");
  assert.equal(classifyExecution({ toolName: "invoke_subagent" }), "subagent");

  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          command: "view_file: /Users/test/main.rs",
          source_execution_id: "tool-read-1",
          metadata: {
            tool_name: "view_file",
            tool_input: { AbsolutePath: "/Users/test/main.rs", StartLine: 1, EndLine: 50 },
          },
        }),
        part({
          text: "1: fn main() {}\n" + "2: println!();\n".repeat(100),
          source_execution_id: "tool-read-1",
          status: "completed",
          exit_code: 0,
        }),
      ],
    }],
  };

  normalizeSessionPayload(session);

  const [cmdPart, resPart] = session.turns[0].parts;
  const cmdMeta = JSON.parse(cmdPart.metadata_json);
  const resMeta = JSON.parse(resPart.metadata_json);

  assert.equal(cmdMeta.execution_kind, "read");
  assert.equal(cmdMeta.signal, "ambient");
  assert.equal(cmdMeta.file_path, "/Users/test/main.rs");
  assert.equal(cmdMeta.line_start, 1);
  assert.equal(cmdMeta.line_end, 50);

  // Result body must be stripped to null, and tagged as ambient
  assert.equal(resPart.text, null);
  assert.equal(resMeta.execution_kind, "read");
  assert.equal(resMeta.signal, "ambient");
});

test("payload policy retains error diagnostic and focus signal for failed read", () => {
  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          command: "view_file: /Users/test/missing.rs",
          source_execution_id: "tool-read-fail",
          metadata: {
            tool_name: "view_file",
            tool_input: { AbsolutePath: "/Users/test/missing.rs" },
          },
        }),
        part({
          text: "Error: No such file or directory",
          source_execution_id: "tool-read-fail",
          status: "failed",
          exit_code: 1,
        }),
      ],
    }],
  };

  normalizeSessionPayload(session);

  const [cmdPart, resPart] = session.turns[0].parts;
  const resMeta = JSON.parse(resPart.metadata_json);

  assert.equal(resPart.text, "Error: No such file or directory");
  assert.equal(resMeta.signal, "focus");
});

test("compactAmbientActions collapses mixed read/search tools and shell commands into one ambient card while guarding unsafe/skill/failed steps", () => {
  const session = {
    turns: [{
      parts: [
        {
          role: "tool",
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/src/a.ts#L1-20",
          source_execution_id: "r-1",
          content_card: { schema_version: 1, kind: "antigravity.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata_json: JSON.stringify({ type: "ambient", signal: "ambient", execution_kind: "read", file_path: "/tmp/project/src/a.ts", source_execution_id: "r-1" }),
        },
        part({
          cardType: "result",
          text: "const a = 1;",
          source_execution_id: "r-1",
          metadata: { execution_kind: "read", signal: "ambient", file_path: "/tmp/project/src/a.ts" },
        }),
        part({
          cardType: "result",
          text: "[VIEW_FILE] unmatched snapshot",
          metadata: { execution_kind: "read", file_path: "/tmp/project/src/a.ts" },
        }),
        part({
          cardType: "command",
          command: 'rg -n "foo" ./src',
          cwd: "/tmp/project",
          source_execution_id: "rg-1",
        }),
        part({
          cardType: "result",
          text: "src/a.ts:1:foo",
          source_execution_id: "rg-1",
        }),
        part({
          cardType: "command",
          command: "sed -n '10,30p' ./src/b.ts",
          cwd: "/tmp/project",
          source_execution_id: "sed-1",
        }),
        part({
          cardType: "result",
          text: "line 10..30",
          source_execution_id: "sed-1",
        }),
        part({
          cardType: "command",
          command: "cat ./skills/demo/SKILL.md",
          cwd: "/tmp/project",
          source_execution_id: "skill-cat",
        }),
        part({
          cardType: "command",
          command: "sed -i 's/a/b/' ./src/a.ts",
          cwd: "/tmp/project",
          source_execution_id: "mutating-sed",
        }),
        part({
          cardType: "command",
          command: "rg foo src && pnpm test",
          cwd: "/tmp/project",
          source_execution_id: "chained-cmd",
        }),
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  normalizeSessionPayload(session);
  compactAmbientActions(session, { adapterPrefix: "antigravity", rawCommands });

  const parts = session.turns[0].parts;
  assert.equal(parts[0].content_card?.kind, "antigravity.ambient");
  assert.equal(parts[0].content_card?.renderer, "compact_action");
  assert.deepEqual(parts[0].text.split("\n"), [
    "Read /tmp/project/src/a.ts#L1-20",
    'Search "foo" @ /tmp/project/src',
    "Read /tmp/project/src/b.ts#L10-30",
  ]);
  assert.equal(parts.length, 4);
  assert.equal(parts[1].command, "/tmp/project/skills/demo/SKILL.md");
  assert.equal(parts[2].content_card?.kind, "opencode.command");
  assert.notEqual(parts[2].content_card?.semantic_role, "ambient");
  assert.equal(parts[3].command, "rg foo src && pnpm test");
});

test("reprojectStoredSession converts legacy DB tool & shell parts while preserving SKILL.md and edits", () => {
  const stored = {
    id: "session-legacy-1",
    adapter_id: "antigravity",
    workspace_path: "/Users/util6/code-space/util6-agents",
    turns: [
      {
        id: "turn-1",
        turn_index: 0,
        prompt: "/assetiweave-memory query",
        response: "Found the matching sessions.",
        parts: [
          {
            part_index: 0,
            role: "user",
            kind: "text",
            text: "/assetiweave-memory query",
          },
          {
            part_index: 1,
            role: "tool",
            kind: "tool",
            text: "Tool: read_file\nPath: /Users/util6/.gemini/config/skills/assetiweave-memory/SKILL.md",
            content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
          },
          {
            part_index: 2,
            role: "tool",
            kind: "tool",
            text: "Tool: read_file\nPath: /tmp/project/src/a.ts\nStartLine: 1\nEndLine: 40",
            content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
          },
          {
            part_index: 3,
            role: "tool",
            kind: "tool",
            text: "Tool: grep_search\nQuery: reproject\nSearchPath: /tmp/project/src",
            content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
          },
          {
            part_index: 4,
            role: "assistant",
            kind: "command",
            command: "ls -la /Users/util6/code-space/util6-agents/cursor",
            content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
          },
          {
            part_index: 5,
            role: "tool",
            kind: "tool",
            text: "Tool: write_file\nTargetFile: /tmp/project/src/out.py\nContent: import json",
            content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
          },
          {
            part_index: 6,
            role: "tool",
            kind: "tool",
            text: "Tool: edit_file\nTargetFile: /tmp/project/src/a.ts",
            content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
          },
          {
            part_index: 7,
            role: "assistant",
            kind: "diff",
            text: "/tmp/project/src/a.ts",
            content_card: { schema_version: 1, kind: "antigravity.file_change", semantic_role: "file-change", renderer: "diff" },
          },
          {
            part_index: 8,
            role: "assistant",
            kind: "text",
            text: "Found the matching sessions.",
          },
        ],
      },
    ],
  };

  const reprojected = reprojectStoredSession(stored);
  assert.equal(reprojected.turns[0].prompt, "/assetiweave-memory query");
  assert.equal(reprojected.turns[0].response, "Found the matching sessions.");

  const kinds = reprojected.turns[0].parts.map((p) => p.content_card?.kind || p.kind);
  assert.deepEqual(kinds, [
    "text",
    "antigravity.tool", // SKILL.md untouched
    "antigravity.ambient", // read_file + grep_search + ls -la collapsed into 1 part!
    "antigravity.tool", // write_file kept (no matching file_change)
    "antigravity.file_change", // edit_file dropped because duplicate of file_change
    "text",
  ]);
  assert.deepEqual(reprojected.turns[0].parts[2].text.split("\n"), [
    "Read /tmp/project/src/a.ts#L1-40",
    'Search "reproject" @ /tmp/project/src',
    "List /Users/util6/code-space/util6-agents/cursor",
  ]);
});

test("compactAmbientActions collapses mixed pipes, chains, concurrent empty results, and preserves prompt_envelope", () => {
  const ambientCard = {
    schema_version: 1,
    kind: "antigravity.ambient",
    semantic_role: "ambient",
    renderer: "compact_action",
  };
  const session = {
    turns: [{
      parts: [
        {
          role: "user",
          kind: "text",
          text: "<t3_code_instructions>host rules</t3_code_instructions>",
          content_card: {
            schema_version: 1,
            kind: "prompt_envelope",
            semantic_role: "ambient",
            renderer: "accordion",
          },
          metadata_json: JSON.stringify({ type: "prompt_envelope", format: "markdown" }),
        },
        part({
          kind: "command",
          command: 'rg -n "turn_kind" backend | head -n 90',
          source_execution_id: "exec-1",
          content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
        }),
        part({
          kind: "tool",
          text: "backend/asset_core/src/lib.rs:1",
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-1",
          content_card: { schema_version: 1, kind: "antigravity.result", renderer: "terminal_output" },
          metadata: { type: "result", status: "completed", exit_code: 0 },
        }),
        part({
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/backend/a.rs#L1-120",
          source_execution_id: "exec-2",
          content_card: ambientCard,
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/tmp/project/backend/a.rs" },
        }),
        part({
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/frontend/b.ts#L375-435",
          source_execution_id: "exec-3",
          content_card: ambientCard,
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/tmp/project/frontend/b.ts" },
        }),
        part({
          kind: "tool",
          text: "",
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-ghost",
          content_card: { schema_version: 1, kind: "antigravity.result", renderer: "terminal_output" },
          metadata: { type: "result", status: "completed", exit_code: 0 },
        }),
        part({
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/backend/c.rs#L175-310",
          source_execution_id: "exec-4",
          content_card: ambientCard,
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/tmp/project/backend/c.rs" },
        }),
        part({
          kind: "command",
          command: 'rg -n "xml" frontend 2>/dev/null | head -n 80',
          source_execution_id: "exec-5",
          content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
        }),
        part({
          kind: "tool",
          text: "frontend/src/xml.ts:10",
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-5",
          content_card: { schema_version: 1, kind: "antigravity.result", renderer: "terminal_output" },
          metadata: { type: "result", status: "completed", exit_code: 0 },
        }),
        part({
          kind: "command",
          command: 'rg -n "a" src && rg -n "b" src 2>/dev/null | head -n 60',
          source_execution_id: "exec-6",
          content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
        }),
        part({
          kind: "tool",
          text: "src/a.ts:1",
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-6",
          content_card: { schema_version: 1, kind: "antigravity.result", renderer: "terminal_output" },
          metadata: { type: "result", status: "completed", exit_code: 0 },
        }),
        part({
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/backend/d.rs#L380-496",
          source_execution_id: "exec-7",
          content_card: ambientCard,
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/tmp/project/backend/d.rs" },
        }),
        {
          role: "assistant",
          kind: "text",
          text: "Found all references.",
          content_card: { schema_version: 1, kind: "antigravity.answer", renderer: "markdown" },
        },
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  const normalized = normalizeSessionPayload(session);
  const compacted = compactAmbientActions(normalized, { adapterPrefix: "antigravity", rawCommands });
  const parts = compacted.turns[0].parts;

  assert.equal(parts.length, 3);
  assert.equal(parts[0].content_card.kind, "prompt_envelope");
  assert.match(parts[0].text, /<t3_code_instructions>/);

  assert.equal(parts[1].content_card.kind, "antigravity.ambient");
  assert.equal(parts[1].content_card.semantic_role, "ambient");
  assert.equal(parts[1].content_card.renderer, "compact_action");
  const lines = parts[1].text.split("\n");
  assert.equal(lines.length, 8);
  for (const line of lines) {
    assert.match(line, /^(Read|Outline|Symbol|List|Fetch|Search|Find)\s+(.+)$/i);
  }
  assert.deepEqual(lines, [
    'Search "turn_kind" @ /tmp/project/backend',
    "Read /tmp/project/backend/a.rs#L1-120",
    "Read /tmp/project/frontend/b.ts#L375-435",
    "Read /tmp/project/backend/c.rs#L175-310",
    'Search "xml" @ /tmp/project/frontend',
    'Search "a" @ /tmp/project/src',
    'Search "b" @ /tmp/project/src',
    "Read /tmp/project/backend/d.rs#L380-496",
  ]);
  const ambientMeta = JSON.parse(parts[1].metadata_json);
  assert.equal(ambientMeta.batch_count, 8);
  assert.equal(ambientMeta.payload_policy_version, PAYLOAD_POLICY_VERSION);

  assert.equal(parts[2].content_card.kind, "antigravity.answer");
});

test("compactAmbientActions accepts dividers, || true fallbacks, rg --files, multi-name find, and multi-dir ls", () => {
  const command = 'echo "=== files ==="; ls -la dir1 dir2 && find src -name "*.ts" -o -name "*.rs" && rg --files backend || true';
  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          kind: "command",
          command,
          cwd: "/tmp/project",
          source_execution_id: "exec-div",
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "dir1/a.ts",
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-div",
        }),
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  const compacted = compactAmbientActions(normalizeSessionPayload(session), {
    adapterPrefix: "opencode",
    rawCommands,
  });
  const parts = compacted.turns[0].parts;
  assert.equal(parts.length, 1);
  assert.equal(parts[0].content_card.kind, "opencode.ambient");
  assert.deepEqual(parts[0].text.split("\n"), [
    "List /tmp/project/dir1",
    "List /tmp/project/dir2",
    "Find *.ts @ /tmp/project/src",
    "Find @ /tmp/project/backend",
  ]);
  assert.equal(JSON.parse(parts[0].metadata_json).batch_count, 4);
});

test("payload policy keeps mutating, redirected, unsafe git, or control-flow shell commands non-ambient", () => {
  const unsafeCommands = [
    "rg foo ./src && pnpm test",
    "rg foo > out.txt",
    "rg foo | tee out.txt",
    "rg foo | xargs rm",
    "sed -i 's/a/b/g' src/a.ts",
    "git checkout -b feat && rg foo src",
    "git -c core.pager=cat status",
    "git branch -D old",
    "git branch new-branch",
    "git diff --output=out.patch",
    'rg "$(whoami)" src',
    "rg `id` src",
    "cat <<EOF\nhello\nEOF",
    "awk '{system(\"id\")}' a.txt",
    "fd -e ts -x rm {}",
  ];

  for (const cmd of unsafeCommands) {
    const session = {
      turns: [{
        parts: [
          part({
            cardType: "command",
            kind: "command",
            command: cmd,
            source_execution_id: "exec-unsafe",
          }),
          part({
            cardType: "result",
            kind: "tool",
            text: "output",
            status: "completed",
            exit_code: 0,
            source_execution_id: "exec-unsafe",
          }),
        ],
      }],
    };
    const rawCommands = captureRawCommands(session);
    const compacted = compactAmbientActions(normalizeSessionPayload(session), {
      adapterPrefix: "opencode",
      rawCommands,
    });
    const cmdPart = compacted.turns[0].parts[0];
    assert.equal(cmdPart.content_card.kind, "opencode.command", `expected command card for: ${cmd}`);
    assert.equal(cmdPart.command, cmd, `expected raw command preserved for: ${cmd}`);
    const cmdMeta = JSON.parse(cmdPart.metadata_json);
    assert.equal(cmdMeta.execution_kind, "shell", `expected execution_kind=shell for: ${cmd}`);
    assert.equal(cmdMeta.signal, undefined, `expected no ambient signal for: ${cmd}`);
  }

  // Empty result outside an active ambient batch must not be dropped.
  const loneCommand = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          kind: "command",
          command: "pnpm run lint",
          source_execution_id: "exec-lone",
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: null,
          status: "completed",
          exit_code: 0,
          source_execution_id: "exec-lone",
        }),
      ],
    }],
  };
  const compactedLone = compactAmbientActions(normalizeSessionPayload(loneCommand), {
    adapterPrefix: "opencode",
    rawCommands: captureRawCommands(loneCommand),
  });
  assert.equal(compactedLone.turns[0].parts.length, 2);
});

test("reprojectStoredSession protects prompt_envelope and collapses legacy piped shell + read_file", () => {
  const stored = {
    adapter_id: "antigravity",
    workspace_path: "/tmp/project",
    turns: [{
      turn_index: 0,
      prompt: "Check xml handling",
      parts: [
        {
          part_index: 0,
          role: "user",
          kind: "text",
          text: "<t3_code_instructions>rules</t3_code_instructions>",
          content_card: {
            schema_version: 1,
            kind: "prompt_envelope",
            semantic_role: "ambient",
            renderer: "accordion",
          },
          metadata_json: JSON.stringify({ type: "prompt_envelope", format: "markdown" }),
        },
        {
          part_index: 1,
          role: "tool",
          kind: "command",
          command: 'rg -n "xml" frontend 2>/dev/null | head -n 80',
          source_execution_id: "legacy-1",
          content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
        },
        {
          part_index: 2,
          role: "tool",
          kind: "tool",
          text: "",
          status: "completed",
          exit_code: 0,
          source_execution_id: "legacy-ghost",
          content_card: { schema_version: 1, kind: "antigravity.result", renderer: "terminal_output" },
        },
        {
          part_index: 3,
          role: "tool",
          kind: "tool",
          text: "Tool: read_file\nTargetFile: /tmp/project/src/a.ts\nStartLine: 1\nEndLine: 40",
          source_execution_id: "legacy-2",
          content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "card" },
        },
        {
          part_index: 4,
          role: "assistant",
          kind: "text",
          text: "All done.",
          content_card: { schema_version: 1, kind: "antigravity.answer", renderer: "markdown" },
        },
      ],
    }],
  };

  const reprojected = reprojectStoredSession(stored);
  const parts = reprojected.turns[0].parts;
  assert.deepEqual(parts.map((p) => p.content_card?.kind), [
    "prompt_envelope",
    "antigravity.ambient",
    "antigravity.answer",
  ]);
  assert.deepEqual(parts[1].text.split("\n"), [
    'Search "xml" @ /tmp/project/frontend',
    "Read /tmp/project/src/a.ts#L1-40",
  ]);
  assert.equal(JSON.parse(parts[1].metadata_json).batch_count, 2);
});

test("payload policy never flips read or search output containing exit code text into failed status", () => {
  const session = {
    turns: [{
      parts: [
        part({
          text: "Tool: read_file\nPath: /tmp/project/tests/exit.test.ts",
          source_execution_id: "read-exit-code",
          content_card: { schema_version: 1, kind: "antigravity.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata: { tool_name: "read_file", execution_kind: "read", signal: "ambient" },
        }),
        part({
          text: "Showing lines 1-5 of 10\n1: test('exit code', () => {\n2:   const s = 'Process exited with code 1.';\n3:   throw 'error: failed';\n4: });",
          source_execution_id: "read-exit-code",
          content_card: { schema_version: 1, kind: "antigravity.result", semantic_role: "result", renderer: "terminal_output" },
          metadata: { tool_name: "read_file", execution_kind: "read", signal: "ambient" },
        }),
        part({
          text: 'Search "exit code" @ /tmp/project',
          source_execution_id: "search-exit-code",
          content_card: { schema_version: 1, kind: "antigravity.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata: { tool_name: "grep_search", execution_kind: "search", signal: "ambient" },
        }),
        part({
          text: "src/app.log:42:ELIFECYCLE Command failed with exit code 100",
          source_execution_id: "search-exit-code",
          content_card: { schema_version: 1, kind: "antigravity.result", semantic_role: "result", renderer: "terminal_output" },
          metadata: { tool_name: "grep_search", execution_kind: "search", signal: "ambient" },
        }),
      ],
    }],
  };

  normalizeSessionPayload(session);

  const resultParts = session.turns[0].parts.filter((p) => p.content_card?.kind === "antigravity.result");
  assert.equal(resultParts.length, 2);
  assert.equal(resultParts[0].status, "completed");
  assert.equal(resultParts[0].exit_code, 0);
  assert.equal(resultParts[0].text, null);
  assert.equal(resultParts[1].status, "completed");
  assert.equal(resultParts[1].exit_code, 0);
  assert.equal(resultParts[1].text, null);
});

test("payload policy parses bare Command exited with code 0 and drops paired successful unclassified results", () => {
  const session = {
    turns: [{
      parts: [
        part({
          kind: "command",
          command: "cargo check",
          source_execution_id: "cmd-bare-0",
          content_card: { schema_version: 1, kind: "antigravity.command", renderer: "command" },
          metadata: { type: "command", tool_name: "run_command", source_execution_id: "cmd-bare-0" },
        }),
        part({
          text: "Command exited with code 0.\n\nNo output from the command.",
          source_execution_id: "cmd-bare-0",
          content_card: { schema_version: 1, kind: "antigravity.result", semantic_role: "result", renderer: "terminal_output" },
          metadata: { type: "result", tool_name: "run_command", source_execution_id: "cmd-bare-0" },
        }),
        part({
          text: "Tool: custom_paired_tool",
          source_execution_id: "unclassified-paired",
          content_card: { schema_version: 1, kind: "antigravity.tool", renderer: "plain" },
          metadata: { type: "tool", tool_name: "custom_paired_tool", source_execution_id: "unclassified-paired" },
        }),
        part({
          text: "{\"huge\":\"json payload that should be cleared\"}",
          status: "success",
          exit_code: 0,
          source_execution_id: "unclassified-paired",
          content_card: { schema_version: 1, kind: "antigravity.result", semantic_role: "result", renderer: "terminal_output" },
          metadata: { type: "result", tool_name: "custom_paired_tool", source_execution_id: "unclassified-paired" },
        }),
      ],
    }],
  };

  normalizeSessionPayload(session);

  assert.equal(session.turns[0].parts.length, 2, "both shell and paired unclassified empty results are dropped");
  assert.equal(session.turns[0].parts[0].status, "completed");
  assert.equal(session.turns[0].parts[0].exit_code, 0);
  assert.equal(session.turns[0].parts[1].text, "Tool: custom_paired_tool");
});

test("compactAmbientActions merges pure read-only git commands into ambient batches and preserves failed git commands", () => {
  const readOnlyGitCommands = [
    "git status",
    "git status --short",
    "git log -n 8 --oneline",
    "git show HEAD",
    "git rev-parse --short HEAD",
    "git branch --show-current",
    "git branch -a",
    "git diff --stat",
    "git -C subdir status",
  ];

  const ambientCard = {
    schema_version: 1,
    kind: "codex.ambient",
    semantic_role: "ambient",
    renderer: "compact_action",
  };
  const session = {
    turns: [{
      parts: [
        {
          role: "tool",
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/src/a.ts#L1-10",
          source_execution_id: "r-before",
          content_card: ambientCard,
          metadata_json: JSON.stringify({ type: "ambient", signal: "ambient", execution_kind: "read", file_path: "/tmp/project/src/a.ts" }),
        },
        ...readOnlyGitCommands.flatMap((cmd, idx) => [
          part({
            cardType: "command",
            kind: "command",
            command: cmd,
            cwd: "/tmp/project",
            source_execution_id: `git-ro-${idx}`,
            content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
          }),
          part({
            cardType: "result",
            kind: "tool",
            text: "ok",
            status: "completed",
            exit_code: 0,
            source_execution_id: `git-ro-${idx}`,
            content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
          }),
        ]),
        part({
          cardType: "command",
          kind: "command",
          command: "rg foo src",
          cwd: "/tmp/project",
          source_execution_id: "rg-after",
          content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "src/a.ts:1:foo",
          status: "completed",
          exit_code: 0,
          source_execution_id: "rg-after",
          content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
        }),
        part({
          cardType: "command",
          kind: "command",
          command: "git log -n 3",
          cwd: "/tmp/project",
          source_execution_id: "git-fail",
          content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "fatal: not a git repository",
          status: "failed",
          exit_code: 128,
          source_execution_id: "git-fail",
          content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
        }),
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  normalizeSessionPayload(session);
  compactAmbientActions(session, { adapterPrefix: "codex", rawCommands });

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 3, "read-only git merges into 1 ambient card while failed git stays separate");
  assert.equal(parts[0].content_card?.kind, "codex.ambient");
  const lines = parts[0].text.split("\n");
  assert.equal(lines.length, 1 + readOnlyGitCommands.length + 1);
  for (const line of lines) {
    assert.match(line, /^(Read|Outline|Symbol|List|Fetch|Search|Find)\s+(.+)$/i);
  }
  assert.equal(parts[1].content_card?.kind, "codex.command");
  assert.equal(parts[1].exit_code, 128);
  assert.equal(parts[2].content_card?.kind, "codex.result");
});

test("compactAmbientActions merges adjacent pure reasoning parts without losing text or crossing boundaries", () => {
  const reasoningCard = {
    schema_version: 1,
    kind: "codebuddy.reasoning",
    semantic_role: "reasoning",
    renderer: "reasoning",
  };
  const session = {
    turns: [{
      parts: [
        {
          role: "assistant",
          kind: "reasoning",
          text: "First thought.",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "assistant",
          kind: "reasoning",
          text: "Second thought.",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "assistant",
          kind: "reasoning",
          text: "   ",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "assistant",
          kind: "reasoning",
          text: "Third thought.",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "tool",
          kind: "tool",
          tool_name: "read_file",
          text: "Read /tmp/project/src/a.ts",
          source_execution_id: "exec-mid",
          content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata_json: JSON.stringify({ type: "ambient", signal: "ambient", execution_kind: "read", file_path: "/tmp/project/src/a.ts" }),
        },
        {
          role: "assistant",
          kind: "reasoning",
          text: "Translated thought.",
          translated_text: "已翻译的思考。",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "assistant",
          kind: "reasoning",
          text: "Untranslated thought.",
          content_card: reasoningCard,
          metadata_json: JSON.stringify({}),
        },
        {
          role: "assistant",
          kind: "text",
          text: "Final answer.",
          content_card: { schema_version: 1, kind: "codebuddy.answer", renderer: "markdown" },
          metadata_json: JSON.stringify({}),
        },
      ],
    }],
  };

  compactAmbientActions(session, { adapterPrefix: "codebuddy" });

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 5);
  assert.equal(parts[0].text, "First thought.\n\nSecond thought.\n\nThird thought.");
  assert.equal(JSON.parse(parts[0].metadata_json).merged_count, 4);
  assert.equal(parts[1].content_card?.kind, "codebuddy.ambient");
  assert.equal(parts[2].text, "Translated thought.");
  assert.equal(parts[2].translated_text, "已翻译的思考。");
  assert.equal(parts[3].text, "Untranslated thought.");
  assert.equal(parts[4].text, "Final answer.");
});

test("read-only git failure text without explicit exit_code stays failed and non-ambient", () => {
  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          kind: "command",
          command: "git status --short",
          cwd: "/tmp/project",
          source_execution_id: "git-no-exit-fail",
          content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "Error: failed",
          source_execution_id: "git-no-exit-fail",
          content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
        }),
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  normalizeSessionPayload(session);
  compactAmbientActions(session, { adapterPrefix: "codex", rawCommands });

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 2);
  assert.equal(parts[0].content_card?.kind, "codex.command");
  assert.equal(parts[0].command, "git status --short");
  assert.equal(parts[0].status, "failed");
  assert.equal(parts[0].exit_code, 1);
  assert.equal(parts[1].text, "Error: failed");
});

test("git branch optional value flags never consume branch names and unsafe diff flags stay non-ambient", () => {
  const cases = [
    "git branch --abbrev new-branch",
    "git branch --color new-branch",
    "git log --output=/tmp/x.log",
    "git show --ext-diff HEAD",
    "git show --textconv HEAD",
  ];
  for (const command of cases) {
    const session = {
      turns: [{
        parts: [
          part({
            cardType: "command",
            kind: "command",
            command,
            cwd: "/tmp/project",
            source_execution_id: `unsafe-${command}`,
            content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
          }),
          part({
            cardType: "result",
            kind: "tool",
            text: "ok",
            status: "completed",
            exit_code: 0,
            source_execution_id: `unsafe-${command}`,
            content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
          }),
        ],
      }],
    };
    const rawCommands = captureRawCommands(session);
    normalizeSessionPayload(session);
    compactAmbientActions(session, { adapterPrefix: "codex", rawCommands });
    assert.equal(
      session.turns[0].parts[0].content_card?.kind,
      "codex.command",
      `command must NOT be compacted as ambient: ${command}`,
    );
  }

  const safeSession = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          kind: "command",
          command: "git branch --abbrev=8 -a",
          cwd: "/tmp/project",
          source_execution_id: "safe-branch",
          content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "* main",
          status: "completed",
          exit_code: 0,
          source_execution_id: "safe-branch",
          content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
        }),
      ],
    }],
  };
  const safeRaw = captureRawCommands(safeSession);
  normalizeSessionPayload(safeSession);
  compactAmbientActions(safeSession, { adapterPrefix: "codex", rawCommands: safeRaw });
  assert.equal(safeSession.turns[0].parts.length, 1);
  assert.equal(safeSession.turns[0].parts[0].content_card?.kind, "codex.ambient");
});

test("read-only git fatal output without exit_code stays failed and non-ambient", () => {
  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          kind: "command",
          command: "git status",
          cwd: "/tmp/project",
          source_execution_id: "git-fatal-no-exit",
          content_card: { schema_version: 1, kind: "codex.command", renderer: "command" },
        }),
        part({
          cardType: "result",
          kind: "tool",
          text: "fatal: not a git repository (or any of the parent directories): .git",
          source_execution_id: "git-fatal-no-exit",
          content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
        }),
      ],
    }],
  };

  const rawCommands = captureRawCommands(session);
  normalizeSessionPayload(session);
  compactAmbientActions(session, { adapterPrefix: "codex", rawCommands });

  const parts = session.turns[0].parts;
  assert.equal(parts.length, 2);
  assert.equal(parts[0].content_card?.kind, "codex.command");
  assert.equal(parts[0].status, "failed");
  assert.equal(parts[0].exit_code, 1);
  assert.match(parts[1].text, /fatal: not a git repository/);
});

test("reasoning parts with command, file_path, or source_execution_id are not merged", () => {
  const reasoningCard = {
    schema_version: 1,
    kind: "codebuddy.reasoning",
    semantic_role: "reasoning",
    renderer: "reasoning",
  };
  const session = {
    turns: [{
      parts: [
        { role: "assistant", kind: "reasoning", text: "Base", content_card: reasoningCard, metadata_json: "{}" },
        { role: "assistant", kind: "reasoning", text: "With command", command: "echo hi", content_card: reasoningCard, metadata_json: "{}" },
        { role: "assistant", kind: "reasoning", text: "With file_path", file_path: "/tmp/a.rs", content_card: reasoningCard, metadata_json: "{}" },
        { role: "assistant", kind: "reasoning", text: "With exec id", source_execution_id: "exec-1", content_card: reasoningCard, metadata_json: "{}" },
      ],
    }],
  };

  compactAmbientActions(session, { adapterPrefix: "codebuddy" });

  assert.equal(session.turns[0].parts.length, 4);
});

test("normalizeSessionPayload extracts dollar, slash, and at-skill mentions with UTF-16 CJK boundaries", () => {
  const prompt = "请先看@skill:implement-spec，帮我跑@skill:implement-spec#286，再用 /tdd。最后😀用$to-spec写";
  const session = {
    turns: [{
      turn_index: 0,
      user_text: prompt,
      parts: [],
    }],
  };

  normalizeSessionPayload(session);
  const mentions = session.turns[0].skill_mentions;
  assert.deepEqual(
    mentions.map(({ slug, syntax_kind, raw_token, char_start, char_end, explicit_path }) => ({
      slug,
      syntax_kind,
      raw_token,
      slice: prompt.slice(char_start, char_end),
      char_start,
      char_end,
      explicit_path,
    })),
    [
      {
        slug: "implement-spec",
        syntax_kind: "at_skill",
        raw_token: "@skill:implement-spec",
        slice: "@skill:implement-spec",
        char_start: prompt.indexOf("@skill:implement-spec"),
        char_end: prompt.indexOf("@skill:implement-spec") + "@skill:implement-spec".length,
        explicit_path: null,
      },
      {
        slug: "implement-spec",
        syntax_kind: "at_skill",
        raw_token: "@skill:implement-spec",
        slice: "@skill:implement-spec",
        char_start: prompt.lastIndexOf("@skill:implement-spec"),
        char_end: prompt.lastIndexOf("@skill:implement-spec") + "@skill:implement-spec".length,
        explicit_path: null,
      },
      {
        slug: "tdd",
        syntax_kind: "slash",
        raw_token: "/tdd",
        slice: "/tdd",
        char_start: prompt.indexOf("/tdd"),
        char_end: prompt.indexOf("/tdd") + "/tdd".length,
        explicit_path: null,
      },
      {
        slug: "to-spec",
        syntax_kind: "dollar",
        raw_token: "$to-spec",
        slice: "$to-spec",
        char_start: prompt.indexOf("$to-spec"),
        char_end: prompt.indexOf("$to-spec") + "$to-spec".length,
        explicit_path: null,
      },
    ],
  );
});

test("normalizeSessionPayload excludes system turns, code blocks, URLs, paths, env vars, amounts, emails, and short noise", () => {
  const noisyPrompt = [
    "```bash",
    "echo $to-spec /tdd @skill:implement-spec",
    "```",
    "~~~md",
    "$other-skill /other",
    "~~~",
    "行内代码 `$inline-skill` 和 `/inline-slash` 以及 `@skill:inline-at`",
    "链接 https://example.com/tdd 和 file:///tmp/tdd 以及 [文档](https://foo.bar/$doc-skill)",
    "路径 /src/main.rs ./tdd ../tdd a/b /package.json /foo/bar",
    "变量 $PATH $HOME $ASSETIWEAVE_HOME 金额 $100 $12.50 年份 /2026",
    "邮箱 user@skill:foo 单字符 /a $x",
    "合法 /valid-skill",
  ].join("\n");
  const session = {
    turns: [
      { turn_index: 0, prompt_kind: "system", user_text: "系统触发 $to-spec /tdd @skill:implement-spec", parts: [] },
      { turn_index: 1, user_text: noisyPrompt, parts: [] },
      { turn_index: 2, user_text: "普通文本无技能", parts: [] },
    ],
  };

  normalizeSessionPayload(session);
  assert.equal(session.turns[0].skill_mentions, undefined);
  assert.deepEqual(
    session.turns[1].skill_mentions.map((m) => ({
      slug: m.slug,
      syntax_kind: m.syntax_kind,
      slice: noisyPrompt.slice(m.char_start, m.char_end),
    })),
    [{ slug: "valid-skill", syntax_kind: "slash", slice: "/valid-skill" }],
  );
  assert.equal(session.turns[2].skill_mentions, undefined);
});

test("normalizeSessionPayload keeps repeated mentions, merges codex hints, and stays idempotent", () => {
  const prompt = "先用 $to-spec 再用 $to-spec，顺便 /tdd";
  const linkPath = "/repo/skills/to-spec/SKILL.md";
  const xmlOnlyPath = "/repo/skills/xml-only/SKILL.md";
  const session = {
    turns: [{
      turn_index: 0,
      user_text: prompt,
      skill_mentions: [
        { slug: "to-spec", syntax_kind: "codex_link", raw_token: "$to-spec", char_start: null, char_end: null, explicit_path: linkPath },
        { slug: "to-spec", syntax_kind: "codex_xml", raw_token: null, char_start: null, char_end: null, explicit_path: linkPath },
        { slug: "xml-only", syntax_kind: "codex_xml", raw_token: null, char_start: null, char_end: null, explicit_path: xmlOnlyPath },
      ],
      parts: [],
    }],
  };

  normalizeSessionPayload(session);
  const firstPass = structuredClone(session.turns[0].skill_mentions);
  assert.deepEqual(firstPass, [
    {
      slug: "to-spec",
      syntax_kind: "codex_link",
      raw_token: "$to-spec",
      char_start: prompt.indexOf("$to-spec"),
      char_end: prompt.indexOf("$to-spec") + "$to-spec".length,
      explicit_path: linkPath,
    },
    {
      slug: "to-spec",
      syntax_kind: "dollar",
      raw_token: "$to-spec",
      char_start: prompt.lastIndexOf("$to-spec"),
      char_end: prompt.lastIndexOf("$to-spec") + "$to-spec".length,
      explicit_path: null,
    },
    {
      slug: "tdd",
      syntax_kind: "slash",
      raw_token: "/tdd",
      char_start: prompt.indexOf("/tdd"),
      char_end: prompt.indexOf("/tdd") + "/tdd".length,
      explicit_path: null,
    },
    {
      slug: "xml-only",
      syntax_kind: "codex_xml",
      raw_token: null,
      char_start: null,
      char_end: null,
      explicit_path: xmlOnlyPath,
    },
  ]);

  normalizeSessionPayload(session);
  assert.deepEqual(session.turns[0].skill_mentions, firstPass);
});

test("createPromptSkillExtractorRegistry supports custom pluggable strategies", () => {
  const customStrategy = {
    syntaxKind: "custom_hash",
    scan(maskedText) {
      const hits = [];
      for (const match of maskedText.matchAll(/!([a-z][a-z0-9-]+)/g)) {
        hits.push({
          slug: match[1].toLowerCase(),
          syntax_kind: "custom_hash",
          raw_token: match[0],
          char_start: match.index,
          char_end: match.index + match[0].length,
        });
      }
      return hits;
    },
  };
  const registry = createPromptSkillExtractorRegistry([customStrategy]);
  const turn = { user_text: "触发 !my-flow 完成检查" };
  const extracted = extractTurnSkillMentions(turn, { registry });
  assert.equal(extracted.length, 1);
  assert.deepEqual(extracted[0], {
    slug: "my-flow",
    syntax_kind: "custom_hash",
    raw_token: "!my-flow",
    char_start: 3,
    char_end: 11,
    explicit_path: null,
  });

  const session = { turns: [turn] };
  extractSessionSkillMentions(session, { registry });
  assert.deepEqual(session.turns[0].skill_mentions, extracted);
});

test("extractTurnSkillMentions ignores HTML/XML closing tags, nested inline backticks, and preserves unmatched codex_link and second distinct codex_xml", () => {
  // 1. HTML/XML closing tags must not be mistaken for slash skills.
  assert.deepEqual(
    extractTurnSkillMentions({
      user_text: "帮我看下 <div>内容</div> 和 </details> 以及 </skill> 和真实 /tdd",
    }).map((item) => [item.syntax_kind, item.raw_token]),
    [["slash", "/tdd"]],
  );

  // 2. CommonMark inline code spans wrapping longer backtick runs must stay synced.
  assert.deepEqual(
    extractTurnSkillMentions({
      user_text: "行内代码 `prefix ``$to-spec`` suffix` 和 `/tdd` 以及真实 $implement-spec",
    }).map((item) => [item.syntax_kind, item.raw_token]),
    [["dollar", "$implement-spec"]],
  );

  // 3. target_occurrence pins codex_link to the second $to-spec; idempotent on re-run.
  const dupPrompt = "先讨论 $to-spec，再执行 $to-spec";
  const linkTurn = {
    user_text: dupPrompt,
    skill_mentions: [
      {
        slug: "to-spec",
        syntax_kind: "codex_link",
        raw_token: "$to-spec",
        char_start: null,
        char_end: null,
        explicit_path: "/repo/skills/to-spec/SKILL.md",
        target_occurrence: 1,
      },
    ],
  };
  const firstLinkPass = structuredClone(extractTurnSkillMentions(linkTurn));
  assert.deepEqual(firstLinkPass, [
    {
      slug: "to-spec",
      syntax_kind: "dollar",
      raw_token: "$to-spec",
      char_start: dupPrompt.indexOf("$to-spec"),
      char_end: dupPrompt.indexOf("$to-spec") + "$to-spec".length,
      explicit_path: null,
    },
    {
      slug: "to-spec",
      syntax_kind: "codex_link",
      raw_token: "$to-spec",
      char_start: dupPrompt.lastIndexOf("$to-spec"),
      char_end: dupPrompt.lastIndexOf("$to-spec") + "$to-spec".length,
      explicit_path: "/repo/skills/to-spec/SKILL.md",
    },
  ]);
  assert.deepEqual(extractTurnSkillMentions(linkTurn), firstLinkPass);

  // 4. Unmatched codex_link (e.g. after T3 text rewrite) must be preserved with null offsets.
  const unmatchedTurn = {
    user_text: "帮我按刚说的流程处理",
    skill_mentions: [
      {
        slug: "to-spec",
        syntax_kind: "codex_link",
        raw_token: "$to-spec",
        char_start: null,
        char_end: null,
        explicit_path: "/repo/skills/to-spec/SKILL.md",
        target_occurrence: 0,
      },
    ],
  };
  assert.deepEqual(extractTurnSkillMentions(unmatchedTurn), [
    {
      slug: "to-spec",
      syntax_kind: "codex_link",
      raw_token: null,
      char_start: null,
      char_end: null,
      explicit_path: "/repo/skills/to-spec/SKILL.md",
    },
  ]);

  // 5. Two distinct codex_xml paths for the same slug must both survive and stay idempotent.
  const dualXmlTurn = {
    user_text: "用 $tdd 推进",
    skill_mentions: [
      {
        slug: "tdd",
        syntax_kind: "codex_xml",
        raw_token: null,
        char_start: null,
        char_end: null,
        explicit_path: "/project/.agents/skills/tdd/SKILL.md",
      },
      {
        slug: "tdd",
        syntax_kind: "codex_xml",
        raw_token: null,
        char_start: null,
        char_end: null,
        explicit_path: "/home/.agents/skills/tdd/SKILL.md",
      },
    ],
  };
  const firstDualPass = structuredClone(extractTurnSkillMentions(dualXmlTurn));
  assert.deepEqual(firstDualPass, [
    {
      slug: "tdd",
      syntax_kind: "dollar",
      raw_token: "$tdd",
      char_start: 2,
      char_end: 6,
      explicit_path: "/project/.agents/skills/tdd/SKILL.md",
    },
    {
      slug: "tdd",
      syntax_kind: "codex_xml",
      raw_token: null,
      char_start: null,
      char_end: null,
      explicit_path: "/home/.agents/skills/tdd/SKILL.md",
    },
  ]);
  assert.deepEqual(extractTurnSkillMentions(dualXmlTurn), firstDualPass);
});

test("reprojectStoredSession extracts skill_mentions for human turns and rescues legacy codex.skill cards without mutating prompt", () => {
  const stored = {
    id: "conversation-session-missing-1",
    adapter_id: "codex",
    workspace_path: "/repo",
    turns: [
      {
        id: "t-0",
        turn_index: 0,
        prompt: "先看下这个问题",
        response: "好的",
        parts: [
          {
            role: "system",
            kind: "metadata",
            text: "/other-pc/skills/my-skill/SKILL.md",
            content_card: { schema_version: 1, kind: "codex.skill", semantic_role: "skill", renderer: "path" },
            metadata_json: JSON.stringify({
              type: "skill",
              format: "path",
              skill_name: "my-skill",
              skill_path: "/other-pc/skills/my-skill/SKILL.md",
            }),
          },
          {
            role: "assistant",
            kind: "text",
            text: "好的",
          },
        ],
      },
      {
        id: "t-1",
        turn_index: 1,
        prompt: "用 $to-spec 写方案",
        response: "done",
        parts: [
          {
            role: "system",
            kind: "metadata",
            text: "/repo/skills/to-spec/SKILL.md",
            content_card: { schema_version: 1, kind: "codex.skill", semantic_role: "skill", renderer: "path" },
            metadata_json: JSON.stringify({
              type: "skill",
              format: "path",
              skill_name: "to-spec",
              skill_path: "/repo/skills/to-spec/SKILL.md",
            }),
          },
        ],
      },
      {
        id: "t-2",
        turn_index: 2,
        prompt_kind: "system",
        prompt: "$should-skip-system",
        response: "sys",
        parts: [],
      },
      {
        id: "t-3",
        turn_index: 3,
        turn_kind: "subagent",
        prompt: "$should-skip-subagent",
        response: "sub",
        parts: [],
      },
    ],
  };

  const reprojected = reprojectStoredSession(stored);

  // Turn 0: prompt & response untouched, legacy card removed & rescued as legacy_card.
  assert.equal(reprojected.turns[0].prompt, "先看下这个问题");
  assert.equal(reprojected.turns[0].response, "好的");
  assert.equal(
    reprojected.turns[0].parts.some((p) => p.content_card?.kind === "codex.skill"),
    false,
  );
  assert.deepEqual(reprojected.turns[0].skill_mentions, [
    {
      slug: "my-skill",
      syntax_kind: "legacy_card",
      raw_token: "$my-skill",
      char_start: null,
      char_end: null,
      explicit_path: "/other-pc/skills/my-skill/SKILL.md",
    },
  ]);

  // Turn 1: inline $to-spec merges explicit_path without duplicating legacy_card, legacy card stripped.
  assert.equal(reprojected.turns[1].prompt, "用 $to-spec 写方案");
  assert.equal(reprojected.turns[1].parts.length, 0);
  assert.deepEqual(reprojected.turns[1].skill_mentions, [
    {
      slug: "to-spec",
      syntax_kind: "dollar",
      raw_token: "$to-spec",
      char_start: 2,
      char_end: 10,
      explicit_path: "/repo/skills/to-spec/SKILL.md",
    },
  ]);

  // System and subagent turns are excluded.
  assert.equal(reprojected.turns[2].skill_mentions, undefined);
  assert.equal(reprojected.turns[3].skill_mentions, undefined);

  // Second pass is strictly idempotent: rescued legacy_card and inline explicit_path survive
  // even though legacy codex.skill parts were stripped on the first pass.
  const secondPass = reprojectStoredSession(structuredClone(reprojected));
  assert.deepEqual(secondPass.turns[0].skill_mentions, reprojected.turns[0].skill_mentions);
  assert.deepEqual(secondPass.turns[1].skill_mentions, reprojected.turns[1].skill_mentions);
  assert.equal(secondPass.turns[2].skill_mentions, undefined);
  assert.equal(secondPass.turns[3].skill_mentions, undefined);

  // Trim/case-insensitive system & subagent filtering matches in extractTurnSkillMentions directly.
  const trimmedSystem = { prompt_kind: " SYSTEM ", prompt: "use $to-spec", skill_mentions: [{ slug: "to-spec", syntax_kind: "legacy_card", raw_token: "$to-spec", explicit_path: "/x/SKILL.md" }] };
  assert.deepEqual(extractTurnSkillMentions(trimmedSystem), []);
  assert.equal(trimmedSystem.skill_mentions, undefined);

  const subagentTurn = { turn_kind: "Agent", prompt: "use $tdd", skill_mentions: [{ slug: "tdd", syntax_kind: "codex_xml", raw_token: null, explicit_path: "/x/SKILL.md" }] };
  assert.deepEqual(extractTurnSkillMentions(subagentTurn), []);
  assert.equal(subagentTurn.skill_mentions, undefined);
});

test("applyTextBudgets removes session-wide cap and enforces tiered per-part safety fuses", () => {
  const bigAnswer = "A".repeat(100 * 1024);
  const oversizedAnswer = "B".repeat(MAX_HIGH_VALUE_PART_CHARS + 512);
  const oversizedEnvelope = "E".repeat(MAX_ENVELOPE_PART_CHARS + 512);
  const oversizedProtocolFrame = "P".repeat(MAX_ENVELOPE_PART_CHARS + 256);
  const oversizedDiff = `diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1 +1 @@\n+${"d".repeat(MAX_HIGH_VALUE_PART_CHARS + 1024)}`;
  const oversizedSkill = "S".repeat(MAX_COMPACTED_TOOL_TEXT_CHARS + 20 * 1024);
  const noisyLog = [
    ...Array.from({ length: 1000 }, (_, i) => `info line ${i}: steady progress output ok`),
    "fatal: panic happened here",
    ...Array.from({ length: 1000 }, (_, i) => `tail line ${i}: steady progress output ok`),
  ].join("\n");

  const session = {
    turns: [
      ...Array.from({ length: 10 }, () => ({
        parts: [{
          role: "assistant",
          kind: "text",
          text: bigAnswer,
          content_card: { schema_version: 1, kind: "codex.answer", renderer: "markdown" },
          metadata_json: null,
        }],
      })),
      {
        parts: [
          {
            role: "assistant",
            kind: "text",
            text: oversizedAnswer,
            content_card: { schema_version: 1, kind: "codex.answer", renderer: "markdown" },
            metadata_json: null,
          },
          {
            role: "system",
            kind: "metadata",
            text: oversizedEnvelope,
            content_card: { schema_version: 1, kind: "prompt_envelope", semantic_role: "ambient", renderer: "accordion" },
            metadata_json: JSON.stringify({ type: "prompt_envelope" }),
          },
          {
            role: "system",
            kind: "metadata",
            text: oversizedProtocolFrame,
            content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "accordion" },
            metadata_json: JSON.stringify({ type: "protocol_frame", plane: "harness", tag: "cb_summary" }),
          },
          {
            role: "tool",
            kind: "metadata",
            text: oversizedSkill,
            content_card: { schema_version: 1, kind: "antigravity.skill-content", semantic_role: "skill-content", renderer: "markdown" },
            metadata_json: JSON.stringify({ type: "skill" }),
          },
          {
            role: "tool",
            kind: "tool",
            text: noisyLog,
            content_card: { schema_version: 1, kind: "codex.result", renderer: "terminal_output" },
            metadata_json: JSON.stringify({ type: "result" }),
          },
          {
            role: "tool",
            kind: "file_change",
            text: oversizedDiff,
            content_card: { schema_version: 1, kind: "codex.file-change", renderer: "diff" },
            metadata_json: null,
          },
        ],
      },
    ],
  };

  applyTextBudgets(session);

  // 10 x 100 KiB (> 1 MiB session total) answers stay intact.
  for (let i = 0; i < 10; i += 1) {
    const answerPart = session.turns[i].parts[0];
    assert.equal(answerPart.text.length, bigAnswer.length);
    assert.equal(answerPart.metadata_json, null);
  }

  const [, overflowTurnParts] = [null, session.turns[10].parts];
  const answerMeta = JSON.parse(overflowTurnParts[0].metadata_json);
  assert.equal(overflowTurnParts[0].text.length, MAX_HIGH_VALUE_PART_CHARS);
  assert.equal(answerMeta.truncated, true);
  assert.equal(answerMeta.original_chars, oversizedAnswer.length);
  assert.equal(answerMeta.display_budget_chars, MAX_HIGH_VALUE_PART_CHARS);

  assert.equal(overflowTurnParts[1].text.length, MAX_ENVELOPE_PART_CHARS);
  assert.equal(JSON.parse(overflowTurnParts[1].metadata_json).truncated, true);

  assert.equal(overflowTurnParts[2].text.length, MAX_ENVELOPE_PART_CHARS);
  assert.equal(JSON.parse(overflowTurnParts[2].metadata_json).truncated, true);

  // Skill body with role: "tool" must NOT be compacted.
  assert.equal(overflowTurnParts[3].text.length, oversizedSkill.length);

  // Noisy tool result gets compacted while retaining signal lines.
  const logMeta = JSON.parse(overflowTurnParts[4].metadata_json);
  assert.equal(logMeta.compacted_for_browsing, true);
  assert.ok(overflowTurnParts[4].text.length <= MAX_COMPACTED_TOOL_TEXT_CHARS);
  assert.match(overflowTurnParts[4].text, /fatal: panic happened here/);

  // Diff parts are never truncated.
  assert.equal(overflowTurnParts[5].text.length, oversizedDiff.length);
  assert.equal(overflowTurnParts[5].metadata_json, null);
});

test("inferOutcome preserves read/search errors from is_error metadata and line-1 FS/CLI errors", () => {
  const session = {
    turns: [{
      parts: [
        part({
          cardType: "command",
          command: "cat /missing-a",
          source_execution_id: "r-meta-err",
          metadata: { tool_name: "read_file", execution_kind: "read" },
        }),
        part({
          text: "could not read file",
          source_execution_id: "r-meta-err",
          metadata: { tool_name: "read_file", execution_kind: "read", is_error: true },
        }),
        part({
          cardType: "command",
          command: "cat /missing-b",
          source_execution_id: "r-cli-err",
          metadata: { tool_name: "read_file", execution_kind: "read" },
        }),
        part({
          text: "cat: /missing-b: No such file or directory",
          source_execution_id: "r-cli-err",
          metadata: { tool_name: "read_file", execution_kind: "read" },
        }),
        part({
          cardType: "command",
          command: "rg foo /missing-dir",
          source_execution_id: "s-enoent",
          metadata: { tool_name: "grep_search", execution_kind: "search" },
        }),
        part({
          text: "Error: ENOENT: no such file or directory, open '/missing-dir'",
          source_execution_id: "s-enoent",
          metadata: { tool_name: "grep_search", execution_kind: "search" },
        }),
      ],
    }],
  };

  normalizeSessionPayload(session);
  const results = session.turns[0].parts.filter((p) => p.content_card?.kind === "opencode.result");
  assert.equal(results.length, 3);
  for (const res of results) {
    assert.equal(res.status, "failed");
    assert.equal(res.exit_code, 1);
    assert.equal(JSON.parse(res.metadata_json).signal, "focus");
    assert.ok(res.text && res.text.length > 0);
  }
});

test("extractLocation only parses explicit line ranges and leaves filename/search digits untouched", () => {
  assert.deepEqual(extractLocation("cat 01-db-audit.mjs", "/repo", {}), {
    filePath: "/repo/01-db-audit.mjs",
    lineStart: null,
    lineEnd: null,
  });
  assert.deepEqual(extractLocation("head -n 50 src/foo.ts", "/repo", {}), {
    filePath: "/repo/src/foo.ts",
    lineStart: 1,
    lineEnd: 50,
  });
  assert.deepEqual(extractLocation('rg "404" app.log', "/repo", {}), {
    filePath: "/repo/app.log",
    lineStart: null,
    lineEnd: null,
  });
  assert.deepEqual(extractLocation("sed -n '10,25p' src/foo.ts", "/repo", {}), {
    filePath: "/repo/src/foo.ts",
    lineStart: 10,
    lineEnd: 25,
  });
  assert.deepEqual(extractLocation("tail -n +12 src/foo.ts", "/repo", {}), {
    filePath: "/repo/src/foo.ts",
    lineStart: 12,
    lineEnd: null,
  });
  assert.deepEqual(extractLocation("src/foo.ts#L10-20", "/repo", {}), {
    filePath: "/repo/src/foo.ts",
    lineStart: 10,
    lineEnd: 20,
  });
});

test("compactAmbientActions never merges large or multiline harness protocol frames into Read/Search batches", () => {
  const session = {
    turns: [{
      parts: [
        part({
          text: "Read /repo/a.ts",
          content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/repo/a.ts" },
        }),
        {
          role: "system",
          kind: "metadata",
          text: "line 1\nline 2\nline 3",
          content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "accordion" },
          metadata_json: JSON.stringify({ type: "protocol_frame", plane: "harness", tag: "cb_summary" }),
        },
        {
          role: "system",
          kind: "metadata",
          text: "x".repeat(300),
          content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata_json: JSON.stringify({ type: "protocol_frame", plane: "harness", tag: "custom-note" }),
        },
        part({
          text: "Read /repo/b.ts",
          content_card: { schema_version: 1, kind: "codebuddy.ambient", semantic_role: "ambient", renderer: "compact_action" },
          metadata: { type: "ambient", signal: "ambient", execution_kind: "read", tool_name: "read_file", file_path: "/repo/b.ts" },
        }),
      ],
    }],
  };

  compactAmbientActions(session, { adapterPrefix: "codebuddy" });
  assert.equal(session.turns[0].parts.length, 4);
  assert.equal(session.turns[0].parts[1].content_card.renderer, "accordion");
  assert.equal(session.turns[0].parts[1].text, "line 1\nline 2\nline 3");
  assert.equal(session.turns[0].parts[2].text.length, 300);
});
