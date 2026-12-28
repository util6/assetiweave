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
  safeReadText,
  safeStat,
} from "../helpers.mjs";
import { isInternalSessionMeta, isSyntheticWorkOrderText } from "../work-orders.mjs";
import { buildTurnsFromSteps } from "./transcript.mjs";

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

function fieldText(host, fields, num) {
  const bytes = fieldBytes(fields, num);
  if (!bytes) return "";
  if (typeof host?.utf8?.decode === "function") return host.utf8.decode(bytes);
  return decodeUtf8Bytes(bytes);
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

const MAX_SQLITE_STEP_BLOB_BYTES = 16 * 1024 * 1024;

export function parseSqliteSteps(host, dbPath) {
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return [];
  const sql = "SELECT idx, step_type, step_payload FROM steps WHERE step_type IN (7, 14, 15, 17, 21, 103, 132) ORDER BY idx ASC;";
  host.progress({
    stage: "scan",
    operation: "query_sqlite_steps",
    path: `${basenameOf(dbPath)}: ${sql}`,
  });
  const steps = [];
  try {
    host.sqlite.forEachRow(dbPath, sql, [], (r) => {
      const rawPayload = r?.step_payload;
      if (!(rawPayload instanceof Uint8Array) || rawPayload.length === 0) return;
      if (rawPayload.length > MAX_SQLITE_STEP_BLOB_BYTES) {
        host?.warn?.(`Antigravity sqlite ${basenameOf(dbPath)} step ${r.idx} skipped oversized blob (${rawPayload.length} bytes)`);
        return;
      }
      const top = decodeFields(host, rawPayload);
      const ts = getProtoTimestamp(host, top);

      if (r.step_type === 14) {
        const f19Bytes = fieldBytes(top, 19);
        let userText = "";
        if (f19Bytes) {
          const sub19 = decodeFields(host, f19Bytes);
          userText = fieldText(host, sub19, 2) || fieldText(host, sub19, 3);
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
        if (!f20Bytes) return;
        const sub20 = decodeFields(host, f20Bytes);
        const responseText = fieldText(host, sub20, 1) || fieldText(host, sub20, 8);
        const thinkingText = fieldText(host, sub20, 3);
        const toolCalls = [];
        const tcList = sub20["7"] || [];
        for (const tc of tcList) {
          if (!tc?.bytes) continue;
          const stc = decodeFields(host, tc.bytes);
          const callId = fieldText(host, stc, 1);
          const toolName = fieldText(host, stc, 2) || fieldText(host, stc, 9);
          const argsRaw = fieldText(host, stc, 3) || "{}";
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
        const output = f28Bytes ? fieldText(host, decodeFields(host, f28Bytes), 21) : "";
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
          toolName = fieldText(host, sub116, 2);
          const resBytes = fieldBytes(sub116, 4);
          if (resBytes) {
            const subRes = decodeFields(host, resBytes);
            const resSub2Bytes = fieldBytes(subRes, 2);
            if (resSub2Bytes) {
              resText = fieldText(host, decodeFields(host, resSub2Bytes), 2);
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
          const file = fieldText(host, sm, 1);
          const lineNoBig = fieldVarint(sm, 2);
          const lineNo = lineNoBig !== null ? String(lineNoBig) : "";
          const content = fieldText(host, sm, 3);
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
        const callId = fieldText(host, f5Sub4, 1);
        const toolName = fieldText(host, f5Sub4, 2);
        const f31Bytes = fieldBytes(top, 31);
        const f31 = f31Bytes ? decodeFields(host, f31Bytes) : {};
        const errorMsg = fieldText(host, f31, 2) || fieldText(host, f31, 3) || fieldText(host, f31, 1);
        const f140Bytes = fieldBytes(top, 140);
        const f140 = f140Bytes ? decodeFields(host, f140Bytes) : {};
        const f140Sub2Bytes = fieldBytes(f140, 2);
        const f140Sub2 = f140Sub2Bytes ? decodeFields(host, f140Sub2Bytes) : {};
        const output = fieldText(host, f140Sub2, 1);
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
        const errorStr = typeof host?.utf8?.decode === "function"
          ? host.utf8.decode(rawPayload)
          : decodeUtf8Bytes(rawPayload);
        steps.push({
          source: "MODEL",
          type: "ERROR_MESSAGE",
          content: errorStr,
          status: "ERROR",
          created_at: ts,
        });
      }
    });
  } catch (err) {
    const msg = String(err?.message ?? err ?? "");
    if (msg.includes("escapes allowed roots")) {
      host?.warn?.(`Antigravity sandbox denied sqlite ${dbPath}: ${msg}`);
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
