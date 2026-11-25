import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");
const adapterPath = path.join(repositoryRoot, "builtin-assets/adapters/antigravity/adapter.mjs");

function runAdapter(request, { homeDir = null, env = {} } = {}) {
  const result = spawnSync(process.execPath, [adapterPath], {
    input: JSON.stringify(request),
    encoding: "utf8",
    env: {
      ...process.env,
      ...(homeDir ? { HOME: homeDir } : {}),
      ...env,
    },
  });
  assert.equal(result.status, 0, `adapter failed: ${result.stderr || result.stdout}`);
  return result.stdout
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

function createAionUiDb(dbPath) {
  mkdirSync(path.dirname(dbPath), { recursive: true });
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE conversations (
      id TEXT PRIMARY KEY NOT NULL,
      user_id TEXT NOT NULL DEFAULT 'u1',
      name TEXT NOT NULL,
      type TEXT NOT NULL,
      extra TEXT NOT NULL DEFAULT '{}',
      model TEXT,
      status TEXT NOT NULL DEFAULT 'finished',
      created_at INTEGER NOT NULL,
      updated_at INTEGER NOT NULL,
      project_id TEXT,
      folder_id TEXT,
      name_source TEXT
    );
    CREATE TABLE acp_session (
      conversation_id TEXT PRIMARY KEY,
      agent_source TEXT NOT NULL DEFAULT 'builtin',
      agent_id TEXT NOT NULL,
      session_id TEXT,
      session_status TEXT NOT NULL DEFAULT 'idle',
      last_active_at INTEGER
    );
    CREATE TABLE projects (
      project_id TEXT PRIMARY KEY NOT NULL,
      name TEXT NOT NULL,
      kind TEXT NOT NULL
    );
    CREATE TABLE project_explorer (
      project_id TEXT NOT NULL,
      folder_id TEXT NOT NULL,
      role TEXT NOT NULL
    );
    CREATE TABLE folders (
      folder_id TEXT PRIMARY KEY NOT NULL,
      resource_uri TEXT NOT NULL
    );
    CREATE TABLE teams (
      id TEXT PRIMARY KEY NOT NULL,
      workspace TEXT NOT NULL
    );
  `);
  return db;
}

function writeCliTranscript(homeDir, sessionId, steps) {
  const logsDir = path.join(homeDir, ".gemini", "antigravity-cli", "brain", sessionId, ".system_generated", "logs");
  mkdirSync(logsDir, { recursive: true });
  const filePath = path.join(logsDir, "transcript_full.jsonl");
  writeFileSync(filePath, steps.map((s) => JSON.stringify(s)).join("\n"));
  return filePath;
}

test("AionUi overlay: enriches native CLI sessions in-place with zero duplicates, filters temp workspaces, and strips Team Governance prefix", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-aionui-overlay-"));
  try {
    const dbPath = path.join(sandbox, ".aionui", "aionui-backend.db");
    const db = createAionUiDb(dbPath);

    const normalUuid = "11111111-aaaa-4111-8111-111111111111";
    const tempUuid = "22222222-bbbb-4222-8222-222222222222";
    const teamUuid = "33333333-cccc-4333-8333-333333333333";
    const plainCliUuid = "44444444-dddd-4444-8444-444444444444";

    const realProject = path.join(sandbox, "code-space", "real-project");
    const tempWorkspace = path.join(sandbox, ".aionui", "conversations", "users", "u1", "antigravity-temp-tempconv");
    mkdirSync(realProject, { recursive: true });

    db.prepare("INSERT INTO projects (project_id, name, kind) VALUES (?, ?, ?)").run("proj-real", "real-project", "standard");
    db.prepare("INSERT INTO projects (project_id, name, kind) VALUES (?, ?, ?)").run("proj-temp", "antigravity-temp-tempconv", "temp");
    db.prepare("INSERT INTO folders (folder_id, resource_uri) VALUES (?, ?)").run("fold-real", `file://${realProject}`);
    db.prepare("INSERT INTO folders (folder_id, resource_uri) VALUES (?, ?)").run("fold-temp", `file://${tempWorkspace}`);
    db.prepare("INSERT INTO project_explorer (project_id, folder_id, role) VALUES (?, ?, 'workspace')").run("proj-real", "fold-real");
    db.prepare("INSERT INTO project_explorer (project_id, folder_id, role) VALUES (?, ?, 'workspace')").run("proj-temp", "fold-temp");
    db.prepare("INSERT INTO teams (id, workspace) VALUES (?, ?)").run("team-1", realProject);

    // 1) Normal AionUi session with custom title + real project
    db.prepare("INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES (?, ?, 'antigravity', ?, 1000, 2000, 'proj-real', 'fold-real', 'user')")
      .run("conv-norm", "Custom AionUi Title", JSON.stringify({ backend: "antigravity", workspace: realProject }));
    db.prepare("INSERT INTO acp_session (conversation_id, agent_id, session_id, last_active_at) VALUES (?, 'a9f3c21e', ?, 2000)")
      .run("conv-norm", normalUuid);

    // 2) Temp pseudo-workspace AionUi session
    db.prepare("INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES (?, ?, 'antigravity', ?, 1000, 3000, 'proj-temp', 'fold-temp', null)")
      .run("conv-temp", "Quick Question", JSON.stringify({ backend: "antigravity", workspace: tempWorkspace }));
    db.prepare("INSERT INTO acp_session (conversation_id, agent_id, session_id, last_active_at) VALUES (?, 'a9f3c21e', ?, 3000)")
      .run("conv-temp", tempUuid);

    // 3) Team teammate AionUi session
    db.prepare("INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES (?, ?, 'antigravity', ?, 1000, 4000, 'proj-real', 'fold-real', null)")
      .run("conv-team", "Antigravity", JSON.stringify({ backend: "antigravity", teamId: "team-1", role: "teammate", workspace: realProject }));
    db.prepare("INSERT INTO acp_session (conversation_id, agent_id, session_id, last_active_at) VALUES (?, 'a9f3c21e', ?, 4000)")
      .run("conv-team", teamUuid);

    // 4) Non-antigravity extra.backend row even with conv.type = 'antigravity' MUST be ignored
    const codexMaskedUuid = "66666666-ffff-4666-8666-666666666666";
    db.prepare("INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES (?, ?, 'antigravity', ?, 1000, 5000, 'proj-real', 'fold-real', 'user')")
      .run("conv-codex-masked", "Codex Masked Title", JSON.stringify({ backend: "codex", workspace: realProject }));
    db.prepare("INSERT INTO acp_session (conversation_id, agent_id, session_id, last_active_at) VALUES (?, 'codex-1', ?, 5000)")
      .run("conv-codex-masked", codexMaskedUuid);

    db.close();

    writeCliTranscript(sandbox, normalUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Original raw question</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Normal reply" },
    ]);
    writeCliTranscript(sandbox, tempUuid, [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-25T01:00:00Z",
        content: `<USER_REQUEST>hi\nActive Workspaces:\n- ${tempWorkspace}</USER_REQUEST>`,
      },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Temp reply" },
    ]);
    writeCliTranscript(sandbox, teamUuid, [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        created_at: "2026-11-25T01:00:00Z",
        content: `<USER_REQUEST>
## Team Governance

In Team mode, assistant rules define the agent's domain behavior.

# You are a Team Member
Name: Antigravity
Role: teammate

## New Messages

- From \`team_lead\` [message]: Audit the repository auth module.

## Current Task Board Summary

No tasks on the board.

You are **Antigravity** (role: teammate). Proceed with your work.
</USER_REQUEST>`,
      },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Starting auth audit" },
    ]);
    writeCliTranscript(sandbox, plainCliUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Plain CLI question</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "CLI reply" },
    ]);
    writeCliTranscript(sandbox, codexMaskedUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Native non-aionui question</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Native reply" },
    ]);

    // 1) list_sessions emits 5 unique descriptors (zero duplicates!) and uses AionUi title only for antigravity backend
    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" } }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    assert.equal(descriptors.length, 5);
    const normDesc = descriptors.find((d) => d.external_id === normalUuid);
    assert.equal(normDesc.title, "Custom AionUi Title");
    const tokenBeforeRename = normDesc.version_token;

    // 2) read_session verifies origins, real project path, temp workspace removal, and Team Governance stripping
    const readFor = (desc) => {
      const evs = runAdapter({
        method: "read_session",
        source: { kind: "live", location: "" },
        params: { session_id: desc.external_id, source_locator: desc.source_locator },
      }, { homeDir: sandbox });
      return evs.find((ev) => ev.type === "item" && ev.item?.kind === "session")?.item?.session;
    };

    const normSession = readFor(normDesc);
    assert.equal(normSession.execution_origin, "antigravity-aionui");
    assert.equal(normSession.title, "Custom AionUi Title");
    assert.equal(normSession.project_path, "~/code-space/real-project");

    const tempSession = readFor(descriptors.find((d) => d.external_id === tempUuid));
    assert.equal(tempSession.execution_origin, "antigravity-aionui");
    assert.equal(tempSession.title, "Quick Question");
    assert.equal(tempSession.project_path, null, "temp pseudo-workspace must be filtered out");

    const teamSession = readFor(descriptors.find((d) => d.external_id === teamUuid));
    assert.equal(teamSession.execution_origin, "antigravity-aionui-team");
    assert.equal(teamSession.project_path, "~/code-space/real-project");
    assert.equal(teamSession.turns[0].user_text, "- From `team_lead` [message]: Audit the repository auth module.");

    const plainSession = readFor(descriptors.find((d) => d.external_id === plainCliUuid));
    assert.equal(plainSession.execution_origin, "antigravity-cli");

    const codexMaskedDesc = descriptors.find((d) => d.external_id === codexMaskedUuid);
    assert.notEqual(codexMaskedDesc.title, "Codex Masked Title");
    const codexMaskedSession = readFor(codexMaskedDesc);
    assert.equal(codexMaskedSession.execution_origin, "antigravity-cli");

    // 3) Rename in AionUi DB updates descriptor version_token
    const dbWrite = new DatabaseSync(dbPath);
    dbWrite.prepare("UPDATE conversations SET name = ?, updated_at = 9999 WHERE id = 'conv-norm'").run("Renamed Title");
    dbWrite.close();
    const listAfterRename = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" } }, { homeDir: sandbox });
    const normDescAfter = listAfterRename
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item)
      .find((d) => d.external_id === normalUuid);
    assert.equal(normDescAfter.title, "Renamed Title");
    assert.notEqual(normDescAfter.version_token, tokenBeforeRename);

    // 4) Custom directory source MUST NOT probe ~/.aionui
    const customDir = path.join(sandbox, "custom-cli-dir");
    const customTranscript = path.join(customDir, "brain", normalUuid, ".system_generated", "logs");
    mkdirSync(customTranscript, { recursive: true });
    writeFileSync(path.join(customTranscript, "transcript_full.jsonl"), [
      JSON.stringify({ source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Raw</USER_REQUEST>" }),
      JSON.stringify({ source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Ok" }),
    ].join("\n"));
    const customRead = runAdapter({
      method: "read_session",
      source: { kind: "directory", location: customDir },
      params: { session_id: normalUuid },
    }, { homeDir: sandbox });
    const customSession = customRead.find((ev) => ev.type === "item" && ev.item?.kind === "session")?.item?.session;
    assert.notEqual(customSession.execution_origin, "antigravity-aionui");
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});

test("AionUi overlay: silently degrades when AionUi database is corrupt or incompatible", () => {
  const sandbox = mkdtempSync(path.join(tmpdir(), "ag-aionui-corrupt-"));
  try {
    const dbPath = path.join(sandbox, ".aionui", "aionui-backend.db");
    mkdirSync(path.dirname(dbPath), { recursive: true });
    writeFileSync(dbPath, "not a sqlite file");

    const cliUuid = "55555555-eeee-4555-8555-555555555555";
    writeCliTranscript(sandbox, cliUuid, [
      { source: "USER_EXPLICIT", type: "USER_INPUT", created_at: "2026-11-25T01:00:00Z", content: "<USER_REQUEST>Keep syncing</USER_REQUEST>" },
      { source: "MODEL", type: "PLANNER_RESPONSE", created_at: "2026-11-25T01:00:05Z", content: "Still works" },
    ]);

    const listEvents = runAdapter({ method: "list_sessions", source: { kind: "live", location: "" } }, { homeDir: sandbox });
    const descriptors = listEvents
      .filter((ev) => ev.type === "item" && ev.item?.kind === "session_descriptor")
      .map((ev) => ev.item);
    assert.equal(descriptors.length, 1);
    assert.equal(descriptors[0].external_id, cliUuid);
  } finally {
    rmSync(sandbox, { force: true, recursive: true });
  }
});
