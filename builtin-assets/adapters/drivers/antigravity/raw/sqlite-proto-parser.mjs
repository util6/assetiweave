/**
 * @file Antigravity ACP SQLite step parser backed exclusively by Rust native
 * `host.sqlite` BLOB (`Uint8Array`) + `host.proto.decode(bytes)`.
 * Zero JS Protobuf wire/varint parsing, zero `hex(step_payload)` workarounds, zero node:* imports.
 */
import {
  basenameOf,
  decodeUtf8Bytes,
  isInternalExecutionPath,
  protoVarintToBigInt,
  queryAll,
  safeReadText,
} from "../lib/helpers.mjs";
import { isInternalSessionMeta, isSyntheticWorkOrderText } from "../domain/work-orders.mjs";
import { buildTurnsFromSteps } from "./transcript-parser.mjs";

function decodeFields(host, bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length === 0) return {};
  try {
    return host.proto.decode(bytes) || {};
  } catch {
    return {};
  }
}

function fieldBytes(fields, num) {
  return fields?.[String(num)]?.[0]?.bytes ?? null;
}

function fieldText(fields, num) {
  const bytes = fieldBytes(fields, num);
  return bytes ? decodeUtf8Bytes(bytes) : "";
}

function fieldVarint(fields, num) {
  return protoVarintToBigInt(fields?.[String(num)]?.[0]?.val);
}

/**
 * Lossless timestamp decoding from Protobuf field 5 -> 1 -> { 1: sec, 2: nanos }.
 * Uses BigInt arithmetic so varints above Number.MAX_SAFE_INTEGER never lose precision.
 */
export function getProtoTimestamp(host, top) {
  const f5Bytes = fieldBytes(top, 5);
  if (!f5Bytes) return null;
  const sub5 = decodeFields(host, f5Bytes);
  const f1Bytes = fieldBytes(sub5, 1);
  if (!f1Bytes) return null;
  const sub1 = decodeFields(host, f1Bytes);
  const sec = fieldVarint(sub1, 1);
  if (sec === null) return null;
  const nanos = fieldVarint(sub1, 2) ?? 0n;
  const halfMs = 500_000n;
  const millisFromNanos = nanos >= 0n
    ? (nanos + halfMs) / 1_000_000n
    : (nanos - halfMs) / 1_000_000n;
  const totalMs = sec * 1000n + millisFromNanos;
  const asNumber = Number(totalMs);
  if (!Number.isFinite(asNumber)) return null;
  try {
    return new Date(asNumber).toISOString();
  } catch {
    return null;
  }
}

export function parseSqliteSteps(host, dbPath) {
  const sql = "SELECT idx, step_type, step_payload FROM steps ORDER BY idx ASC;";
  host.progress({
    stage: "scan",
    operation: "query_sqlite_steps",
    path: `${basenameOf(dbPath)}: ${sql}`,
  });
  const rows = queryAll(host, dbPath, sql);
  const steps = [];
  for (const r of rows) {
    const rawPayload = r?.step_payload;
    if (!(rawPayload instanceof Uint8Array) || rawPayload.length === 0) continue;
    const top = decodeFields(host, rawPayload);
    const ts = getProtoTimestamp(host, top);

    if (r.step_type === 14) {
      const f19Bytes = fieldBytes(top, 19);
      let userText = "";
      if (f19Bytes) {
        const sub19 = decodeFields(host, f19Bytes);
        userText = fieldText(sub19, 2) || fieldText(sub19, 3);
      }
      if (userText) {
        steps.push({
          source: "USER_EXPLICIT",
          type: "USER_INPUT",
          content: userText,
          created_at: ts,
        });
      }
    } else if (r.step_type === 15) {
      const f20Bytes = fieldBytes(top, 20);
      if (!f20Bytes) continue;
      const sub20 = decodeFields(host, f20Bytes);
      const responseText = fieldText(sub20, 1) || fieldText(sub20, 8);
      const thinkingText = fieldText(sub20, 3);
      const toolCalls = [];
      const tcList = sub20["7"] || [];
      for (const tc of tcList) {
        if (!tc?.bytes) continue;
        const stc = decodeFields(host, tc.bytes);
        const callId = fieldText(stc, 1);
        const toolName = fieldText(stc, 2) || fieldText(stc, 9);
        const argsRaw = fieldText(stc, 3) || "{}";
        let parsedArgs = {};
        try {
          parsedArgs = JSON.parse(argsRaw);
        } catch {}
        toolCalls.push({
          id: callId,
          name: toolName,
          args: parsedArgs,
          type: "function",
          function: { name: toolName, arguments: argsRaw },
        });
      }
      if (responseText || thinkingText || toolCalls.length > 0) {
        steps.push({
          source: "MODEL",
          type: "PLANNER_RESPONSE",
          content: responseText,
          thinking: thinkingText,
          tool_calls: toolCalls,
          created_at: ts,
        });
      }
    } else if (r.step_type === 21) {
      const f28Bytes = fieldBytes(top, 28);
      const output = f28Bytes ? fieldText(decodeFields(host, f28Bytes), 21) : "";
      steps.push({
        source: "MODEL",
        type: "RUN_COMMAND",
        content: output,
        status: "DONE",
        created_at: ts,
      });
    } else if (r.step_type === 103) {
      const f116Bytes = fieldBytes(top, 116);
      let toolName = "";
      let resText = "";
      if (f116Bytes) {
        const sub116 = decodeFields(host, f116Bytes);
        toolName = fieldText(sub116, 2);
        const resBytes = fieldBytes(sub116, 4);
        if (resBytes) {
          const subRes = decodeFields(host, resBytes);
          const resSub2Bytes = fieldBytes(subRes, 2);
          if (resSub2Bytes) {
            resText = fieldText(decodeFields(host, resSub2Bytes), 2);
          }
        }
      }
      let type = "GENERIC";
      if (toolName === "view_file") type = "VIEW_FILE";
      else if (toolName === "grep_search") type = "GREP_SEARCH";
      else if (toolName === "list_dir") type = "LIST_DIRECTORY";
      else if (toolName.includes("file") || toolName.includes("patch") || toolName.includes("edit") || toolName.includes("write")) type = "CODE_ACTION";
      steps.push({
        source: "MODEL",
        type,
        content: resText,
        status: "DONE",
        created_at: ts,
      });
    } else if (r.step_type === 7) {
      const f13Bytes = fieldBytes(top, 13);
      const sub13 = f13Bytes ? decodeFields(host, f13Bytes) : {};
      const matches = sub13["4"] || [];
      const lines = [];
      for (const m of matches) {
        if (!m?.bytes) continue;
        const sm = decodeFields(host, m.bytes);
        const file = fieldText(sm, 1);
        const lineNoBig = fieldVarint(sm, 2);
        const lineNo = lineNoBig !== null ? String(lineNoBig) : "";
        const content = fieldText(sm, 3);
        if (file || content) lines.push(`${file}:${lineNo}:${content}`);
      }
      steps.push({
        source: "MODEL",
        type: "GREP_SEARCH",
        content: lines.join("\n"),
        status: "DONE",
        created_at: ts,
      });
    } else if (r.step_type === 132) {
      const statusVal = fieldVarint(top, 4);
      const f5Bytes = fieldBytes(top, 5);
      const f5 = f5Bytes ? decodeFields(host, f5Bytes) : {};
      const f5Sub4Bytes = fieldBytes(f5, 4);
      const f5Sub4 = f5Sub4Bytes ? decodeFields(host, f5Sub4Bytes) : {};
      const callId = fieldText(f5Sub4, 1);
      const toolName = fieldText(f5Sub4, 2);
      const f31Bytes = fieldBytes(top, 31);
      const f31 = f31Bytes ? decodeFields(host, f31Bytes) : {};
      const errorMsg = fieldText(f31, 2) || fieldText(f31, 3) || fieldText(f31, 1);
      const f140Bytes = fieldBytes(top, 140);
      const f140 = f140Bytes ? decodeFields(host, f140Bytes) : {};
      const f140Sub2Bytes = fieldBytes(f140, 2);
      const f140Sub2 = f140Sub2Bytes ? decodeFields(host, f140Sub2Bytes) : {};
      const output = fieldText(f140Sub2, 1);
      const isError = Boolean(errorMsg) || (statusVal !== null && statusVal !== 3n && statusVal !== 4n);
      const status = isError ? "ERROR" : (statusVal === 4n ? "CANCELLED" : "DONE");
      let type = "GENERIC";
      if (isError) type = "ERROR_MESSAGE";
      else if (toolName === "run_command") type = "RUN_COMMAND";
      else if (toolName === "read_file" || toolName === "view_file") type = "VIEW_FILE";
      else if (toolName === "grep_search") type = "GREP_SEARCH";
      else if (toolName === "list_dir" || toolName === "list_directory") type = "LIST_DIRECTORY";
      else if (/write|replace|edit|patch|delete_file|move_file/i.test(toolName)) type = "CODE_ACTION";
      steps.push({
        source: "MODEL",
        type,
        call_id: callId || null,
        tool_name: toolName || null,
        content: output || errorMsg,
        ...(errorMsg ? { error: errorMsg } : {}),
        status,
        created_at: ts,
      });
    } else if (r.step_type === 17) {
      const errorStr = decodeUtf8Bytes(rawPayload);
      steps.push({
        source: "MODEL",
        type: "ERROR_MESSAGE",
        content: errorStr,
        status: "ERROR",
        created_at: ts,
      });
    }
  }
  return steps;
}

export function parseSqliteDb(host, dbPath, options = {}) {
  const metaPath = dbPath.replace(/\.db$/, ".meta");
  if (isInternalSessionMeta(host, metaPath)) {
    return { turns: [], projectPath: null };
  }
  let metaProjectPath = null;
  const metaRaw = safeReadText(host, metaPath);
  if (metaRaw) {
    try {
      const meta = JSON.parse(metaRaw);
      if (meta.cwd && typeof meta.cwd === "string") {
        if (isInternalExecutionPath(host, meta.cwd)) {
          return { turns: [], projectPath: null };
        }
        metaProjectPath = meta.cwd;
      }
    } catch {}
  }
  const steps = parseSqliteSteps(host, dbPath);
  const { turns, projectPath } = buildTurnsFromSteps(host, steps, options);
  if (turns.length > 0 && isSyntheticWorkOrderText(turns[0]?.user_text)) {
    return { turns: [], projectPath: null };
  }
  const finalProjectPath = metaProjectPath || projectPath;
  if (!options?.allowInternalExecution && isInternalExecutionPath(host, finalProjectPath)) {
    return { turns: [], projectPath: null };
  }
  return { turns, projectPath: finalProjectPath };
}
