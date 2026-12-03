import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { emitProgress } from "../lib/protocol.mjs";
import { isInternalExecutionPath } from "../lib/paths.mjs";
import { queryAll } from "../lib/sqlite.mjs";
import { isInternalSessionMeta, isSyntheticWorkOrderText } from "../domain/work-orders.mjs";
import { buildTurnsFromSteps } from "./transcript-parser.mjs";

export function decodeProto(buf) {
  if (!buf || !Buffer.isBuffer(buf)) return {};
  let pos = 0;
  const fields = {};
  while (pos < buf.length) {
    let key = 0, shift = 0;
    while (pos < buf.length) {
      const b = buf[pos++];
      key |= (b & 0x7f) << shift;
      if (!(b & 0x80)) break;
      shift += 7;
    }
    const fieldNum = key >> 3;
    const wireType = key & 0x07;
    if (wireType === 0) {
      let val = 0n, vShift = 0n;
      while (pos < buf.length) {
        const b = BigInt(buf[pos++]);
        val |= (b & 0x7fn) << vShift;
        if (!(b & 0x80n)) break;
        vShift += 7n;
      }
      fields[fieldNum] = fields[fieldNum] || [];
      fields[fieldNum].push({ type: "varint", val });
    } else if (wireType === 2) {
      let len = 0, lShift = 0;
      while (pos < buf.length) {
        const b = buf[pos++];
        len |= (b & 0x7f) << lShift;
        if (!(b & 0x80)) break;
        lShift += 7;
      }
      const slice = buf.subarray(pos, pos + len);
      pos += len;
      fields[fieldNum] = fields[fieldNum] || [];
      fields[fieldNum].push({ type: "bytes", len, buf: slice });
    } else if (wireType === 1) {
      pos += 8;
    } else if (wireType === 5) {
      pos += 4;
    } else {
      break;
    }
  }
  return fields;
}

export function getProtoTimestamp(top) {
  const f5 = top[5]?.[0];
  if (!f5) return null;
  const sub5 = decodeProto(f5.buf);
  const f1 = sub5[1]?.[0];
  if (!f1) return null;
  const sub1 = decodeProto(f1.buf);
  const sec = sub1[1]?.[0]?.val;
  const nanos = sub1[2]?.[0]?.val || 0n;
  if (sec != null) {
    return new Date(Number(sec) * 1000 + Math.round(Number(nanos) / 1e6)).toISOString();
  }
  return null;
}

export function parseSqliteSteps(dbPath) {
  emitProgress({
    stage: "scan",
    operation: "query_sqlite_steps",
    path: `${path.basename(dbPath)}: SELECT idx, step_type, hex(step_payload) FROM steps`,
  });
  const rows = queryAll(
    dbPath,
    "SELECT idx, step_type, hex(step_payload) as hex_payload FROM steps ORDER BY idx ASC;",
    [],
    { maxBuffer: 100 * 1024 * 1024 },
  );
  const steps = [];
  for (const r of rows) {
    if (!r.hex_payload) continue;
    const buf = Buffer.from(r.hex_payload, "hex");
    const top = decodeProto(buf);
    const ts = getProtoTimestamp(top);

    if (r.step_type === 14) {
      const f19 = top[19]?.[0];
      let userText = "";
      if (f19) {
        const sub19 = decodeProto(f19.buf);
        userText = sub19[2]?.[0]?.buf?.toString("utf8") || sub19[3]?.[0]?.buf?.toString("utf8") || "";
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
      const f20 = top[20]?.[0];
      if (!f20) continue;
      const sub20 = decodeProto(f20.buf);
      const textBuf = sub20[1]?.[0]?.buf || sub20[8]?.[0]?.buf;
      const responseText = textBuf ? textBuf.toString("utf8") : "";
      const thinkingText = sub20[3]?.[0]?.buf ? sub20[3][0].buf.toString("utf8") : "";
      const toolCalls = [];
      const tcList = sub20[7] || [];
      for (const tc of tcList) {
        const stc = decodeProto(tc.buf);
        const callId = stc[1]?.[0]?.buf?.toString("utf8") || "";
        const toolName = stc[2]?.[0]?.buf?.toString("utf8") || stc[9]?.[0]?.buf?.toString("utf8") || "";
        const argsRaw = stc[3]?.[0]?.buf?.toString("utf8") || "{}";
        let parsedArgs = {};
        try { parsedArgs = JSON.parse(argsRaw); } catch {}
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
      const f28 = top[28]?.[0];
      let output = "";
      if (f28) {
        const sub28 = decodeProto(f28.buf);
        output = sub28[21]?.[0]?.buf?.toString("utf8") || "";
      }
      steps.push({
        source: "MODEL",
        type: "RUN_COMMAND",
        content: output,
        status: "DONE",
        created_at: ts,
      });
    } else if (r.step_type === 103) {
      const f116 = top[116]?.[0];
      let toolName = "";
      let resText = "";
      if (f116) {
        const sub116 = decodeProto(f116.buf);
        toolName = sub116[2]?.[0]?.buf?.toString("utf8") || "";
        const resRaw = sub116[4]?.[0];
        if (resRaw) {
          const subRes = decodeProto(resRaw.buf);
          const resSub2 = subRes[2]?.[0];
          if (resSub2) {
            const subResSub2 = decodeProto(resSub2.buf);
            resText = subResSub2[2]?.[0]?.buf?.toString("utf8") || "";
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
      const sub13 = decodeProto(top[13]?.[0]?.buf);
      const matches = sub13[4] || [];
      const lines = [];
      for (const m of matches) {
        const sm = decodeProto(m.buf);
        const file = sm[1]?.[0]?.buf?.toString("utf8") || "";
        const lineNo = sm[2]?.[0]?.val != null ? String(sm[2][0].val) : "";
        const content = sm[3]?.[0]?.buf?.toString("utf8") || "";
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
      const statusVal = top[4]?.[0]?.val;
      const f5 = top[5]?.[0] ? decodeProto(top[5][0].buf) : {};
      const f5Sub4 = f5[4]?.[0] ? decodeProto(f5[4][0].buf) : {};
      const callId = f5Sub4[1]?.[0]?.buf?.toString("utf8") || "";
      const toolName = f5Sub4[2]?.[0]?.buf?.toString("utf8") || "";
      const f31 = top[31]?.[0] ? decodeProto(top[31][0].buf) : {};
      const errorMsg = (
        f31[2]?.[0]?.buf
        || f31[3]?.[0]?.buf
        || f31[1]?.[0]?.buf
      )?.toString("utf8") || "";
      const f140 = top[140]?.[0] ? decodeProto(top[140][0].buf) : {};
      const f140Sub2 = f140[2]?.[0] ? decodeProto(f140[2][0].buf) : {};
      const output = f140Sub2[1]?.[0]?.buf?.toString("utf8") || "";
      const isError = Boolean(errorMsg) || (statusVal != null && statusVal !== 3n && statusVal !== 4n);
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
      const errorStr = buf.toString("utf8");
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

export function parseSqliteDb(dbPath, options = {}) {
  const metaPath = dbPath.replace(/\.db$/, ".meta");
  if (isInternalSessionMeta(metaPath)) {
    return { turns: [], projectPath: null };
  }
  let metaProjectPath = null;
  try {
    if (existsSync(metaPath)) {
      const meta = JSON.parse(readFileSync(metaPath, "utf8"));
      if (meta.cwd && typeof meta.cwd === "string") {
        if (isInternalExecutionPath(meta.cwd)) {
          return { turns: [], projectPath: null };
        }
        metaProjectPath = meta.cwd;
      }
    }
  } catch {}
  const steps = parseSqliteSteps(dbPath);
  const { turns, projectPath } = buildTurnsFromSteps(steps, options);
  if (turns.length > 0 && isSyntheticWorkOrderText(turns[0]?.user_text)) {
    return { turns: [], projectPath: null };
  }
  const finalProjectPath = metaProjectPath || projectPath;
  if (!options?.allowInternalExecution && isInternalExecutionPath(finalProjectPath)) {
    return { turns: [], projectPath: null };
  }
  return { turns, projectPath: finalProjectPath };
}
