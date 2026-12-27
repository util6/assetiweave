import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/antigravity/adapter.mjs");

test("Antigravity classifies a VIEW_FILE result for SKILL.md as skill content", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-skill-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const skillPath = "/Users/test/.gemini/config/skills/sample/SKILL.md";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-07-31T00:00:00Z",
        content: "<USER_REQUEST>Read the sample skill</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-07-31T00:00:01Z",
        content: "",
        tool_calls: [{
          name: "view_file",
          args: {
            toolSummary: "View sample skill",
            AbsolutePath: skillPath,
            IsSkillFile: true,
          },
        }],
      }),
      JSON.stringify({
        step_index: 2,
        source: "MODEL",
        type: "VIEW_FILE",
        status: "DONE",
        created_at: "2026-07-31T00:00:02Z",
        content: [
          "Created At: 2026-07-31T00:00:02Z",
          "Completed At: 2026-07-31T00:00:02Z",
          `File Path: \`file://${skillPath}\``,
          "Total Lines: 5",
          "The following code has been modified to include a line number before every line, in the format: <line_number>: <original_line>.",
          "1: ---",
          "2: name: sample-skill",
          "3: description: A sample skill.",
          "4: ---",
          "5: # Sample Skill",
          "The above content shows the entire, complete file contents of the requested file.",
        ].join("\n"),
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.deepEqual(
      session.turns[0].parts.map((part) => ({
        partKind: part.kind,
        kind: part.content_card?.kind,
        renderer: part.content_card?.renderer,
        text: part.text,
      })),
      [
        {
          partKind: "tool",
          kind: "antigravity.tool",
          renderer: "plain",
          text: "Tool: View sample skill\n\nAbsolutePath: /Users/test/.gemini/config/skills/sample/SKILL.md\nIsSkillFile: true",
        },
        {
          partKind: "metadata",
          kind: "antigravity.skill-content",
          renderer: "markdown",
          text: "---\nname: sample-skill\ndescription: A sample skill.\n---\n# Sample Skill",
        },
      ],
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps a non-SKILL.md VIEW_FILE result as a result card", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-file-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-07-31T00:00:00Z",
        content: "<USER_REQUEST>Read a text file</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "VIEW_FILE",
        status: "DONE",
        created_at: "2026-07-31T00:00:01Z",
        content: "File Path: `file:///tmp/README.md`\n1: hello",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns[0].parts[0].content_card.kind, "antigravity.result");
    assert.equal(session.turns[0].parts[0].content_card.renderer, "terminal_output");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity removes command runner headers and terminal control sequences", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-result-text-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-02T00:00:00Z",
        content: "<USER_REQUEST>Run a check</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "DONE",
        created_at: "2026-08-02T00:00:01Z",
        content: [
          "Created At: 2026-08-02T00:00:01Z",
          "Completed At: 2026-08-02T00:00:02Z",
          "",
          "The command completed successfully.",
          "Output:",
          JSON.stringify([
            { type: "input_text", text: "\u001b[32mcheck passed\u001b[0m" },
          ]),
        ].join("\n"),
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns[0].parts.length, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity omits successful command results with no useful payload", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-empty-command-result-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-02T00:00:00Z",
        content: "<USER_REQUEST>Run a silent check</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-02T00:00:01Z",
        content: "",
        tool_calls: [{
          name: "run_command",
          args: { CommandLine: "true" },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "DONE",
        created_at: "2026-08-02T00:00:02Z",
        content: [
          "Script completed",
          "Process exited with code 0",
          "Output:",
        ].join("\n"),
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.deepEqual(
      session.turns[0].parts.map((part) => part.content_card?.kind),
      ["antigravity.command"],
    );
    assert.equal(session.turns[0].parts[0].source_execution_id, "turn-0:run-command:1");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps a RUN_COMMAND execution boundary without persisted display projection", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-shell-projection-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const command = [
      "printf '%s\\n' '--- inspect ---'",
      "rg 'quoted && value' ./src | sed 's/;/|/'",
      "git status --short > /tmp/status.txt",
    ].join(" && ");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-03T00:00:00Z",
        content: "<USER_REQUEST>检查工作区</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-03T00:00:01Z",
        content: "",
        tool_calls: [{
          id: "antigravity-shell-projection",
          name: "run_command",
          args: { CommandLine: command },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "ERROR",
        created_at: "2026-08-03T00:00:02Z",
        content: "Error: failed",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 2);
    assert.deepEqual(parts.map((part) => part.source_execution_id), [
      "antigravity-shell-projection",
      "antigravity-shell-projection",
    ]);
    assert.equal(parts[0].command, command);
    assert.equal(parts[1].text, "Error: failed");
    assert.equal(JSON.parse(parts[0].metadata_json).shell_execution_projection, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity normalizes structured command output before applying text budgets", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-large-result-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const terminalOutput = `visible output line\n${"detail line\n".repeat(3_000)}`;
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-03T00:00:00Z",
        content: "<USER_REQUEST>Run a large check</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "DONE",
        created_at: "2026-08-03T00:00:01Z",
        content: [
          "Script completed",
          "Wall time 0.1 seconds",
          "Output:",
          JSON.stringify([
            { type: "input_text", text: terminalOutput },
          ]),
        ].join("\n"),
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns[0].parts.length, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reconstructs a concrete diff for a created file from the write tool call", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-created-file-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/project/created.py";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-04T00:00:00Z",
        content: "<USER_REQUEST>Create a script</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-08-04T00:00:01Z",
        tool_calls: [{
          name: "write_to_file",
          args: {
            CodeContent: "print(\"hello\")\n",
            Overwrite: true,
            TargetFile: targetFile,
            toolSummary: "Create a Python script",
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "CODE_ACTION",
        status: "DONE",
        created_at: "2026-08-04T00:00:02Z",
        content: `Created file file://${targetFile} with requested content.`,
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChange = session.turns[0].parts.find((part) => part.kind === "file_change");
    assert.ok(fileChange);
    assert.equal(fileChange.content_card.kind, "antigravity.file-change");
    assert.equal(fileChange.content_card.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/tmp\/project\/created\.py b\/tmp\/project\/created\.py/m);
    assert.match(fileChange.text, /--- \/dev\/null\n\+\+\+ b\/tmp\/project\/created\.py/);
    assert.match(fileChange.text, /@@ -0,0 \+1,1 @@\n\+print\("hello"\)/);
    assert.doesNotMatch(fileChange.text, /Created file file:\/\//);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reconstructs a concrete diff for a replaced file from the replace tool call", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-replaced-file-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/project/main.py";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-04T00:00:00Z",
        content: "<USER_REQUEST>Update the script</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-08-04T00:00:01Z",
        tool_calls: [{
          name: "replace_file_content",
          args: {
            TargetFile: targetFile,
            TargetContent: "old\n",
            ReplacementContent: "new\n",
            toolSummary: "Update the Python script",
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "CODE_ACTION",
        status: "DONE",
        created_at: "2026-08-04T00:00:02Z",
        content: `Updated file file://${targetFile} with requested content.`,
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChange = session.turns[0].parts.find((part) => part.kind === "file_change");
    assert.ok(fileChange);
    assert.match(fileChange.text, /^diff --git a\/tmp\/project\/main\.py b\/tmp\/project\/main\.py/m);
    assert.match(fileChange.text, /--- a\/tmp\/project\/main\.py\n\+\+\+ b\/tmp\/project\/main\.py/);
    assert.match(fileChange.text, /@@ -1,1 \+1,1 @@\n-old\n\+new/);
    assert.doesNotMatch(fileChange.text, /Updated file file:\/\//);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity treats a repeated write as an update instead of a new file", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-repeated-write-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/project/repeated.py";
    const steps = [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-04T00:00:00Z",
        content: "<USER_REQUEST>Create and refine the script</USER_REQUEST>",
      },
      {
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-08-04T00:00:01Z",
        tool_calls: [{
          name: "write_to_file",
          args: { CodeContent: "print(1)\n", Overwrite: true, TargetFile: targetFile },
        }],
      },
      {
        source: "MODEL",
        type: "CODE_ACTION",
        status: "DONE",
        created_at: "2026-08-04T00:00:02Z",
        content: `Created file file://${targetFile} with requested content.`,
      },
      {
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-08-04T00:00:03Z",
        tool_calls: [{
          name: "write_to_file",
          args: { CodeContent: "print(2)\n", Overwrite: true, TargetFile: targetFile },
        }],
      },
      {
        source: "MODEL",
        type: "CODE_ACTION",
        status: "DONE",
        created_at: "2026-08-04T00:00:04Z",
        content: `Updated file file://${targetFile} with requested content.`,
      },
    ];
    writeFileSync(transcriptPath, steps.map((step) => JSON.stringify(step)).join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChanges = session.turns[0].parts.filter((part) => part.kind === "file_change");
    assert.equal(fileChanges.length, 2);
    assert.match(fileChanges[0].text, /new file mode 100644/);
    assert.match(fileChanges[1].text, /--- a\/tmp\/project\/repeated\.py\n\+\+\+ b\/tmp\/project\/repeated\.py/);
    assert.match(fileChanges[1].text, /-print\(1\)\n\+print\(2\)/);
    assert.doesNotMatch(fileChanges[1].text, /new file mode 100644/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});


test("Antigravity automatically discovers sibling IDE and CLI brain directories", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-multibrain-"));
  try {
    const ideDir = path.join(fixtureRoot, "antigravity-ide", "brain", "11111111-1111-1111-1111-111111111111", ".system_generated", "logs");
    const cliDir = path.join(fixtureRoot, "antigravity-cli", "brain", "22222222-2222-2222-2222-222222222222", ".system_generated", "logs");
    mkdirSync(ideDir, { recursive: true });
    mkdirSync(cliDir, { recursive: true });

    writeFileSync(path.join(ideDir, "transcript_full.jsonl"), [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-05T00:00:00Z",
        content: "<USER_REQUEST>IDE session request</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-05T00:00:01Z",
        content: "IDE response",
      }),
    ].join("\n"));

    writeFileSync(path.join(cliDir, "transcript_full.jsonl"), [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-05T00:00:00Z",
        content: "<USER_REQUEST>CLI session request</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-05T00:00:01Z",
        content: "CLI response",
      }),
    ].join("\n"));

    // Pointing to antigravity-ide/brain should discover both ide and cli sessions via list_sessions
    const ideBrainPath = path.join(fixtureRoot, "antigravity-ide", "brain");
    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: ideBrainPath }, params: {} }),
    });
    assert.equal(listResult.status, 0, listResult.stderr);
    const descriptorItems = listResult.stdout
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((message) => message.type === "item" && message.item.kind === "session_descriptor");
    assert.equal(descriptorItems.length, 2);

    const sessions = descriptorItems.flatMap((descItem) => {
      const desc = descItem.item;
      const readResult = spawnSync(process.execPath, [adapterPath], {
        encoding: "utf8",
        input: JSON.stringify({
          method: "read_session",
          source: { location: ideBrainPath },
          params: { session_id: desc.external_id, source_locator: desc.source_locator },
        }),
      });
      assert.equal(readResult.status, 0, readResult.stderr);
      return readResult.stdout
        .trim()
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line))
        .filter((message) => message.type === "item" && message.item.kind === "session")
        .map((message) => message.item.session);
    });
    assert.equal(sessions.length, 2);
    const titles = sessions.map((s) => s.title).sort();
    assert.deepEqual(titles, ["CLI session request", "IDE session request"]);

    // Untargeted read_session on a multi-session brain directory should no longer trigger a full scan
    const untargetedResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: ideBrainPath }, params: {} }),
    });
    assert.equal(untargetedResult.status, 0, untargetedResult.stderr);
    const untargetedItems = untargetedResult.stdout
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((message) => message.type === "item");
    assert.equal(untargetedItems.length, 0);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});


test("Antigravity parses SQLite conversation database (.db) from Antigravity ACP", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-acp-db-"));
  try {
    const dbPath = path.join(fixtureRoot, "33333333-3333-3333-3333-333333333333.db");
    const metaPath = path.join(fixtureRoot, "33333333-3333-3333-3333-333333333333.meta");
    writeFileSync(metaPath, JSON.stringify({ cwd: "/Users/test/projects/acp-demo", mode_id: "yolo" }));

    // User payload: "Hello from ACP!"
    const userHex = "9a0111120f48656c6c6f2066726f6d2041435021";
    // Assistant payload: "Response from ACP assistant"
    const asstHex = "a2011d0a1b526573706f6e73652066726f6d2041435020617373697374616e74";

    spawnSync("sqlite3", [
      dbPath,
      `CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);
       INSERT INTO steps VALUES (0, 14, X'${userHex}');
       INSERT INTO steps VALUES (1, 15, X'${asstHex}');`,
    ]);

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_session", source: { location: dbPath }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    const items = messages.filter((m) => m.type === "item");
    assert.equal(items.length, 1);
    const session = items[0].item.session;
    assert.equal(session.external_id, "33333333-3333-3333-3333-333333333333");
    assert.equal(session.title, "Hello from ACP!");
    assert.equal(session.project_path, "/Users/test/projects/acp-demo");
    assert.equal(session.turns.length, 1);
    assert.equal(session.turns[0].user_text, "Hello from ACP!");
    assert.equal(session.turns[0].parts[0].text, "Response from ACP assistant");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity automatically discovers sibling ACP SQLite conversation databases alongside IDE and CLI", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-all-envs-"));
  try {
    const ideDir = path.join(fixtureRoot, "antigravity-ide", "brain", "11111111-1111-1111-1111-111111111111", ".system_generated", "logs");
    const cliDir = path.join(fixtureRoot, "antigravity-cli", "brain", "22222222-2222-2222-2222-222222222222", ".system_generated", "logs");
    const acpConvDir = path.join(fixtureRoot, "antigravity-acp", "conversations");
    mkdirSync(ideDir, { recursive: true });
    mkdirSync(cliDir, { recursive: true });
    mkdirSync(acpConvDir, { recursive: true });

    writeFileSync(path.join(ideDir, "transcript_full.jsonl"), [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-05T00:00:00Z",
        content: "<USER_REQUEST>IDE session request</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-05T00:00:01Z",
        content: "IDE response",
      }),
    ].join("\n"));

    writeFileSync(path.join(cliDir, "transcript_full.jsonl"), [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-08-05T00:00:00Z",
        content: "<USER_REQUEST>CLI session request</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-08-05T00:00:01Z",
        content: "CLI response",
      }),
    ].join("\n"));

    const acpDbPath = path.join(acpConvDir, "33333333-3333-3333-3333-333333333333.db");
    const userHex = "9a0111120f48656c6c6f2066726f6d2041435021";
    const asstHex = "a2011d0a1b526573706f6e73652066726f6d2041435020617373697374616e74";
    spawnSync("sqlite3", [
      acpDbPath,
      `CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);
       INSERT INTO steps VALUES (0, 14, X'${userHex}');
       INSERT INTO steps VALUES (1, 15, X'${asstHex}');`,
    ]);

    // Pointing to antigravity-ide/brain: list_sessions discovers IDE & CLI while skipping internal ACP,
    // and targeted read_session by session_id resolves all 3 environments (IDE, CLI, ACP) across candidate roots
    const ideBrainPath = path.join(fixtureRoot, "antigravity-ide", "brain");
    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: ideBrainPath }, params: {} }),
    });
    assert.equal(listResult.status, 0, listResult.stderr);
    const listIds = listResult.stdout
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((message) => message.type === "item" && message.item.kind === "session_descriptor")
      .map((message) => message.item.external_id)
      .sort();
    assert.deepEqual(listIds, [
      "11111111-1111-1111-1111-111111111111",
      "22222222-2222-2222-2222-222222222222",
    ]);

    const expectedIds = [
      "11111111-1111-1111-1111-111111111111",
      "22222222-2222-2222-2222-222222222222",
      "33333333-3333-3333-3333-333333333333",
    ];
    const resolvedIds = expectedIds
      .flatMap((id) => {
        const result = spawnSync(process.execPath, [adapterPath], {
          encoding: "utf8",
          input: JSON.stringify({
            method: "read_session",
            source: { location: ideBrainPath },
            params: { session_id: id },
          }),
        });
        assert.equal(result.status, 0, result.stderr);
        return result.stdout
          .trim()
          .split("\n")
          .filter(Boolean)
          .map((line) => JSON.parse(line))
          .filter((message) => message.type === "item" && message.item.kind === "session")
          .map((message) => message.item.session.external_id);
      })
      .sort();
    assert.deepEqual(resolvedIds, expectedIds);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity list_sessions filters zero-step ghost sessions from conversation_summaries.db and empty conversation dbs", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-ghost-filter-"));
  try {
    const cliRoot = path.join(fixtureRoot, "antigravity-cli");
    const convDir = path.join(cliRoot, "conversations");
    mkdirSync(convDir, { recursive: true });

    const validId = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const ghostZeroStepsId = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    const ghostStaleCountId = "cccccccc-cccc-cccc-cccc-cccccccccccc";
    const ghostMissingLocatorId = "dddddddd-dddd-dddd-dddd-dddddddddddd";
    const ghostUnindexedDbId = "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee";

    const validLogsDir = path.join(cliRoot, "brain", validId, ".system_generated", "logs");
    mkdirSync(validLogsDir, { recursive: true });
    writeFileSync(
      path.join(validLogsDir, "transcript.jsonl"),
      [
        JSON.stringify({
          source: "USER_EXPLICIT",
          type: "USER_INPUT",
          created_at: "2026-10-03T16:00:00Z",
          content: "<USER_REQUEST>Valid session</USER_REQUEST>",
        }),
        JSON.stringify({
          source: "MODEL",
          type: "PLANNER_RESPONSE",
          created_at: "2026-10-03T16:00:01Z",
          content: "Done.",
        }),
      ].join("\n") + "\n",
    );

    for (const id of [ghostZeroStepsId, ghostStaleCountId, ghostUnindexedDbId]) {
      spawnSync("sqlite3", [
        path.join(convDir, `${id}.db`),
        "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);",
      ]);
    }

    const sumDbPath = path.join(cliRoot, "conversation_summaries.db");
    spawnSync("sqlite3", [
      sumDbPath,
      [
        "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT, last_modified_time INTEGER, step_count INTEGER);",
        `INSERT INTO conversation_summaries VALUES ('${validId}', 'Valid CLI session', 1760000000000, 2);`,
        `INSERT INTO conversation_summaries VALUES ('${ghostZeroStepsId}', '', 1760000000000, 0);`,
        `INSERT INTO conversation_summaries VALUES ('${ghostStaleCountId}', '', 1760000000000, 2);`,
        `INSERT INTO conversation_summaries VALUES ('${ghostMissingLocatorId}', 'Dangling summary', 1760000000000, 1);`,
      ].join(" "),
    ]);

    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "list_sessions", source: { location: cliRoot }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    const descriptors = messages.filter((m) => m.type === "item" && m.item.kind === "session_descriptor");
    assert.deepEqual(descriptors.map((d) => d.item.external_id), [validId]);
  } finally {
    rmSync(fixtureRoot, { recursive: true, force: true });
  }
});

test("Antigravity read_session emits session_skipped instead of scanning unrelated sessions when target is empty or missing", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-no-fallback-"));
  try {
    const ideBrainPath = path.join(fixtureRoot, "antigravity-ide", "brain");
    const unrelatedId = "12121212-1212-1212-1212-121212121212";
    const unrelatedLogsDir = path.join(ideBrainPath, unrelatedId, ".system_generated", "logs");
    mkdirSync(unrelatedLogsDir, { recursive: true });
    writeFileSync(
      path.join(unrelatedLogsDir, "transcript.jsonl"),
      [
        JSON.stringify({
          source: "USER_EXPLICIT",
          type: "USER_INPUT",
          created_at: "2026-10-03T16:00:00Z",
          content: "<USER_REQUEST>Unrelated populated session</USER_REQUEST>",
        }),
        JSON.stringify({
          source: "MODEL",
          type: "PLANNER_RESPONSE",
          created_at: "2026-10-03T16:00:01Z",
          content: "Should never be returned when reading another session.",
        }),
      ].join("\n") + "\n",
    );

    const cliConvDir = path.join(fixtureRoot, "antigravity-cli", "conversations");
    mkdirSync(cliConvDir, { recursive: true });
    const emptyId = "34343434-3434-3434-3434-343434343434";
    const emptyDbPath = path.join(cliConvDir, `${emptyId}.db`);
    spawnSync("sqlite3", [
      emptyDbPath,
      "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);",
    ]);

    const emptyResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        method: "read_session",
        source: { location: ideBrainPath },
        params: { session_id: emptyId, source_locator: emptyDbPath },
      }),
    });
    assert.equal(emptyResult.status, 0, emptyResult.stderr);
    const emptyMessages = emptyResult.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    const emptySessions = emptyMessages.filter((m) => m.type === "item" && m.item.kind === "session");
    assert.equal(emptySessions.length, 0);
    const skippedItems = emptyMessages.filter((m) => m.type === "item" && m.item.kind === "session_skipped");
    assert.equal(skippedItems.length, 1);
    assert.equal(skippedItems[0].item.external_id, emptyId);
    assert.equal(skippedItems[0].item.reason, "no_valid_steps");
    const emptyComplete = emptyMessages.find((m) => m.type === "complete");
    assert.equal(emptyComplete.item.session_count, 0);

    const missingId = "56565656-5656-5656-5656-565656565656";
    const missingResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        method: "read_session",
        source: { location: ideBrainPath },
        params: { session_id: missingId },
      }),
    });
    assert.equal(missingResult.status, 0, missingResult.stderr);
    const missingMessages = missingResult.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    assert.equal(missingMessages.filter((m) => m.type === "item" && m.item.kind === "session").length, 0);
    const missingSkipped = missingMessages.filter((m) => m.type === "item" && m.item.kind === "session_skipped");
    assert.equal(missingSkipped.length, 1);
    assert.equal(missingSkipped[0].item.external_id, missingId);
    assert.equal(missingSkipped[0].item.reason, "not_found");
  } finally {
    rmSync(fixtureRoot, { recursive: true, force: true });
  }
});

test("Antigravity correctly extracts exit code and status from real GENERIC run_command output", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-generic-cmd-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-10-03T16:00:00Z",
        content: "<USER_REQUEST>Run failing command</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-10-03T16:00:01Z",
        tool_calls: [{
          name: "run_command",
          args: { CommandLine: "cargo test --bad-arg", Cwd: "/app" },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-03T16:00:02Z",
        content: [
          "Created At: 2026-10-03T16:00:01Z",
          "Completed At: 2026-10-03T16:00:02Z",
          "",
          "The command exited with code 1.",
          "Output:",
          "error: unrecognized option '--bad-arg'",
        ].join("\n"),
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns[0].parts.length, 2);
    const cmdPart = session.turns[0].parts[0];
    const resPart = session.turns[0].parts[1];

    assert.equal(cmdPart.content_card?.kind, "antigravity.command");
    assert.equal(resPart.content_card?.kind, "antigravity.result");
    assert.equal(resPart.content_card?.renderer, "terminal_output");
    assert.equal(resPart.exit_code, 1);
    assert.equal(resPart.status, "failed");
    assert.equal(resPart.source_execution_id, cmdPart.source_execution_id);
    assert.match(resPart.text, /unrecognized option/);
    assert.doesNotMatch(resPart.text, /Created At:/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reconstructs concrete diff from real GENERIC replace_file_content output", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-generic-replace-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/app/src/lib.rs";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-10-03T16:10:00Z",
        content: "<USER_REQUEST>Fix a bug</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        created_at: "2026-10-03T16:10:01Z",
        tool_calls: [{
          name: "replace_file_content",
          args: {
            TargetFile: targetFile,
            TargetContent: "let x = 1;\n",
            ReplacementContent: "let x = 2;\n",
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-03T16:10:02Z",
        content: `Successfully replaced content in ${targetFile}`,
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChange = session.turns[0].parts.find((part) => part.kind === "file_change");
    assert.ok(fileChange);
    assert.equal(fileChange.content_card?.kind, "antigravity.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/app\/src\/lib\.rs b\/app\/src\/lib\.rs/m);
    assert.match(fileChange.text, /-let x = 1;/);
    assert.match(fileChange.text, /\+let x = 2;/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity maintains unique execution ids across multiple tool calls in a turn so success is not overwritten by failure", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "ag-turn-multicall-"));
  try {
    const transcriptPath = path.join(fixtureRoot, ".system_generated", "logs", "transcript.jsonl");
    mkdirSync(path.dirname(transcriptPath), { recursive: true });
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-03T16:00:00Z",
        content: "<USER_REQUEST>run checks</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-03T16:00:01Z",
        tool_calls: [{ name: "run_command", args: { CommandLine: "cargo check", Cwd: "/app" } }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-03T16:00:02Z",
        content: "The command exited with code 0.\nOutput:\non branch main\n",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-03T16:00:03Z",
        tool_calls: [{ name: "run_command", args: { CommandLine: "pnpm test", Cwd: "/app" } }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-03T16:00:04Z",
        content: "The command exited with code 1.\nOutput:\n1 test failed\n",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const commands = session.turns[0].parts.filter((part) => part.kind === "command");
    assert.equal(commands.length, 2);
    assert.notEqual(commands[0].source_execution_id, commands[1].source_execution_id);
    assert.equal(commands[0].exit_code, 0);
    assert.notEqual(commands[0].status, "failed");
    assert.equal(commands[1].exit_code, 1);
    assert.equal(commands[1].status, "failed");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reconstructs concrete diff for modern edit_file tool call and extracts starting line", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-ag-edit-file-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/repo/backend/cli/tests/cli_tests.rs";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-10-21T01:00:00Z",
        content: "<USER_REQUEST>Update cli tests</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-21T01:00:01Z",
        tool_calls: [{
          name: "edit_file",
          args: {
            Path: targetFile,
            Target: "assert_eq!(old, 1);\nassert_eq!(count, 0);\n",
            Replacement: "assert_eq!(new, 2);\n",
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-21T01:00:02Z",
        content: `Made 1 replacement in ${targetFile} starting at line 301 (+1/-2 lines).`,
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChange = session.turns[0].parts.find((part) => part.kind === "file_change");
    assert.ok(fileChange, "fileChange part should exist");
    assert.equal(fileChange.content_card?.kind, "antigravity.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /^diff --git a\/tmp\/repo\/backend\/cli\/tests\/cli_tests\.rs b\/tmp\/repo\/backend\/cli\/tests\/cli_tests\.rs/m);
    assert.match(fileChange.text, /@@ -301,2 \+301,1 @@/);
    assert.match(fileChange.text, /-assert_eq!\(old, 1\);/);
    assert.match(fileChange.text, /\+assert_eq!\(new, 2\);/);
    assert.doesNotMatch(fileChange.text, /Made 1 replacement/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reconstructs concrete diff for modern write_file tool call", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-ag-write-file-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/repo/backend/new_feature.rs";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-10-21T01:05:00Z",
        content: "<USER_REQUEST>Create new feature</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-21T01:05:01Z",
        tool_calls: [{
          name: "write_file",
          args: {
            Path: targetFile,
            Content: "pub fn test_hello() {}\n",
            Overwrite: true,
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-21T01:05:02Z",
        content: `Created file file://${targetFile} with requested content.`,
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const fileChange = session.turns[0].parts.find((part) => part.kind === "file_change");
    assert.ok(fileChange, "fileChange part should exist");
    assert.equal(fileChange.content_card?.kind, "antigravity.file-change");
    assert.equal(fileChange.content_card?.renderer, "diff");
    assert.match(fileChange.text, /new file mode 100644/);
    assert.match(fileChange.text, /\+pub fn test_hello\(\) \{\}/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity reliably infers project path from modern Path parameter and resolves git root", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-ag-path-infer-"));
  try {
    // Create simulated git repo structure
    const gitDir = path.join(fixtureRoot, ".git");
    const subDir = path.join(fixtureRoot, "backend", "cli");
    mkdirSync(gitDir, { recursive: true });
    mkdirSync(subDir, { recursive: true });

    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = path.join(subDir, "main.rs");
    writeFileSync(targetFile, "// hello");

    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-10-21T01:10:00Z",
        content: "<USER_REQUEST>Read and run tests</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-21T01:10:01Z",
        tool_calls: [
          {
            name: "read_file",
            args: {
              Path: targetFile,
            },
          },
          {
            name: "run_command",
            args: {
              CommandLine: "cargo test",
              WaitMsBeforeAsync: "5000",
              toolSummary: "Run tests",
            },
          },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "VIEW_FILE",
        status: "DONE",
        created_at: "2026-10-21T01:10:02Z",
        content: `File Path: \`file://${targetFile}\`\n1: // hello`,
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "DONE",
        created_at: "2026-10-21T01:10:03Z",
        content: "Process exited with code 0\nOutput:\ntest ok",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    // Git root should be resolved to fixtureRoot instead of subDir
    assert.equal(session.project_path, fixtureRoot);
    const cmdPart = session.turns[0].parts.find((part) => part.kind === "command");
    assert.ok(cmdPart);
    assert.equal(cmdPart.cwd, fixtureRoot);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps a single parent turn and records an anchor instead of a subagent pseudo-turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Audit dependencies and verify build</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "I will dispatch a specialist subagent to audit dependencies.",
        tool_calls: [{
          name: "invoke_subagent",
          args: {
            Subagents: [{
              Role: "auditor",
              Prompt: "Audit npm packages for security vulnerabilities",
              Model: "gemini-2.5-pro",
            }],
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "Checking packages with npm audit...",
        tool_calls: [{
          name: "run_command",
          args: {
            CommandLine: "npm audit --json",
            toolSummary: "Audit packages",
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "RUN_COMMAND",
        status: "DONE",
        created_at: "2026-10-22T10:00:03Z",
        content: "Process exited with code 0\nOutput:\n{\"vulnerabilities\": {}}",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:05Z",
        content: "Subagent completed successfully. All dependencies are secure and build verified.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1, "一次人类提问派发子代理后必须仍然只有 1 个 Turn");

    const turn = session.turns[0];
    assert.equal(turn.turn_index, 0);
    assert.equal(turn.user_text, "Audit dependencies and verify build");
    assert.equal(turn.turn_kind, undefined);
    assert.equal(turn.parent_turn_id, undefined);

    const anchor = turn.parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "派发 invoke_subagent 必须留下委派锚点");
    assert.equal(anchor.role, "assistant");
    assert.match(anchor.text, /^\[委派任务\] /);
    const metadata = JSON.parse(anchor.metadata_json);
    assert.equal(metadata.agent_role, "auditor");
    assert.ok(metadata.child_external_id, "锚点必须记录子会话标识");
    assert.ok(metadata.spawn_anchor);
    assert.equal(metadata.status, "completed");
    assert.equal(anchor.content_card, undefined);
    assert.equal(metadata.content_card, undefined);

    // 子代理返回后的工具调用与最终回答必须留在同一个父轮次里
    assert.ok(
      turn.parts.some((part) => part.kind === "command" && part.command.includes("npm audit")),
      "主代理后续命令必须留在父轮次",
    );
    assert.match(turn.parts.at(-1).text, /All dependencies are secure/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps subagent sessions in list_sessions descriptors", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-listsub-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const parentId = "11111111-1111-1111-1111-111111111111";
    const subagentId = "22222222-2222-2222-2222-222222222222";

    // 父会话：派发一个登记在注册表里的子代理
    writeConversation(brainDir, parentId, {
      steps: [
        userStep(0, "Main task"),
        ...dispatchSteps(1, [{ Role: "Delegated Worker", TypeName: "teamwork_preview_worker", Prompt: "Do the subtask" }], [subagentId]),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "Main response" }),
      ],
      subagents: [{ conversationId: subagentId, role: "Delegated Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 2 }],
    });

    // 子代理目录自身带 meta.json 的 is_subagent 标记
    writeConversation(brainDir, subagentId, {
      steps: [
        userStep(0, "Subagent delegated task"),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "Subagent response" }),
      ],
    });
    writeFileSync(path.join(brainDir, subagentId, "meta.json"), JSON.stringify({
      is_subagent: true,
      parent_session_id: parentId,
      cwd: "/some/project",
    }));

    const listResult = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({
        method: "list_sessions",
        source: { location: fixtureRoot },
        params: {},
      }),
    });
    assert.equal(listResult.status, 0);
    const items = listResult.stdout
      .trim()
      .split("\n")
      .map((l) => JSON.parse(l))
      .filter((m) => m.type === "item")
      .map((m) => m.item.external_id)
      .sort();
    assert.deepEqual(
      items,
      [parentId, subagentId].sort(),
      "子代理会话描述符必须保留，顶层隐藏由后端 user_visible 负责",
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity preserves anchor user turn when assistant dispatches subagent with zero preceding text", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-zerotext-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Fix login bug immediately</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "",
        tool_calls: [{
          name: "invoke_subagent",
          args: { role: "debugger", prompt: "Investigate login crash" },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "Fixed null pointer in auth handler",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1, "派发子代理不得产生额外轮次");
    assert.equal(session.turns[0].turn_index, 0);
    assert.equal(session.turns[0].user_text, "Fix login bug immediately");
    assert.equal(session.turns[0].turn_kind, undefined);

    const anchor = session.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "零前置文本也必须留下委派锚点");
    const metadata = JSON.parse(anchor.metadata_json);
    assert.equal(metadata.agent_role, "debugger");
    assert.match(anchor.text, /^\[委派任务\] /);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity falls back to valid string when subagent prompt is whitespace-only", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-ws-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Execute delegation</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "",
        tool_calls: [{
          name: "invoke_subagent",
          args: { role: "worker", prompt: "   \t\n  " },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "Done",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1, "空白 prompt 不得改变轮次数量");
    const anchor = session.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor);
    const metadata = JSON.parse(anchor.metadata_json);
    assert.equal(metadata.agent_role, "worker");
    assert.ok(String(metadata.title ?? "").trim().length > 0, "空白 prompt 必须回退到可读标题");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity handles parallel subagents dispatching multiple distinct subagent turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-parallel-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Run parallel audits</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "Spawning parallel workers",
        tool_calls: [{
          name: "invoke_subagent",
          args: {
            Subagents: [
              { Role: "linter", Prompt: "Lint source files" },
              { Role: "tester", Prompt: "Run test suite" },
            ],
          },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "All parallel tasks completed",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1, "并行派发仍属于同一个父轮次");
    assert.equal(session.turns[0].user_text, "Run parallel audits");

    const anchors = session.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(anchors.length, 2);
    const roles = anchors.map((part) => JSON.parse(part.metadata_json).agent_role);
    assert.deepEqual(roles, ["linter", "tester"]);
    assert.equal(new Set(anchors.map((part) => JSON.parse(part.metadata_json).child_external_id)).size, 2);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity does not emit subagent JSON cards when several dispatch calls share one response", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-nocard-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Run two audits</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "Spawning two independent workers",
        tool_calls: [
          {
            name: "invoke_subagent",
            args: { Subagents: [{ Role: "linter", Prompt: "Lint source files" }] },
          },
          {
            name: "invoke_subagent",
            args: { Subagents: [{ Role: "tester", Prompt: "Run test suite" }] },
          },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "Both tasks completed",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);

    assert.equal(session.turns.length, 1, "同一条响应里的多次派发仍只有一个父轮次");
    const anchors = session.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(anchors.length, 2, "每次派发都必须有独立锚点");
    assert.deepEqual(
      anchors.map((part) => JSON.parse(part.metadata_json).agent_role),
      ["linter", "tester"],
    );

    const cardParts = anchors.filter(
      (part) => part.content_card || JSON.parse(part.metadata_json ?? "{}").content_card,
    );
    assert.deepEqual(cardParts, [], "子代理锚点不得携带 content_card（其他普通零件仍可有自己的卡片）");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity multi-turn session keeps subsequent question as standard user turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-multiturn-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript.jsonl");
    writeFileSync(transcriptPath, [
      // Question 1
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:00:00Z",
        content: "<USER_REQUEST>Question 1: Fix bug</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:01Z",
        content: "",
        tool_calls: [{
          name: "invoke_subagent",
          args: { role: "worker", prompt: "Fix bug subtask" },
        }],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-10-22T10:00:02Z",
        content: "Subtask finished",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:00:03Z",
        content: "Question 1 resolved.",
      }),
      // Question 2
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        status: "DONE",
        created_at: "2026-10-22T10:05:00Z",
        content: "<USER_REQUEST>Question 2: What is the weather in Tokyo?</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-10-22T10:05:01Z",
        content: "The weather in Tokyo is sunny.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 2, "两次真实提问必须是两个物理轮次");
    const q2Turn = session.turns[1];
    assert.equal(q2Turn.turn_index, 1, "子代理派发不得让后续人类提问的轮次号偏移");
    assert.equal(q2Turn.user_text, "Question 2: What is the weather in Tokyo?");
    assert.equal(q2Turn.turn_kind, undefined, "Question 2 不得被标记为伪轮次");
    assert.equal(q2Turn.parent_turn_id, undefined);
    assert.ok(
      session.turns[0].parts.some((part) => part.kind === "subagent"),
      "Question 1 的派发锚点必须留在 Question 1 的轮次里",
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});


test("Antigravity inlines every registered subagent as its own turn with a resolved parent and deep content", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-tree-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "a0000000-0000-4000-8000-000000000001";
    const orchestratorId = "a0000000-0000-4000-8000-000000000002";
    const projectId = "a0000000-0000-4000-8000-000000000003";
    const leafIds = Array.from({ length: 16 }, (_, index) => `b0000000-0000-4000-8000-${String(index + 1).padStart(12, "0")}`);

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Orchestrate the multi-agent review"),
        ...dispatchSteps(1, [
          { Role: "Teamwork Orchestrator", TypeName: "teamwork_preview", Prompt: "Coordinate the multi-agent review", Model: "inherit" },
        ], [orchestratorId]),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "Orchestrator dispatched." }),
      ],
      subagents: [{ conversationId: orchestratorId, role: "Teamwork Orchestrator", typeName: "teamwork_preview", spawnStepIndex: 2 }],
    });

    writeConversation(brainDir, orchestratorId, {
      steps: [
        step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "<SYSTEM_MESSAGE>You are the teamwork orchestrator.</SYSTEM_MESSAGE>" }),
        ...dispatchSteps(1, [
          { Role: "Project Orchestrator", TypeName: "teamwork_preview_orchestrator", Prompt: "Plan the review work" },
        ], [projectId]),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "Project orchestrator spawned." }),
      ],
      subagents: [{ conversationId: projectId, role: "Project Orchestrator", typeName: "teamwork_preview_orchestrator", spawnStepIndex: 2 }],
    });

    const leafRoles = leafIds.map((_, index) => `Rust Core Reviewer ${index + 1}`);
    const projectSteps = [];
    const projectSubagents = [];
    for (let batch = 0; batch < 4; batch += 1) {
      const startIndex = 1 + batch * 2;
      const batchRoles = leafRoles.slice(batch * 4, batch * 4 + 4);
      const batchIds = leafIds.slice(batch * 4, batch * 4 + 4);
      projectSteps.push(
        ...dispatchSteps(
          startIndex,
          batchRoles.map((role) => ({ Role: role, TypeName: "teamwork_preview_reviewer", Prompt: `Review module for ${role}` })),
          batchIds,
        ),
      );
      batchIds.forEach((conversationId, index) => {
        projectSubagents.push({
          conversationId,
          role: batchRoles[index],
          typeName: "teamwork_preview_reviewer",
          spawnStepIndex: startIndex + 1,
        });
      });
    }
    projectSteps.push(step(9, "MODEL", "PLANNER_RESPONSE", { content: "All reviewers are running." }));

    writeConversation(brainDir, projectId, { steps: projectSteps, subagents: projectSubagents });

    leafIds.forEach((conversationId, index) => {
      writeConversation(brainDir, conversationId, {
        steps: [
          step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "<SYSTEM_MESSAGE>You are a reviewer subagent.</SYSTEM_MESSAGE>" }),
          step(1, "MODEL", "PLANNER_RESPONSE", {
            content: "",
            tool_calls: [{ name: "run_command", args: { CommandLine: `rg "module ${index + 1}" src`, Cwd: "/tmp/project" } }],
          }),
          step(2, "MODEL", "GENERIC", { content: "Process exited with code 0\nOutput:\n3 matches" }),
          step(3, "MODEL", "PLANNER_RESPONSE", { content: `Module ${index + 1} review complete: 3 matches.` }),
        ],
      });
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session, sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    assert.deepEqual(warnings, []);
    assert.equal(sessions.length, 19, "1 个父会话 + 18 个隐藏子代理会话");
    const byId = new Map(sessions.map((entry) => [entry.external_id, entry]));

    // 父会话：一次人类提问 = 1 个 Turn，派发处只有锚点
    const parent = byId.get(mainId);
    assert.ok(parent);
    assert.equal(parent.user_visible, true);
    assert.equal(parent.turns.length, 1, "父会话只能有 1 个真实提问轮次");
    const parentAnchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(parentAnchor, "父轮次必须包含第一层委派锚点");
    const parentAnchorMeta = JSON.parse(parentAnchor.metadata_json);
    assert.equal(parentAnchorMeta.child_external_id, orchestratorId);
    assert.equal(parentAnchorMeta.agent_role, "Teamwork Orchestrator");
    assert.equal(parentAnchorMeta.status, "completed");
    assert.equal(parentAnchorMeta.spawn_anchor, orchestratorId);
    assert.match(parentAnchor.text, /^\[委派任务\] /);
    assert.match(parentAnchor.text, /\[汇报结论\] /);

    // 第一层子会话
    const orchestrator = byId.get(orchestratorId);
    assert.ok(orchestrator);
    assert.equal(orchestrator.user_visible, false);
    assert.equal(orchestrator.execution_origin, "subagent");
    const orchestratorPurpose = JSON.parse(orchestrator.execution_purpose);
    assert.equal(orchestratorPurpose.parent_external_id, mainId);
    assert.equal(orchestratorPurpose.parent_turn_index, 0);
    assert.equal(orchestratorPurpose.agent_role, "Teamwork Orchestrator");
    assert.equal(orchestratorPurpose.spawn_anchor, orchestratorId);
    assert.equal(orchestrator.turns.length, 1, "子会话 #T1 承载全量委派 Prompt 与执行链");
    assert.equal(orchestrator.turns[0].user_text, "Coordinate the multi-agent review");
    assert.equal(orchestrator.turns[0].turn_kind, undefined);
    const orchestratorAnchor = orchestrator.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(orchestratorAnchor, "嵌套子代理的锚点必须写在子会话自己的轮次里");
    assert.equal(JSON.parse(orchestratorAnchor.metadata_json).child_external_id, projectId);

    // 第二层子会话：16 个叶子锚点都挂在 project 自己的轮次里
    const project = byId.get(projectId);
    assert.ok(project);
    assert.equal(project.turns.length, 1);
    assert.equal(project.turns[0].user_text, "Plan the review work");
    const leafAnchors = project.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(leafAnchors.length, 16);
    const firstLeafAnchorMeta = JSON.parse(leafAnchors[0].metadata_json);
    assert.equal(firstLeafAnchorMeta.agent_role, "Rust Core Reviewer 1");
    assert.equal(firstLeafAnchorMeta.status, "completed");
    assert.match(leafAnchors[0].text, /\[汇报结论\] Module 1 review complete/);
    assert.ok(firstLeafAnchorMeta.step_count >= 1, "锚点必须记录子代理执行的步骤数");

    // 最深一层子会话：全量 Prompt + 工具链 + 最终汇报
    const leaf = byId.get(leafIds[0]);
    assert.ok(leaf);
    assert.equal(leaf.user_visible, false);
    assert.equal(leaf.turns.length, 1);
    assert.equal(leaf.turns[0].user_text, "Review module for Rust Core Reviewer 1");
    const ambientPart = leaf.turns[0].parts.find((part) => part.content_card?.kind === "antigravity.ambient");
    assert.ok(ambientPart, "子会话必须暴露它执行的环境探查动作");
    assert.match(ambientPart.text ?? "", /Search "module 1" @ \/tmp\/project\/src/);
    const lastPart = leaf.turns[0].parts.at(-1);
    assert.equal(lastPart.role, "assistant");
    assert.match(lastPart.text, /Module 1 review complete/);
    assert.equal(
      lastPart.content_card?.kind,
      "antigravity.answer",
      "子代理汇报必须以 answer 卡片收尾，才能落进该 Turn 的 response",
    );

    for (const entry of sessions) {
      for (const turn of entry.turns) {
        assert.equal(turn.turn_kind, undefined, "不得再产出 subagent / continuation 伪轮次");
        assert.equal(turn.parent_turn_id, undefined);
      }
    }

    const repeated = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.deepEqual(
      repeated.sessions.map((entry) => [entry.external_id, entry.turns.map((turn) => turn.external_id)]),
      sessions.map((entry) => [entry.external_id, entry.turns.map((turn) => turn.external_id)]),
      "会话与轮次身份必须在重复同步时保持稳定",
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps every subagent dispatched inside the same execution step as one anchor and one child session", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-parallel-step-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "c0000000-0000-4000-8000-000000000001";
    const childIds = [
      "c0000000-0000-4000-8000-000000000011",
      "c0000000-0000-4000-8000-000000000012",
      "c0000000-0000-4000-8000-000000000013",
      "c0000000-0000-4000-8000-000000000014",
    ];
    const roles = ["Scope Explorer", "Adapter Explorer", "Storage Explorer", "UI Explorer"];

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Explore the repository"),
        step(1, "MODEL", "PLANNER_RESPONSE", {
          content: "",
          tool_calls: [
            {
              name: "invoke_subagent",
              args: { Subagents: [
                { Role: roles[0], TypeName: "teamwork_preview_explorer", Prompt: "Explore the scope" },
                { Role: roles[1], TypeName: "teamwork_preview_explorer", Prompt: "Explore the adapters" },
              ] },
            },
            {
              name: "invoke_subagent",
              args: { Subagents: [
                { Role: roles[2], TypeName: "teamwork_preview_explorer", Prompt: "Explore storage" },
                { Role: roles[3], TypeName: "teamwork_preview_explorer", Prompt: "Explore the UI" },
              ] },
            },
          ],
        }),
        step(2, "MODEL", "GENERIC", { content: "Created the following subagents:\n{}" }),
      ],
      subagents: childIds.map((conversationId, index) => ({
        conversationId,
        role: roles[index],
        typeName: "teamwork_preview_explorer",
        spawnStepIndex: 2,
      })),
    });

    childIds.forEach((conversationId, index) => {
      writeConversation(brainDir, conversationId, {
        steps: [
          step(0, "MODEL", "PLANNER_RESPONSE", { content: "", tool_calls: [{ name: "list_dir", args: { DirectoryPath: `/tmp/project/${index}` } }] }),
          step(1, "MODEL", "GENERIC", { content: `{"name":"src","isDir":true}` }),
          step(2, "MODEL", "PLANNER_RESPONSE", { content: `${roles[index]} is done.` }),
        ],
      });
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    const parent = sessions.find((entry) => entry.external_id === mainId);
    assert.ok(parent);
    assert.equal(parent.turns.length, 1, "同一步骤里的 4 次派发仍只属于 1 个父轮次");
    const anchors = parent.turns[0].parts.filter((part) => part.kind === "subagent");
    assert.equal(anchors.length, 4, "每次派发都必须有独立锚点");
    assert.deepEqual(
      anchors.map((part) => JSON.parse(part.metadata_json).agent_role),
      roles,
    );
    assert.deepEqual(
      anchors.map((part) => JSON.parse(part.metadata_json).child_external_id),
      childIds,
      "锚点必须指向确定性的子会话 external_id",
    );
    assert.equal(sessions.length, 5, "1 个父会话 + 4 个隐藏子会话");
    for (const childId of childIds) {
      const child = sessions.find((entry) => entry.external_id === childId);
      assert.ok(child, `子会话 ${childId} 必须独立产出`);
      assert.equal(child.user_visible, false);
      assert.equal(child.execution_origin, "subagent");
      assert.equal(child.turns.length, 1);
      assert.ok(child.turns[0].parts.length > 0);
      assert.equal(JSON.parse(child.execution_purpose).parent_external_id, mainId);
    }
    assert.ok(sessions.every((entry) => entry.turns.every((turn) => turn.turn_kind === undefined)));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity hangs each subagent anchor off the turn that dispatched it", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-per-question-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "14000000-0000-4000-8000-000000000001";
    const firstChildId = "14000000-0000-4000-8000-000000000011";
    const secondChildId = "14000000-0000-4000-8000-000000000012";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "First question"),
        ...dispatchSteps(1, [{ Role: "First Worker", TypeName: "teamwork_preview_worker", Prompt: "Handle the first question" }], [firstChildId]),
        userStep(3, "Second question"),
        ...dispatchSteps(4, [{ Role: "Second Worker", TypeName: "teamwork_preview_worker", Prompt: "Handle the second question" }], [secondChildId]),
      ],
      subagents: [
        { conversationId: firstChildId, role: "First Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 2 },
        { conversationId: secondChildId, role: "Second Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 5 },
      ],
    });

    for (const [conversationId, text] of [[firstChildId, "first done"], [secondChildId, "second done"]]) {
      writeConversation(brainDir, conversationId, {
        steps: [step(0, "MODEL", "PLANNER_RESPONSE", { content: text })],
      });
    }

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    const parent = sessions.find((entry) => entry.external_id === mainId);
    assert.ok(parent);
    assert.equal(parent.turns.length, 2, "两次人类提问必须对应两个完整父轮次");
    assert.deepEqual(parent.turns.map((turn) => turn.user_text), ["First question", "Second question"]);
    const firstAnchors = parent.turns[0].parts.filter((part) => part.kind === "subagent");
    const secondAnchors = parent.turns[1].parts.filter((part) => part.kind === "subagent");
    assert.deepEqual(firstAnchors.map((part) => JSON.parse(part.metadata_json).child_external_id), [firstChildId]);
    assert.deepEqual(secondAnchors.map((part) => JSON.parse(part.metadata_json).child_external_id), [secondChildId]);
    assert.equal(JSON.parse(firstAnchors[0].metadata_json).agent_role, "First Worker");
    assert.equal(JSON.parse(secondAnchors[0].metadata_json).agent_role, "Second Worker");
    assert.equal(sessions.length, 3);
    for (const childId of [firstChildId, secondChildId]) {
      const child = sessions.find((entry) => entry.external_id === childId);
      assert.ok(child);
      assert.equal(JSON.parse(child.execution_purpose).parent_external_id, mainId);
      assert.equal(child.turns[0].turn_kind, undefined);
    }
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity materializes a deeply nested subagent chain as one session per level", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-depth-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const chainIds = Array.from({ length: 6 }, (_, index) => `d0000000-0000-4000-8000-${String(index + 1).padStart(12, "0")}`);

    chainIds.forEach((conversationId, index) => {
      const nextId = chainIds[index + 1];
      const steps = [userStep(0, `Level ${index + 1} task`)];
      const subagents = [];
      if (nextId) {
        steps.push(...dispatchSteps(1, [{ Role: `Level ${index + 2} Orchestrator`, TypeName: "teamwork_preview_orchestrator", Prompt: `Delegate level ${index + 2}` }], [nextId]));
        subagents.push({
          conversationId: nextId,
          role: `Level ${index + 2} Orchestrator`,
          typeName: "teamwork_preview_orchestrator",
          spawnStepIndex: 2,
        });
      }
      steps.push(step(3, "MODEL", "PLANNER_RESPONSE", { content: `Level ${index + 1} finished.` }));
      writeConversation(brainDir, conversationId, { steps, subagents });
    });

    const transcriptPath = path.join(brainDir, chainIds[0], ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    assert.equal(sessions.length, chainIds.length, "每一层子代理都产出独立会话，且不得无限展开");
    const byId = new Map(sessions.map((entry) => [entry.external_id, entry]));
    for (let index = 0; index < chainIds.length - 1; index += 1) {
      const parent = byId.get(chainIds[index]);
      assert.ok(parent, `第 ${index + 1} 层会话必须存在`);
      assert.equal(parent.turns.length, 1);
      const anchors = parent.turns[0].parts.filter((part) => part.kind === "subagent");
      assert.deepEqual(
        anchors.map((part) => JSON.parse(part.metadata_json).child_external_id),
        [chainIds[index + 1]],
        "每层的锚点只指向它的直接子会话",
      );
      assert.ok(parent.turns.every((turn) => turn.turn_kind === undefined));
    }
    const deepest = byId.get(chainIds.at(-1));
    assert.ok(deepest);
    assert.equal(deepest.turns.length, 1);
    assert.equal(deepest.turns[0].parts.filter((part) => part.kind === "subagent").length, 0, "链尾不得继续派生");
    assert.equal(byId.get(chainIds[1]).user_visible, false);
    assert.equal(byId.get(chainIds[1]).execution_origin, "subagent");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity stops expanding a cyclic subagent reference and warns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-cycle-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "e0000000-0000-4000-8000-000000000001";
    const childId = "e0000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Delegate a cyclic task"),
        ...dispatchSteps(1, [{ Role: "Loop Orchestrator", TypeName: "teamwork_preview_orchestrator", Prompt: "Delegate back to the root" }], [childId]),
      ],
      subagents: [{ conversationId: childId, role: "Loop Orchestrator", typeName: "teamwork_preview_orchestrator", spawnStepIndex: 2 }],
    });

    writeConversation(brainDir, childId, {
      steps: [
        step(0, "MODEL", "PLANNER_RESPONSE", { content: "", tool_calls: [{ name: "run_command", args: { CommandLine: "pwd" } }] }),
        step(1, "MODEL", "GENERIC", { content: "Process exited with code 0\nOutput:\n/tmp/project" }),
        ...dispatchSteps(2, [{ Role: "Root Again", TypeName: "teamwork_preview", Prompt: "Return to the root" }], [mainId]),
      ],
      subagents: [{ conversationId: mainId, role: "Root Again", typeName: "teamwork_preview", spawnStepIndex: 3 }],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    assert.equal(sessions.length, 2, "成环的两个会话各自只产出一次，不得无限展开");
    const byId = new Map(sessions.map((entry) => [entry.external_id, entry]));
    const root = byId.get(mainId);
    const child = byId.get(childId);
    assert.ok(root);
    assert.ok(child);
    assert.equal(root.turns.length, 1);
    assert.equal(child.turns.length, 1);
    assert.deepEqual(
      root.turns[0].parts.filter((part) => part.kind === "subagent").map((part) => JSON.parse(part.metadata_json).child_external_id),
      [childId],
    );
    assert.deepEqual(
      child.turns[0].parts.filter((part) => part.kind === "subagent").map((part) => JSON.parse(part.metadata_json).child_external_id),
      [mainId],
      "回指父会话的派发仍以锚点形式出现一次",
    );
    assert.ok(sessions.every((entry) => entry.turns.every((turn) => turn.turn_kind === undefined)));
    assert.ok(warnings.some((warning) => /cycle/i.test(warning)), `expected a cycle warning, got ${JSON.stringify(warnings)}`);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps the dispatch anchor and warns when the child session record is missing", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-missing-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "f0000000-0000-4000-8000-000000000001";
    const missingId = "f0000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Delegate a task with no transcript"),
        ...dispatchSteps(1, [{ Role: "Ghost Worker", TypeName: "teamwork_preview_worker", Prompt: "Audit the migration" }], [missingId]),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "Waiting for the worker." }),
      ],
      subagents: [{ conversationId: missingId, role: "Ghost Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 2 }],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    assert.equal(sessions.length, 1, "子会话目录不存在时不得凭空造会话");
    const parent = sessions[0];
    assert.equal(parent.external_id, mainId);
    assert.equal(parent.turns.length, 1);
    const anchor = parent.turns[0].parts.find((part) => part.kind === "subagent");
    assert.ok(anchor, "父会话必须仍然导入，且保留派发锚点");
    const meta = JSON.parse(anchor.metadata_json);
    assert.equal(meta.agent_role, "Ghost Worker");
    assert.equal(meta.child_external_id, missingId);
    assert.match(anchor.text, /\[委派任务\] Audit the migration/);
    assert.ok(
      warnings.some((warning) => /child session|missing/i.test(warning)),
      `expected a missing-session warning, got ${JSON.stringify(warnings)}`,
    );
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity takes the dispatch task text instead of system injected prompt blocks", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-prompt-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "11000000-0000-4000-8000-000000000001";
    const childId = "11000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Audit the adapters"),
        ...dispatchSteps(1, [{ Role: "Adapter Auditor", TypeName: "teamwork_preview_auditor", Prompt: "Audit the antigravity adapter" }], [childId]),
      ],
      subagents: [{ conversationId: childId, role: "Adapter Auditor", typeName: "teamwork_preview_auditor", spawnStepIndex: 2 }],
    });

    writeConversation(brainDir, childId, {
      steps: [
        userStep(0, "<environment_context><cwd>/tmp/project</cwd><plugins>300 plugins</plugins></environment_context>"),
        userStep(1, "Investigate the flaky test"),
        step(2, "MODEL", "PLANNER_RESPONSE", { content: "Investigation done." }),
      ],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    const child = sessions.find((entry) => entry.external_id === childId);
    assert.ok(child, "子代理必须作为独立会话承载全量委派 Prompt");
    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].user_text, "Audit the antigravity adapter");
    assert.equal(child.turns[0].turn_kind, undefined);
    assert.deepEqual(warnings, []);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity falls back to the child user input when no dispatch task text exists", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-fallback-prompt-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "12000000-0000-4000-8000-000000000001";
    const childId = "12000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Dispatch without a task prompt"),
        ...dispatchSteps(1, [{ Role: "Flaky Test Hunter", TypeName: "teamwork_preview_worker" }], [childId]),
      ],
      subagents: [{ conversationId: childId, role: "Flaky Test Hunter", typeName: "teamwork_preview_worker", spawnStepIndex: 2 }],
    });

    writeConversation(brainDir, childId, {
      steps: [
        userStep(0, "<environment_context><cwd>/tmp/project</cwd></environment_context>"),
        userStep(1, "Investigate the flaky test"),
        step(2, "MODEL", "PLANNER_RESPONSE", { content: "The flaky test is fixed." }),
      ],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    const child = sessions.find((entry) => entry.external_id === childId);
    assert.ok(child);
    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].user_text, "Investigate the flaky test");
    assert.deepEqual(warnings, []);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity uses a placeholder prompt and warns when no task text can be recovered", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-subagent-placeholder-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "13000000-0000-4000-8000-000000000001";
    const childId = "13000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "Dispatch an anonymous worker"),
        ...dispatchSteps(1, [{ Role: "Anonymous Worker", TypeName: "teamwork_preview_worker" }], [childId]),
      ],
      subagents: [{ conversationId: childId, role: "Anonymous Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 2 }],
    });

    writeConversation(brainDir, childId, {
      steps: [step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "<SYSTEM_MESSAGE>no task text here</SYSTEM_MESSAGE>" })],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { sessions, warnings } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });

    const child = sessions.find((entry) => entry.external_id === childId);
    assert.ok(child);
    assert.equal(child.turns.length, 1);
    assert.equal(child.turns[0].user_text, "Subagent execution");
    assert.ok(warnings.some((warning) => /prompt/i.test(warning)), `expected a prompt warning, got ${JSON.stringify(warnings)}`);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

function step(index, source, type, extra = {}) {
  return {
    step_index: index,
    source,
    type,
    status: "DONE",
    created_at: `2026-10-28T10:00:${String(index).padStart(2, "0")}Z`,
    ...extra,
  };
}

function userStep(index, text) {
  return step(index, "USER_EXPLICIT", "USER_INPUT", { content: `<USER_REQUEST>${text}</USER_REQUEST>` });
}

function dispatchSteps(startIndex, subagents, conversationIds = []) {
  const created = conversationIds.map((conversationId) => JSON.stringify({
    conversationId,
    logAbsoluteUri: `file:///tmp/brain/${conversationId}/.system_generated/logs/transcript.jsonl`,
  }));
  return [
    step(startIndex, "MODEL", "PLANNER_RESPONSE", {
      content: "",
      tool_calls: [{ name: "invoke_subagent", args: { Subagents: subagents } }],
    }),
    step(startIndex + 1, "MODEL", "GENERIC", {
      content: `Created the following subagents:\n${created.join("\n")}`,
    }),
  ];
}

function writeConversation(brainDir, conversationId, { steps = [], subagents = [] }) {
  const conversationDir = path.join(brainDir, conversationId);
  const logsDir = path.join(conversationDir, ".system_generated", "logs");
  mkdirSync(logsDir, { recursive: true });
  writeFileSync(path.join(logsDir, "transcript_full.jsonl"), steps.map((entry) => JSON.stringify(entry)).join("\n"));
  if (subagents.length === 0) return conversationDir;
  const registryDir = path.join(conversationDir, ".system_generated", "subagents");
  mkdirSync(registryDir, { recursive: true });
  for (const subagent of subagents) {
    writeFileSync(
      path.join(registryDir, `${subagent.conversationId}.json`),
      JSON.stringify({
        conversationId: subagent.conversationId,
        subagentDescriptor: { typeName: subagent.typeName, role: subagent.role },
        state: "SUBAGENT_STATE_ALIVE",
        spawnStepIndex: subagent.spawnStepIndex,
        workspaceUris: ["file:///tmp/project"],
      }),
    );
  }
  return conversationDir;
}

function runFixtureAdapter(input) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify(input),
    maxBuffer: 32 * 1024 * 1024,
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
  const sessions = messages
    .filter((message) => message.type === "item" && message.item?.session)
    .map((message) => message.item.session);
  return {
    messages,
    sessions,
    session: sessions[0] ?? null,
    warnings: messages.filter((message) => message.type === "warning").map((message) => message.message),
  };
}


function readFixtureSession(transcriptPath) {
  const result = spawnSync(process.execPath, [adapterPath], {
    encoding: "utf8",
    input: JSON.stringify({ method: "read_session", source: { location: transcriptPath }, params: {} }),
  });
  assert.equal(result.status, 0, result.stderr);
  const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
  const session = messages.find((message) => message.type === "item")?.item?.session;
  assert.ok(session);
  return session;
}

test("Antigravity attaches PLANNER_RESPONSE tokens to the enclosing turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-usage-single-"));
  try {
    const sessionId = "2a30f556-a539-413d-961c-304ed5dc529b";
    const sessionDir = path.join(fixtureRoot, sessionId);
    const logsDir = path.join(sessionDir, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    const transcriptPath = path.join(logsDir, "transcript.jsonl");

    writeFileSync(
      transcriptPath,
      [
        JSON.stringify({
          step_index: 0,
          source: "USER_EXPLICIT",
          type: "USER_INPUT",
          status: "DONE",
          created_at: "2026-10-30T04:00:00.000Z",
          content: "<USER_REQUEST>Explain quantum computing</USER_REQUEST>",
        }),
        JSON.stringify({
          step_index: 1,
          source: "MODEL",
          type: "PLANNER_RESPONSE",
          status: "DONE",
          created_at: "2026-10-30T04:00:03.456Z",
          input_tokens: 150,
          cache_read_tokens: 45,
          output_tokens: 80,
          content: "Quantum computing harnesses quantum mechanics...",
        }),
      ].join("\n")
    );

    const session = readFixtureSession(sessionDir);
    assert.equal(session.turns.length, 1);
    const turn = session.turns[0];
    assert.equal(turn.model, "gemini-2.5-pro");
    assert.deepEqual(turn.usage, {
      input_tokens: 150,
      output_tokens: 80,
      cache_read_tokens: 45,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      provider: "google",
    });
    assert.equal("host_reported_cost" in turn.usage, false, "Antigravity 不上报费用，不得伪造 hc");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity accumulates multi-step tool-loop tokens inside one turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-usage-loop-"));
  try {
    const sessionId = "f5f26120-1514-41e7-ac3c-909f65378606";
    const sessionDir = path.join(fixtureRoot, sessionId);
    const logsDir = path.join(sessionDir, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    writeFileSync(path.join(logsDir, "transcript.jsonl"), [
      JSON.stringify({ step_index: 0, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE",
        created_at: "2026-10-30T04:10:00.000Z", content: "<USER_REQUEST>Run the analyzer</USER_REQUEST>" }),
      JSON.stringify({ step_index: 1, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-30T04:10:01.000Z", input_tokens: 100, cache_read_tokens: 20, output_tokens: 40,
        content: "Running.", tool_calls: [{ name: "run_command", args: { CommandLine: "ls" } }] }),
      JSON.stringify({ step_index: 2, source: "MODEL", type: "RUN_COMMAND", status: "DONE",
        created_at: "2026-10-30T04:10:02.000Z", content: "a.txt" }),
      JSON.stringify({ step_index: 3, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-30T04:10:03.000Z", input_tokens: 60, cache_write_tokens: 15, reasoning_tokens: 25,
        output_tokens: 10, content: "Done." }),
    ].join("\n"));

    const session = readFixtureSession(sessionDir);
    assert.equal(session.turns.length, 1);
    assert.deepEqual(session.turns[0].usage, {
      input_tokens: 160,
      output_tokens: 50,
      cache_read_tokens: 20,
      cache_write_tokens: 15,
      reasoning_tokens: 25,
      provider: "google",
    });
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps per-turn usage for cross-day multi-turn sessions", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-usage-cross-day-"));
  try {
    const sessionId = "c4d5e6f7-1111-2222-3333-444455556666";
    const sessionDir = path.join(fixtureRoot, sessionId);
    const logsDir = path.join(sessionDir, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    writeFileSync(path.join(logsDir, "transcript.jsonl"), [
      JSON.stringify({ step_index: 0, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE",
        created_at: "2026-10-28T10:00:00.000Z", content: "<USER_REQUEST>Day 1</USER_REQUEST>" }),
      JSON.stringify({ step_index: 1, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-28T10:00:01.000Z", input_tokens: 50, output_tokens: 25, content: "Day 1 answer" }),
      JSON.stringify({ step_index: 2, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE",
        created_at: "2026-10-29T11:00:00.000Z", content: "<USER_REQUEST>Day 2</USER_REQUEST>" }),
      JSON.stringify({ step_index: 3, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-29T11:00:02.000Z", input_tokens: 60, output_tokens: 30, content: "Day 2 answer" }),
    ].join("\n"));

    const session = readFixtureSession(sessionDir);
    assert.equal(session.turns.length, 2);
    assert.equal(session.turns[0].usage.input_tokens, 50);
    assert.equal(session.turns[0].usage.output_tokens, 25);
    assert.equal(session.turns[0].started_at, "2026-10-28T10:00:00.000Z");
    assert.equal(session.turns[1].usage.input_tokens, 60);
    assert.equal(session.turns[1].usage.output_tokens, 30);
    assert.equal(session.turns[1].started_at, "2026-10-29T11:00:00.000Z");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity omits usage on turns without token counters", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-usage-zero-"));
  try {
    const sessionId = "9f9e9d9c-aaaa-bbbb-cccc-ddddeeeeffff";
    const sessionDir = path.join(fixtureRoot, sessionId);
    const logsDir = path.join(sessionDir, ".system_generated", "logs");
    mkdirSync(logsDir, { recursive: true });
    writeFileSync(path.join(logsDir, "transcript.jsonl"), [
      JSON.stringify({ step_index: 0, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE",
        created_at: "2026-10-30T05:00:00.000Z", content: "<USER_REQUEST>Zero tokens</USER_REQUEST>" }),
      JSON.stringify({ step_index: 1, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-30T05:00:01.000Z", input_tokens: 0, output_tokens: 0, content: "No usage" }),
      JSON.stringify({ step_index: 2, source: "USER_EXPLICIT", type: "USER_INPUT", status: "DONE",
        created_at: "2026-10-30T05:01:00.000Z", content: "<USER_REQUEST>Real tokens</USER_REQUEST>" }),
      JSON.stringify({ step_index: 3, source: "MODEL", type: "PLANNER_RESPONSE", status: "DONE",
        created_at: "2026-10-30T05:01:01.000Z", input_tokens: 80, output_tokens: 40, content: "With usage" }),
    ].join("\n"));

    const session = readFixtureSession(sessionDir);
    assert.equal(session.turns.length, 2);
    assert.equal("usage" in session.turns[0], false);
    assert.equal(session.turns[1].usage.input_tokens, 80);
    assert.equal(session.turns[1].usage.output_tokens, 40);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity no longer dispatches the retired read_usage method", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-no-read-usage-"));
  try {
    const result = spawnSync(process.execPath, [adapterPath], {
      encoding: "utf8",
      input: JSON.stringify({ method: "read_usage", source: { location: fixtureRoot }, params: {} }),
    });
    assert.equal(result.status, 0, result.stderr);
    const messages = result.stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line));
    const error = messages.find((entry) => entry.type === "error");
    assert.ok(error, "read_usage 应报不支持");
    assert.match(error.message, /unsupported method: read_usage/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity batches consecutive non-failed read/search calls into one ambient compact_action card while isolating failures", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-ag-ambient-batch-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-14T10:00:00Z",
        content: "<USER_REQUEST>Inspect files</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-14T10:00:01Z",
        tool_calls: [
          {
            id: "call-read-1",
            name: "read_file",
            args: { Path: "/repo/src/Search.tsx", StartLine: 65, EndLine: 275 },
          },
          {
            id: "call-grep-1",
            name: "grep_search",
            args: { Query: "Dialog", SearchPath: "/repo/src" },
          },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "VIEW_FILE",
        status: "DONE",
        created_at: "2026-11-14T10:00:02Z",
        content: "File Path: `file:///repo/src/Search.tsx`\n65: code",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GREP_SEARCH",
        status: "DONE",
        created_at: "2026-11-14T10:00:03Z",
        content: "Search.tsx:100: Dialog",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-14T10:00:04Z",
        tool_calls: [
          {
            id: "call-list-1",
            name: "list_dir",
            args: { DirectoryPath: "/repo/src" },
          },
          {
            id: "call-read-err",
            name: "read_file",
            args: { Path: "/repo/src/Missing.tsx" },
          },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "LIST_DIRECTORY",
        status: "DONE",
        created_at: "2026-11-14T10:00:05Z",
        content: "Search.tsx\n",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "VIEW_FILE",
        status: "ERROR",
        created_at: "2026-11-14T10:00:06Z",
        error: "ENOENT: no such file /repo/src/Missing.tsx",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const parts = session.turns[0].parts;
    const ambientParts = parts.filter((p) => p.content_card?.kind === "antigravity.ambient");
    assert.equal(ambientParts.length, 2, "3 succeeded ambient steps merge into 1 batch, failed read stays isolated");

    assert.equal(ambientParts[0].content_card?.semantic_role, "ambient");
    assert.equal(ambientParts[0].content_card?.renderer, "compact_action");
    assert.equal(
      ambientParts[0].text,
      [
        "Read /repo/src/Search.tsx#L65-275",
        'Search "Dialog" @ /repo/src',
        "List /repo/src",
      ].join("\n"),
    );

    assert.equal(ambientParts[1].text, "Read /repo/src/Missing.tsx");
    const errResult = parts.find((p) => p.status === "error");
    assert.ok(errResult);
    assert.match(errResult.text, /ENOENT/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity drops redundant edit tool card when file_change diff exists, and retains it when edit failed", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-ag-edit-dedup-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const targetFile = "/tmp/repo/src/app.ts";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-14T11:00:00Z",
        content: "<USER_REQUEST>Update app.ts</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-14T11:00:01Z",
        tool_calls: [
          {
            id: "call-edit-ok",
            name: "edit_file",
            args: {
              Path: targetFile,
              Target: "const a = 1;",
              Replacement: "const a = 2;",
            },
          },
          {
            id: "call-edit-fail",
            name: "edit_file",
            args: {
              Path: targetFile,
              Target: "const nonexistent = 99;",
              Replacement: "const nonexistent = 100;",
            },
          },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-14T11:00:02Z",
        content: `Made 1 replacement in ${targetFile} starting at line 10 (+1/-1 lines).`,
      }),
      JSON.stringify({
        source: "MODEL",
        type: "ERROR_MESSAGE",
        status: "ERROR",
        created_at: "2026-11-14T11:00:03Z",
        error: "target content not found in the file",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const parts = session.turns[0].parts;
    const diffs = parts.filter((p) => p.kind === "file_change");
    assert.equal(diffs.length, 1);

    const remainingEditToolCalls = parts.filter(
      (p) => p.content_card?.kind === "antigravity.tool" && /^Tool:\s*edit_file/i.test(String(p.text ?? "")),
    );
    assert.equal(remainingEditToolCalls.length, 1, "only failed edit_file invocation remains");
    assert.match(remainingEditToolCalls[0].text, /nonexistent = 99/);
    assert.doesNotMatch(remainingEditToolCalls[0].text, /const a = 1/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity merges consecutive read_file, run_command search, grep_search with toolSummary, and read_file into a single ambient card across unmatched read outputs", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "agy-ambient-chain-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-15T10:00:00Z",
        content: "<USER_REQUEST>Inspect module layout</USER_REQUEST>",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-15T10:00:01Z",
        tool_calls: [
          { id: "c-r1", name: "read_file", args: { Path: "/tmp/repo/a.ts", StartLine: 1, EndLine: 20 } },
          { id: "c-r2", name: "read_file", args: { Path: "/tmp/repo/b.ts", StartLine: 5, EndLine: 25 } },
          { id: "c-rg", name: "run_command", args: { CommandLine: 'rg -n "needle" src', Cwd: "/tmp/repo" } },
          { id: "c-gs", name: "grep_search", args: { SearchPath: "/tmp/repo/src", Query: "needle", toolSummary: "Find needle usage" } },
          { id: "c-r3", name: "read_file", args: { Path: "/tmp/repo/c.ts", StartLine: 10, EndLine: 40 } },
          { id: "c-r4", name: "read_file", args: { Path: "/tmp/repo/d.ts", StartLine: 1, EndLine: 30 } },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Showing lines 1-20 of 50\nconst a = 1;",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Showing lines 5-25 of 50\nconst b = 1;",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Process exited with code 0\nOutput:\nsrc/a.ts:1:needle",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Found 1 result",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Showing lines 10-40 of 50\nconst c = 1;",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:02Z",
        content: "Showing lines 1-30 of 50\nconst d = 1;",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-15T10:00:03Z",
        tool_calls: [
          {
            id: "c-edit",
            name: "edit_file",
            args: { Path: "/tmp/repo/a.ts", Target: "const a = 1;", Replacement: "const a = 2;" },
          },
          { id: "c-r-fail", name: "read_file", args: { Path: "/tmp/repo/missing.ts" } },
        ],
      }),
      JSON.stringify({
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-15T10:00:04Z",
        content: "Made 1 replacement in /tmp/repo/a.ts starting at line 1 (+1/-1 lines).",
      }),
      JSON.stringify({
        source: "MODEL",
        type: "ERROR_MESSAGE",
        status: "ERROR",
        created_at: "2026-11-15T10:00:04Z",
        error: "File not found: /tmp/repo/missing.ts",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const parts = session.turns[0].parts;
    const ambientCards = parts.filter((p) => p.content_card?.kind === "antigravity.ambient");
    assert.equal(ambientCards.length, 2, "initial exploration merges into 1 ambient card, isolated from failed read after edit");
    assert.deepEqual(ambientCards[0].text.split("\n"), [
      "Read /tmp/repo/a.ts#L1-20",
      "Read /tmp/repo/b.ts#L5-25",
      'Search "needle" @ /tmp/repo/src',
      'Search "needle" @ /tmp/repo/src',
      "Read /tmp/repo/c.ts#L10-40",
      "Read /tmp/repo/d.ts#L1-30",
    ]);
    assert.equal(ambientCards[0].content_card?.renderer, "compact_action");
    assert.equal(JSON.parse(ambientCards[0].metadata_json).batch_count, 6);
    assert.equal(ambientCards[1].text, "Read /tmp/repo/missing.ts");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});


test("Antigravity classifies system prompts, strips host envelopes, and keeps subagent briefs neutral", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-system-prompts-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "14000000-0000-4000-8000-000000000001";
    const childId = "14000000-0000-4000-8000-000000000002";

    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "请解释 <div>example</div> 的语义"),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "它是块级元素。" }),
        userStep(2, "<USER_REQUEST>重构同步管线。</USER_REQUEST>\n<ADDITIONAL_METADATA>time</ADDITIONAL_METADATA>"),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "同步管线已重构。" }),
        userStep(4, "<task-notification>\n<summary>Rust Vec<T> tests passed</summary>\n</task-notification>"),
        userStep(5, "帮我查 <user_request>示例</user_request> 在哪剥壳"),
        step(6, "MODEL", "PLANNER_RESPONSE", { content: "在分类模块。" }),
      ],
    });

    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 3, "无实质回答的系统回调不得占独立空系统轮");
    assert.match(session.turns[0].user_text, /<div>example<\/div>/);
    assert.equal(session.turns[0].prompt_kind, undefined);
    assert.equal(session.turns[1].user_text, "重构同步管线。");
    assert.equal(session.turns[1].prompt_kind, undefined);
    assert.ok(session.turns[1].parts.some((part) => part.content_card?.kind === "prompt_envelope"));
    assert.ok(session.turns[1].parts.some((part) => part.content_card?.kind === "antigravity.ambient"
      && /Rust Vec/.test(part.text ?? "")), "task-notification 必须吸收进当前活跃轮");
    assert.equal(session.turns.some((turn) => turn.prompt_kind === "system"), false);
    assert.equal(session.turns[2].user_text, "帮我查 <user_request>示例</user_request> 在哪剥壳");
    assert.equal(session.turns[2].prompt_kind, undefined);
    assert.ok(!session.turns[2].parts.some((part) => part.content_card?.kind === "prompt_envelope"));

    const parent2 = "14000000-0000-4000-8000-000000000003";
    const child2 = "14000000-0000-4000-8000-000000000004";
    writeConversation(brainDir, parent2, {
      steps: [
        userStep(0, "派发一个系统样式的委派"),
        ...dispatchSteps(1, [{ Role: "Neutral Worker", TypeName: "teamwork_preview_worker", Prompt: "<task-notification>delegation brief</task-notification>" }], [child2]),
      ],
      subagents: [{ conversationId: child2, role: "Neutral Worker", typeName: "teamwork_preview_worker", spawnStepIndex: 2 }],
    });
    writeConversation(brainDir, child2, {
      steps: [
        step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "<SYSTEM_MESSAGE>internal role prompt</SYSTEM_MESSAGE>" }),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "子代理完成。" }),
      ],
    });

    const transcript2 = path.join(brainDir, parent2, ".system_generated", "logs", "transcript_full.jsonl");
    const second = runFixtureAdapter({ method: "read_session", source: { location: transcript2 }, params: {} });
    const neutralChild = second.sessions.find((entry) => entry.external_id === child2);
    assert.ok(neutralChild);
    assert.equal(neutralChild.execution_origin, "subagent");
    assert.equal(neutralChild.turns[0].prompt_kind, undefined, "子代理委派 Prompt 永不为系统轮");
    assert.equal(neutralChild.turns[0].prompt_tag, undefined);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity renders update_steps as antigravity.plan, converges start+end only, and hides OK acks", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-steps-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-30T10:00:00Z",
        content: "<USER_REQUEST>Execute multi-step refactor</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T10:00:01Z",
        tool_calls: [{
          id: "call-step-1",
          name: "update_steps",
          args: {
            steps: [
              { title: "Audit protocol", status: "in_progress" },
              { title: "Patch parser", status: "pending" },
              { title: "Run tests", status: "pending" },
            ],
          },
        }],
      }),
      JSON.stringify({
        step_index: 2,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T10:00:02Z",
        content: "Created At: 2026-11-30T10:00:02Z\nOK",
      }),
      JSON.stringify({
        step_index: 3,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T10:00:05Z",
        tool_calls: [{
          id: "call-step-2",
          name: "update_steps",
          args: {
            steps: [
              { title: "Audit protocol", status: "done" },
              { title: "Patch parser", status: "in_progress" },
              { title: "Run tests", status: "pending" },
            ],
          },
        }],
      }),
      JSON.stringify({
        step_index: 4,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T10:00:06Z",
        content: "Steps updated.",
      }),
      JSON.stringify({
        step_index: 5,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-30T10:01:00Z",
        content: "<USER_REQUEST>Finish the checklist</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 6,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T10:01:01Z",
        tool_calls: [{
          id: "call-step-3",
          name: "update_steps",
          args: {
            steps: [
              { title: "Audit protocol", status: "done" },
              { title: "Patch parser", status: "done" },
              { title: "Run tests", status: "in_progress" },
            ],
          },
        }],
      }),
      JSON.stringify({
        step_index: 7,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T10:01:02Z",
        content: "OK",
      }),
      JSON.stringify({
        step_index: 8,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T10:01:05Z",
        tool_calls: [{
          id: "call-step-4",
          name: "update_steps",
          args: {
            steps: [
              { title: "Audit protocol", status: "done" },
              { title: "Patch parser", status: "done" },
              { title: "Run tests", status: "done" },
            ],
          },
        }],
      }),
      JSON.stringify({
        step_index: 9,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T10:01:06Z",
        content: "OK",
      }),
      JSON.stringify({
        step_index: 10,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T10:01:10Z",
        content: "All three tasks completed.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const allParts = session.turns.flatMap((turn) => turn.parts);
    const planParts = allParts.filter((part) => part.content_card?.kind === "antigravity.plan");
    assert.equal(planParts.length, 2, "4次同一清单更新应收敛为起始与完成两张卡片");
    assert.equal(planParts[0].content_card?.semantic_role, "plan");
    assert.equal(planParts[0].content_card?.renderer, "markdown");
    assert.equal(planParts[0].command_label, "任务 0/3 · 起始");
    assert.match(planParts[0].text, /- \[ \] 🔄 \*\*Audit protocol\*\*/);
    assert.equal(planParts[1].command_label, "任务 3/3 · 完成");
    assert.match(planParts[1].text, /- \[x\] ✅ Run tests/);
    assert.ok(!planParts[0].text.includes("[object Object]"));
    assert.ok(!allParts.some((part) => part.text === "OK" || part.text === "Steps updated."));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity pairs ask_question options with user answers and formats exit_plan_mode / enter_plan_mode cleanly", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-qa-plan-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    writeFileSync(transcriptPath, [
      JSON.stringify({
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-30T11:00:00Z",
        content: "<USER_REQUEST>Plan the adapter polish</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T11:00:01Z",
        tool_calls: [{
          id: "call-enter-plan",
          name: "enter_plan_mode",
          args: { reason: "对齐展示格式与收敛策略。" },
        }],
      }),
      JSON.stringify({
        step_index: 2,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T11:00:02Z",
        content: "Created At: 2026-11-30T11:00:02Z\nPlan mode is on.",
      }),
      JSON.stringify({
        step_index: 3,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T11:00:03Z",
        tool_calls: [{
          id: "call-ask-1",
          name: "ask_question",
          args: {
            questions: [
              {
                question: "update_steps 如何收敛？",
                is_multi_select: false,
                options: ["(Recommended) 保留起始和最终", "只保留最终"],
              },
              {
                question: "还需同步修改哪些适配器？",
                is_multi_select: true,
                options: ["Codex", "Claude Code", "保留现状"],
              },
              {
                question: "补充说明：",
                is_multi_select: false,
                options: ["无"],
              },
            ],
          },
        }],
      }),
      JSON.stringify({
        step_index: 4,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T11:00:20Z",
        content: [
          "Created At: 2026-11-30T11:00:20Z",
          "Completed At: 2026-11-30T11:00:20Z",
          "A1: (Recommended) 保留起始和最终 （顺便清理 OK 返回）",
          "A2: Codex, Claude Code",
          "A3: 确认实施计划",
        ].join("\n"),
      }),
      JSON.stringify({
        step_index: 5,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-11-30T11:00:25Z",
        tool_calls: [{
          id: "call-exit-plan",
          name: "exit_plan_mode",
          args: {
            plan: "# 实施方案\n\n- 完成 `update_steps` 收敛\n- 修复 `ask_question` 配对渲染",
          },
        }],
      }),
      JSON.stringify({
        step_index: 6,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-11-30T11:00:26Z",
        content: "Plan mode is off.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    const parts = session.turns[0].parts;
    assert.equal(parts.length, 3, "应包含 enter_plan_mode、配对后 ask_question、exit_plan_mode 三张卡片，隐藏冗余确认结果");

    assert.equal(parts[0].content_card?.kind, "antigravity.tool");
    assert.equal(parts[0].content_card?.renderer, "markdown");
    assert.match(parts[0].text, /进入规划模式/);
    assert.match(parts[0].text, /对齐展示格式与收敛策略/);

    assert.equal(parts[1].content_card?.kind, "antigravity.tool");
    assert.equal(parts[1].content_card?.renderer, "markdown");
    assert.ok(!parts[1].text.includes("[object Object]"));
    assert.match(parts[1].text, /- \[x\] ✅ \*\*\(Recommended\) 保留起始和最终\*\* \*\(已选\)\*/);
    assert.match(parts[1].text, /💬 \*\*补充说明\*\*：确认（?顺便清理 OK 返回）?|（顺便清理 OK 返回）/);
    assert.match(parts[1].text, /- \[x\] ✅ \*\*Codex\*\* \*\(已选\)\*/);
    assert.match(parts[1].text, /- \[x\] ✅ \*\*Claude Code\*\* \*\(已选\)\*/);
    assert.match(parts[1].text, /✍️ \*\*自定义回答\*\*：确认实施计划/);

    assert.equal(parts[2].content_card?.kind, "antigravity.plan");
    assert.equal(parts[2].content_card?.semantic_role, "plan");
    assert.equal(parts[2].content_card?.renderer, "markdown");
    assert.match(parts[2].text, /# 实施方案/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity emits antigravity.reasoning from thinking, fixes parallel GENERIC write/edit diffs, and isolates failed write retries", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-thinking-diff-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const okFile = "/app/src/new-mod.ts";
    const retryFile = "/app/src/retry-mod.ts";
    const bigBody = `export const payload = "${"x".repeat(520)}";`;
    writeFileSync(transcriptPath, [
      JSON.stringify({
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-12-03T01:00:00Z",
        content: "<USER_REQUEST>Create module and run test</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 1,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-12-03T01:00:01Z",
        thinking: "First create new-mod.ts cleanly, try retry-mod.ts, and verify with echo.",
        content: "Creating files now.",
        tool_calls: [
          { id: "call-cmd-1", name: "run_command", args: { CommandLine: "cargo check", Cwd: "/app" } },
          { id: "call-write-1", name: "write_file", args: { TargetFile: okFile, CodeContent: "export const a = 1;\n", Overwrite: true } },
          { id: "call-write-fail", name: "write_file", args: { TargetFile: retryFile, CodeContent: bigBody, Overwrite: true } },
        ],
      }),
      JSON.stringify({
        step_index: 2,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T01:00:02Z",
        content: "Created At: 2026-12-03T01:00:01Z\nCompleted At: 2026-12-03T01:00:02Z\n\nCommand exited with code 0.\n\nNo output from the command.",
      }),
      JSON.stringify({
        step_index: 3,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T01:00:02Z",
        content: "Created file.",
      }),
      JSON.stringify({
        step_index: 4,
        source: "MODEL",
        type: "ERROR_MESSAGE",
        status: "ERROR",
        created_at: "2026-12-03T01:00:03Z",
        error: `permission check failed for write_file ${retryFile}`,
      }),
      JSON.stringify({
        step_index: 5,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-12-03T01:00:04Z",
        tool_calls: [
          { id: "call-write-retry-ok", name: "write_file", args: { TargetFile: retryFile, CodeContent: "export const ok = true;\n", Overwrite: true } },
        ],
      }),
      JSON.stringify({
        step_index: 6,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T01:00:05Z",
        content: "Created file.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1);
    const parts = session.turns[0].parts;

    const reasoning = parts.filter((p) => p.content_card?.kind === "antigravity.reasoning");
    assert.equal(reasoning.length, 1);
    assert.equal(reasoning[0].content_card.semantic_role, "reasoning");
    assert.equal(reasoning[0].content_card.renderer, "markdown");
    assert.match(reasoning[0].text, /First create new-mod\.ts/);

    const diffs = parts.filter((p) => p.content_card?.kind === "antigravity.file-change");
    assert.equal(diffs.length, 2, "both successful writes produce file-change diffs");
    assert.match(diffs[0].text, /new-mod\.ts[\s\S]*new file mode 100644[\s\S]*\+export const a = 1;/);
    assert.doesNotMatch(diffs[0].text, /-export const a = 1;/, "knownFileContents must not self-overwrite");
    assert.match(diffs[1].text, /retry-mod\.ts[\s\S]*new file mode 100644[\s\S]*\+export const ok = true;/);
    assert.doesNotMatch(diffs[1].text, /-export const payload/, "failed first write must not pollute knownFileContents");

    const failedWriteTool = parts.find((p) => p.content_card?.kind === "antigravity.tool");
    assert.ok(failedWriteTool, "failed write invocation stays inspectable");
    assert.match(failedWriteTool.text, /\.\.\. \[truncated \d+ chars\]/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity keeps mid-turn SYSTEM_MESSAGE in active turn, drops unsupported MCP/task tools, and handles read_file SKILL.md", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-whitelist-sys-"));
  try {
    const transcriptPath = path.join(fixtureRoot, "transcript_full.jsonl");
    const skillPath = "/Users/test/.gemini/skills/sample/SKILL.md";
    writeFileSync(transcriptPath, [
      JSON.stringify({
        step_index: 0,
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-12-03T02:00:00Z",
        content: "<USER_REQUEST>Check issue and read sample skill</USER_REQUEST>",
      }),
      JSON.stringify({
        step_index: 1,
        source: "SYSTEM",
        type: "SYSTEM_MESSAGE",
        created_at: "2026-12-03T02:00:00Z",
        content: "[Notice] All your subagents and background tasks have been stopped due to server restart.",
      }),
      JSON.stringify({
        step_index: 2,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-12-03T02:00:01Z",
        tool_calls: [
          { id: "call-mcp-1", name: "mcp_t3-code_list_issues", args: { projectId: "p1" } },
          { id: "call-task-1", name: "manage_task", args: { Action: "status", TaskId: "t1" } },
          { id: "call-unknown-1", name: "future_t3_experimental_tool", args: { secret: "drop" } },
          { id: "call-skill-read", name: "read_file", args: { Path: skillPath } },
          { id: "call-skill-cont", name: "read_file", args: { Path: skillPath, StartLine: 100, EndLine: 150 } },
          { id: "call-test-read", name: "read_file", args: { Path: "/app/tests/sample.test.mjs", StartLine: 1, EndLine: 30 } },
          { id: "call-cmd-ok", name: "run_command", args: { CommandLine: "pnpm check", Cwd: "/app" } },
        ],
      }),
      JSON.stringify({
        step_index: 3,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:02Z",
        content: "The tool's output was truncated due to being too long. You can find the full output in a file at file:///tmp/out.txt.\n\nHere is a preview with the middle of the output truncated:\n{\"issues\":[{\"id\":1}]}",
      }),
      JSON.stringify({
        step_index: 4,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:02Z",
        content: "Task: 11111111-1111-4111-8111-111111111111/task-1 Status: RUNNING",
      }),
      JSON.stringify({
        step_index: 5,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:02Z",
        content: "{\"custom\":true}",
      }),
      JSON.stringify({
        step_index: 6,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:03Z",
        content: "Showing lines 1-5 of 150\n1: ---\n2: name: sample\n3: ---\n4: # Body",
      }),
      JSON.stringify({
        step_index: 7,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:03Z",
        content: "Showing lines 100-150 of 150\n100: ## Section 2",
      }),
      JSON.stringify({
        step_index: 8,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:03Z",
        content: "Showing lines 1-30 of 30\n1: test('demo', () => {\n2:   const s = 'The command exited with code 1.';\n3: });",
      }),
      JSON.stringify({
        step_index: 9,
        source: "MODEL",
        type: "GENERIC",
        status: "DONE",
        created_at: "2026-12-03T02:00:04Z",
        content: "Command exited with code 0.\n\nNo output from the command.",
      }),
      JSON.stringify({
        step_index: 10,
        source: "SYSTEM",
        type: "SYSTEM_MESSAGE",
        created_at: "2026-12-03T02:00:04Z",
        content: "[Message] Task id \"task-2\" finished.",
      }),
      JSON.stringify({
        step_index: 11,
        source: "MODEL",
        type: "PLANNER_RESPONSE",
        status: "DONE",
        created_at: "2026-12-03T02:00:05Z",
        content: "All checks completed.",
      }),
    ].join("\n"));

    const session = readFixtureSession(transcriptPath);
    assert.equal(session.turns.length, 1, "mid-turn SYSTEM_MESSAGE injections must stay inside turn 0");
    assert.equal(session.turns[0].user_text, "Check issue and read sample skill");

    const parts = session.turns[0].parts;
    assert.equal(parts.some((p) => p.content_card?.kind === "antigravity.result"), false, "no leaked MCP, task, unknown, or read_file result cards");
    assert.equal(parts.some((p) => /mcp_t3-code|manage_task|future_t3_experimental_tool/.test(String(p.text ?? ""))), false);
    assert.equal(parts.filter((p) => p.content_card?.kind === "antigravity.skill-content").length, 1);
    assert.ok(parts.some((p) => p.content_card?.kind === "antigravity.ambient" && p.text.includes("SKILL.md#L100-150")));
    assert.ok(parts.some((p) => p.content_card?.kind === "antigravity.command" && p.command === "pnpm check" && p.exit_code === 0));
    assert.ok(parts.some((p) => p.content_card?.kind === "antigravity.answer" && p.text === "All checks completed."));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity SQLite .db parser decodes step_type 15 thinking and step_type 132 write_file/run_command/error results", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-sqlite-132-"));
  try {
    const convDir = path.join(fixtureRoot, "antigravity-acp", "conversations");
    mkdirSync(convDir, { recursive: true });
    const dbPath = path.join(convDir, "44444444-4444-4444-8444-444444444444.db");

    const varint = (value) => {
      let n = BigInt(value);
      const bytes = [];
      do {
        let byte = Number(n & 0x7fn);
        n >>= 7n;
        if (n > 0n) byte |= 0x80;
        bytes.push(byte);
      } while (n > 0n);
      return Buffer.from(bytes);
    };
    const fieldBytes = (fieldNum, bufOrStr) => {
      const payload = Buffer.isBuffer(bufOrStr) ? bufOrStr : Buffer.from(String(bufOrStr), "utf8");
      return Buffer.concat([varint((fieldNum << 3) | 2), varint(payload.length), payload]);
    };
    const fieldVarint = (fieldNum, value) => Buffer.concat([varint(fieldNum << 3), varint(value)]);

    const step14 = fieldBytes(19, fieldBytes(2, "Write sqlite diff and run command"));
    const tcWrite = Buffer.concat([
      fieldBytes(1, "call-db-write"),
      fieldBytes(2, "write_file"),
      fieldBytes(3, JSON.stringify({ TargetFile: "/app/db-out.ts", CodeContent: "export const db = 1;\n" })),
    ]);
    const tcMcp = Buffer.concat([
      fieldBytes(1, "call-db-mcp"),
      fieldBytes(2, "mcp_t3-code_read_issue"),
      fieldBytes(3, JSON.stringify({ key: "1" })),
    ]);
    const tcReadMissing = Buffer.concat([
      fieldBytes(1, "call-db-err"),
      fieldBytes(2, "read_file"),
      fieldBytes(3, JSON.stringify({ Path: "/app/missing.ts" })),
    ]);
    const step15 = fieldBytes(20, Buffer.concat([
      fieldBytes(1, "Done checking."),
      fieldBytes(3, "Inspecting SQLite proto thinking field."),
      fieldBytes(7, tcWrite),
      fieldBytes(7, tcMcp),
      fieldBytes(7, tcReadMissing),
    ]));
    const build132 = ({ statusVal = 3, callId, toolName, output = "", errorMsg = "" }) => {
      const parts = [
        fieldVarint(4, statusVal),
        fieldBytes(5, fieldBytes(4, Buffer.concat([fieldBytes(1, callId), fieldBytes(2, toolName)]))),
      ];
      if (output) parts.push(fieldBytes(140, fieldBytes(2, fieldBytes(1, output))));
      if (errorMsg) parts.push(fieldBytes(31, fieldBytes(2, errorMsg)));
      return Buffer.concat(parts);
    };

    const sWrite = build132({ callId: "call-db-write", toolName: "write_file", output: "Created file." });
    const sMcp = build132({ callId: "call-db-mcp", toolName: "mcp_t3-code_read_issue", output: "{\"issue\":1}" });
    const sReadErr = build132({ statusVal: 7, callId: "call-db-err", toolName: "read_file", errorMsg: "file does not exist" });

    spawnSync("sqlite3", [
      dbPath,
      `CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);
       INSERT INTO steps VALUES (0, 14, X'${step14.toString("hex")}');
       INSERT INTO steps VALUES (1, 15, X'${step15.toString("hex")}');
       INSERT INTO steps VALUES (2, 132, X'${sWrite.toString("hex")}');
       INSERT INTO steps VALUES (3, 132, X'${sMcp.toString("hex")}');
       INSERT INTO steps VALUES (4, 132, X'${sReadErr.toString("hex")}');`,
    ]);

    const res = runFixtureAdapter({
      method: "read_session",
      source: { location: dbPath },
      params: { session_id: "44444444-4444-4444-8444-444444444444" },
    });
    const session = res.sessions[0];
    assert.ok(session);
    const parts = session.turns[0].parts;
    assert.ok(parts.some((p) => p.content_card?.kind === "antigravity.reasoning" && p.text.includes("SQLite proto thinking")));
    assert.ok(parts.some((p) => p.content_card?.kind === "antigravity.file-change" && p.text.includes("+export const db = 1;")));
    assert.equal(parts.some((p) => /mcp_t3-code_read_issue|\{"issue":1\}/.test(String(p.text ?? ""))), false);
    assert.ok(parts.some((p) => p.status === "error" && String(p.text ?? "").includes("file does not exist")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity routes Background task completed through Agent Tool plane and drops independent notices", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-background-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "15000000-0000-4000-8000-000000000001";
    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "启动后台任务"),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "开始处理。" }),
        step(2, "SYSTEM", "SYSTEM_MESSAGE", { content: "Background task completed." }),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "后台任务已完成处理。" }),
      ],
    });
    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 1, "agent tool callback must be absorbed into active turn");
    const ambient = session.turns[0].parts.find((part) => /Background task completed/.test(part.text ?? ""));
    assert.ok(ambient, "background task notice must degrade into folded process card");
    assert.ok(ambient.content_card?.kind === "antigravity.ambient" || ambient.content_card?.semantic_role === "ambient");
    assert.ok(session.turns[0].parts.some((part) => /后台任务已完成处理/.test(part.text ?? "")));

    const standaloneId = "15000000-0000-4000-8000-000000000002";
    writeConversation(brainDir, standaloneId, {
      steps: [
        step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "Background task completed." }),
        step(1, "USER_EXPLICIT", "USER_INPUT", { content: "<USER_REQUEST>直接提问</USER_REQUEST>" }),
        step(2, "MODEL", "PLANNER_RESPONSE", { content: "直接回答。" }),
      ],
    });
    const standalonePath = path.join(brainDir, standaloneId, ".system_generated", "logs", "transcript_full.jsonl");
    const standalone = runFixtureAdapter({ method: "read_session", source: { location: standalonePath }, params: {} }).session;
    assert.ok(standalone);
    assert.equal(standalone.turns.length, 1, "independent 0-answer background frame must be dropped");
    assert.equal(standalone.turns[0].user_text, "直接提问");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity text budgets keep later final answers non-empty under huge prior reasoning and prompt envelopes", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-answer-floor-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "16000000-0000-4000-8000-000000000001";
    const hugeThinking = "思考".repeat(100000);
    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, `<system-reminder>${"context ".repeat(30000)}</system-reminder>\n\n第一个问题`),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "", thinking: hugeThinking }),
        step(2, "MODEL", "PLANNER_RESPONSE", { content: "", thinking: hugeThinking }),
        step(3, "MODEL", "PLANNER_RESPONSE", { content: "", thinking: hugeThinking }),
        userStep(4, "第二个问题"),
        step(5, "MODEL", "PLANNER_RESPONSE", { content: "这是后续轮次的最终回答，必须保底非空。" }),
      ],
    });
    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 2);
    const reasoningParts = session.turns[0].parts.filter(
      (part) => part.content_card?.kind === "antigravity.reasoning",
    );
    assert.ok(reasoningParts.length > 0, "prior reasoning must be preserved");
    const totalReasoningChars = reasoningParts.reduce((sum, part) => sum + (part.text?.length ?? 0), 0);
    assert.ok(
      totalReasoningChars >= 512 * 1024,
      `expected merged reasoning to exceed legacy 384 KiB session cap (capped only at 512 KiB per-part fuse), got ${totalReasoningChars}`,
    );
    const finalAnswer = session.turns[1].parts.find(
      (part) => part.role === "assistant" && part.kind === "text" && part.content_card?.kind === "antigravity.answer",
    );
    assert.ok(finalAnswer, "later answer part must exist");
    assert.match(finalAnswer.text, /后续轮次的最终回答，必须保底非空/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity absorbs mid-stream SYSTEM_MESSAGE and CONTEXT_SUMMARY into the active turn without empty system turns", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-mid-system-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "17000000-0000-4000-8000-000000000001";
    writeConversation(brainDir, mainId, {
      steps: [
        userStep(0, "第一个问题"),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "第一个回答" }),
        step(2, "SYSTEM", "SYSTEM_MESSAGE", { content: "<system_message>internal mid context</system_message>" }),
        step(3, "SYSTEM", "CONTEXT_SUMMARY", { content: "<context_summary>summary mid context</context_summary>" }),
        userStep(4, "第二个问题"),
        step(5, "MODEL", "PLANNER_RESPONSE", { content: "第二个回答" }),
      ],
    });
    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 2, "mid-stream system context must not open empty system turns");
    assert.equal(session.turns.some((turn) => turn.prompt_kind === "system"), false);
    const first = session.turns[0];
    assert.ok(first.parts.some((part) => /internal mid context/.test(part.text ?? "")),
      "SYSTEM_MESSAGE must be absorbed into active turn");
    assert.ok(first.parts.some((part) => /summary mid context/.test(part.text ?? "")),
      "CONTEXT_SUMMARY must be absorbed into active turn");
    assert.ok(first.parts.some((part) => part.role === "assistant" && /第一个回答/.test(part.text ?? "")));
    assert.equal(session.turns[1].user_text, "第二个问题");
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity drops an unanswered idle system preamble and keeps the following real human turn", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-idle-system-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "17000000-0000-4000-8000-000000000002";
    writeConversation(brainDir, mainId, {
      steps: [
        step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "idle context only" }),
        userStep(1, "真实人类问题"),
        step(2, "MODEL", "PLANNER_RESPONSE", { content: "真实回答" }),
      ],
    });
    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 1);
    assert.equal(session.turns[0].user_text, "真实人类问题");
    assert.equal(session.turns.some((turn) => turn.prompt_kind === "system"), false);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity retains standalone Background task completed turn when it triggers a substantive answer", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-bg-answer-"));
  try {
    const brainDir = path.join(fixtureRoot, "brain");
    const mainId = "17000000-0000-4000-8000-000000000003";
    writeConversation(brainDir, mainId, {
      steps: [
        step(0, "SYSTEM", "SYSTEM_MESSAGE", { content: "Background task completed." }),
        step(1, "MODEL", "PLANNER_RESPONSE", { content: "后台任务已完成，总结如下。" }),
      ],
    });
    const transcriptPath = path.join(brainDir, mainId, ".system_generated", "logs", "transcript_full.jsonl");
    const { session } = runFixtureAdapter({ method: "read_session", source: { location: transcriptPath }, params: {} });
    assert.ok(session);
    assert.equal(session.turns.length, 1);
    assert.equal(session.turns[0].prompt_kind, "system");
    assert.ok(session.turns[0].parts.some((part) => /后台任务已完成，总结如下/.test(part.text ?? "")));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity handles Windows file URIs, per-root summary caching, and schema-versioned sessionVersionToken", async () => {
  const { DatabaseSync } = await import("node:sqlite");
  const { fileUriToProjectPath } = await import("../builtin-assets/adapters/antigravity/src/lib/paths.mjs");
  const { createSummaryStore, sessionVersionToken } = await import("../builtin-assets/adapters/antigravity/src/hosts/native/discovery.mjs");

  assert.equal(fileUriToProjectPath("file:///C:/Users/dev/repo"), "C:/Users/dev/repo");
  assert.equal(fileUriToProjectPath("file://localhost/C:/Users/dev/repo%201"), "C:/Users/dev/repo 1");
  assert.equal(fileUriToProjectPath("C:\\Users\\dev\\repo"), "C:\\Users\\dev\\repo");
  assert.equal(fileUriToProjectPath("/Users/dev/repo"), "/Users/dev/repo");

  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-antigravity-stage2-"));
  try {
    const rootA = path.join(fixtureRoot, "group-a", "antigravity");
    const rootB = path.join(fixtureRoot, "group-b", "antigravity");
    mkdirSync(rootA, { recursive: true });
    mkdirSync(rootB, { recursive: true });

    const dbA = new DatabaseSync(path.join(rootA, "conversation_summaries.db"));
    dbA.exec("CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, workspace_uris TEXT); INSERT INTO conversation_summaries VALUES ('id-a', 'Title A', '[]');");
    dbA.close();
    const dbB = new DatabaseSync(path.join(rootB, "conversation_summaries.db"));
    dbB.exec("CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, workspace_uris TEXT); INSERT INTO conversation_summaries VALUES ('id-b', 'Title B', '[]');");
    dbB.close();

    const store = createSummaryStore(rootA);
    assert.equal(store.getSummaryTitle("id-a", [rootA]), "Title A");
    assert.equal(store.getSummaryTitle("id-b", [rootB]), "Title B");

    const filePath = path.join(rootA, "transcript_full.jsonl");
    writeFileSync(filePath, "{}\n");
    const token = sessionVersionToken(filePath, "id-a");
    assert.match(token, /^[0-9a-f]{64}$/);
    const missingToken = sessionVersionToken(null, "fallback-1");
    assert.match(missingToken, /^[0-9a-f]{64}$/);
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});

test("Antigravity decodeProto handles 64-bit varints, Uint8Array input, wire types 0/1/2/5, and truncated bounds safely", async () => {
  const { decodeProto } = await import("../builtin-assets/adapters/antigravity/src/raw/sqlite-proto-parser.mjs");

  const encodeVarint = (big) => {
    const out = [];
    let v = BigInt(big);
    while (v >= 0x80n) {
      out.push(Number((v & 0x7fn) | 0x80n));
      v >>= 7n;
    }
    out.push(Number(v));
    return out;
  };

  const payload = Buffer.from([
    // field 1, wireType 0 (64-bit varint > 2^32)
    ...encodeVarint((1n << 3n) | 0n),
    ...encodeVarint(0x1_0000_0005n),
    // field 2, wireType 1 (fixed64, skipped)
    ...encodeVarint((2n << 3n) | 1n),
    1, 2, 3, 4, 5, 6, 7, 8,
    // field 3, wireType 2 (bytes "hi")
    ...encodeVarint((3n << 3n) | 2n),
    2, 0x68, 0x69,
    // field 4, wireType 5 (fixed32, skipped)
    ...encodeVarint((4n << 3n) | 5n),
    1, 2, 3, 4,
    // field 5, wireType 2 with out-of-bounds length 99
    ...encodeVarint((5n << 3n) | 2n),
    99, 0x41,
  ]);
  const view = new Uint8Array(payload.buffer, payload.byteOffset, payload.byteLength);
  const decoded = decodeProto(view);
  assert.equal(decoded[1][0].val, 0x1_0000_0005n);
  assert.equal(decoded[3][0].buf.toString("utf8"), "hi");
  assert.equal(decoded[5], undefined, "out-of-bounds length-delimited field must be ignored safely");

  const truncatedVarint = Buffer.from([...encodeVarint((1n << 3n) | 0n), 0x80]);
  assert.deepEqual(decodeProto(truncatedVarint), {});
});
