import { compactJson, compactObject, contentCardMetadata, parseJson, smallMetadata } from "../lib/protocol.mjs";
import { sqliteJson, sqlString } from "../lib/sqlite.mjs";
import { collectStrings, IGNORED_PART_TYPES, nestedInt, nestedString, toolText } from "./payload-fields.mjs";
import { formatAmbientToolAction } from "../../payload-policy.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";

export function normalizedPart({
  role,
  kind,
  text = null,
  language = null,
  command = null,
  cwd = null,
  status = null,
  exit_code = null,
  command_label = null,
  source_execution_id = null,
  metadata_json = null,
  tool_name = undefined,
  content_card = undefined,
}) {
  return {
    role,
    kind,
    text,
    language,
    command,
    cwd,
    status,
    exit_code,
    command_label,
    source_execution_id,
    metadata_json,
    ...(tool_name ? { tool_name } : {}),
    ...(content_card ? { content_card } : {}),
  };
}

export function normalizeAssistantPart(data, sourceExecutionId = null) {
  const kind = String(data?.type || "text");
  if (data?.ignored === true) return [];
  if (data?.synthetic === true && kind === "text") {
    const syntheticText = typeof data?.text === "string" ? data.text.trim() : "";
    if (!syntheticText) return [];
    return [
      buildAbsorbedProtocolPart({
        adapterPrefix: "zcode",
        tag: "synthetic",
        plane: "agent_tool",
        text: syntheticText,
        metadata: { synthetic: true, source: "wire" },
      }),
    ];
  }
  if (IGNORED_PART_TYPES.has(kind)) return [];
  if (kind === "text") {
    const text = data?.text;
    if (typeof text !== "string" || !text.trim()) return [];
    return [
      normalizedPart({
        role: "assistant",
        kind: "text",
        text: text.trim(),
        metadata_json: contentCardMetadata({ type: "answer", format: "markdown" }),
      }),
    ];
  }
  if (kind === "tool" || kind === "tool-call" || kind === "tool-result") {
    const command = nestedString(data, ["command", "cmd", "shell_command"]);
    const text = toolText(data);
    const cwd = nestedString(data, ["cwd", "workdir", "working_directory", "workingDirectory"]);
    const status = nestedString(data, ["status"]);
    const exitCode = nestedInt(data, ["exit_code", "exitCode", "code"]);
    const rawLabel = nestedString(data, ["title", "label", "tool", "tool_name", "toolName"]);
    const commandLabel = rawLabel?.trim() || null;
    const rawToolName = nestedString(data, ["tool", "tool_name", "toolName"]);
    const rawStatus = String(status ?? "").trim().toLowerCase();
    const isFailed = /^(error|failed|failure|cancelled|canceled|interrupted|timeout|timed_out)$/.test(rawStatus)
      || (typeof exitCode === "number" && exitCode !== 0);
    if (kind !== "tool-result" && !isFailed && rawToolName) {
      const toolInput = (data?.state?.input && typeof data.state.input === "object" ? data.state.input : null)
        ?? (data?.input && typeof data.input === "object" ? data.input : null)
        ?? (data?.tool_input && typeof data.tool_input === "object" ? data.tool_input : null)
        ?? data;
      const ambient = formatAmbientToolAction(rawToolName, toolInput, cwd);
      if (ambient) {
        return [
          normalizedPart({
            role: "tool",
            kind: "tool",
            tool_name: rawToolName,
            text: ambient.line,
            source_execution_id: sourceExecutionId,
            content_card: {
              schema_version: 1,
              kind: "zcode.ambient",
              semantic_role: "ambient",
              renderer: "compact_action",
            },
            metadata_json: compactJson(compactObject({
              ...smallMetadata(data),
              type: "ambient",
              format: "plain",
              signal: "ambient",
              execution_kind: ambient.executionKind,
              tool_name: rawToolName,
              file_path: ambient.filePath,
              line_start: ambient.lineStart,
              line_end: ambient.lineEnd,
            })),
          }),
        ];
      }
    }
    const parts = [];
    if (command) {
      parts.push(
        normalizedPart({
          role: "tool",
          kind: "command",
          command,
          cwd,
          command_label: commandLabel,
          source_execution_id: sourceExecutionId,
          metadata_json: contentCardMetadata(
            { type: "command", cwd, command_label: commandLabel },
            smallMetadata(data),
          ),
        }),
      );
      if (text) {
        parts.push(
          normalizedPart({
            role: "tool",
            kind: "tool",
            text,
            status,
            exit_code: exitCode,
            command_label: commandLabel,
            source_execution_id: sourceExecutionId,
            metadata_json: contentCardMetadata(
              {
                type: "result",
                format: "plain",
                status,
                exit_code: exitCode,
                command_label: commandLabel,
              },
              smallMetadata(data),
            ),
          }),
        );
      }
      return parts;
    }
    if (text) {
      return [
        normalizedPart({
          role: "tool",
          kind: "tool",
          text,
          status,
          exit_code: exitCode,
          command_label: commandLabel,
          source_execution_id: sourceExecutionId,
          metadata_json: contentCardMetadata(
            {
              type: "result",
              format: "plain",
              status,
              exit_code: exitCode,
              command_label: commandLabel,
            },
            smallMetadata(data),
          ),
        }),
      ];
    }
    return [
      normalizedPart({
        role: "tool",
        kind: "tool",
        text: String(data?.tool || data?.tool_name || data?.type || "tool"),
        command_label: commandLabel,
        metadata_json: contentCardMetadata(
          { type: "tool", format: "plain", command_label: commandLabel },
          smallMetadata(data),
        ),
      }),
    ];
  }
  if (kind === "file" || kind === "patch") {
    const textFields = kind === "patch"
      ? ["patch", "diff", "text", "summary", "path", "filename", "name", "url"]
      : ["path", "filename", "name", "text", "summary", "url"];
    const text = nestedString(data, textFields);
    return [
      normalizedPart({
        role: "assistant",
        kind: "file_change",
        text,
        metadata_json: contentCardMetadata(
          { type: "file-change", format: "diff" },
          smallMetadata(data),
        ),
      }),
    ];
  }
  const textValues = [];
  collectStrings(data, textValues);
  const text = textValues.join("\n").trim();
  return text
    ? [
        normalizedPart({
          role: "assistant",
          kind: "text",
          text,
          metadata_json: contentCardMetadata({ type: "answer", format: "markdown" }),
        }),
      ]
    : [];
}

export function loadPartsByMessage(dbPath, sessionId) {
  const grouped = new Map();
  const sql = `
    SELECT id, message_id, data
    FROM part
    WHERE session_id = ${sqlString(sessionId)}
    ORDER BY time_created ASC, id ASC
  `;
  for (const row of sqliteJson(dbPath, sql)) {
    const msgId = String(row.message_id);
    const list = grouped.get(msgId) ?? [];
    const data = parseJson(row.data);
    const sourceExecutionId = nestedString(data, [
      "source_execution_id",
      "sourceExecutionId",
      "call_id",
      "callId",
      "callID",
      "execution_id",
      "executionId",
    ]) || (nestedString(data, ["command", "cmd", "shell_command"]) ? String(row.id) : null);
    list.push({ data, sourceExecutionId });
    grouped.set(msgId, list);
  }
  return grouped;
}

export function userWireFlags(parts) {
  const list = Array.isArray(parts) ? parts : [];
  const active = list.filter((part) => part?.data?.ignored !== true);
  const allIgnored = list.length > 0 && active.length === 0;
  const synthetic = active.length > 0 && active.every((part) => part?.data?.synthetic === true);
  return { ignored: allIgnored, synthetic };
}

export function userSyntheticTexts(parts) {
  return parts
    .map((part) => part.data)
    .filter((part) => part?.ignored !== true && part?.synthetic === true)
    .filter((part) => part.type === "text" && typeof part.text === "string" && part.text.trim())
    .map((part) => String(part.text).trim());
}

export function userText(parts, { includeSynthetic = false } = {}) {
  const texts = parts
    .map((part) => part.data)
    .filter((part) => part?.ignored !== true && (includeSynthetic || part?.synthetic !== true))
    .filter((part) => part.type === "text" && typeof part.text === "string" && part.text.trim())
    .map((part) => String(part.text).trim());
  return texts.join("\n\n");
}
