import { collectJavascriptStringFields, parseJsonValue } from "../lib/json-text.mjs";
import { toolNameFromPayload } from "./payload-fields.mjs";

export const LOW_SIGNAL_CONTROL_TOOLS = new Set([
  "wait",
  "write_stdin",
  "create_goal",
  "get_goal",
  "list_goals",
]);

/** 判断是否为低信号控制性质的工具调用 (如 `wait`、`write_stdin`、`create_goal`、`get_goal`) */
export function isLowSignalControlTool(payload) {
  const name = String(toolNameFromPayload(payload) ?? "").trim().toLowerCase();
  return LOW_SIGNAL_CONTROL_TOOLS.has(name);
}

export function compactSandboxSnippet(raw) {
  const trimmed = String(raw ?? "").trim();
  if (!trimmed) return "";
  const lines = trimmed
    .split(/\r?\n/)
    .map((line) => line.trimEnd())
    .filter((line) => line.trim() && !line.trim().startsWith("//"));
  if (lines.length === 0) return "";
  const joined = lines.join("\n").trim();
  return joined.length > 4000 ? `${joined.slice(0, 3997)}...` : joined;
}

export function extractExecSandboxAction(payload) {
  const type = String(payload?.type ?? "").toLowerCase();
  const toolName = String(toolNameFromPayload(payload) ?? "").trim().toLowerCase();
  if (type !== "custom_tool_call" && toolName !== "exec") return null;
  const rawInput = typeof payload?.input === "string"
    ? payload.input
    : typeof payload?.arguments === "string"
      ? payload.arguments
      : "";
  const source = rawInput.trim();
  if (!source) return { kind: "drop" };

  if (/\btools\.web__run\s*\(/i.test(source)) {
    const queries = collectJavascriptStringFields(source, ["q", "query"]);
    if (queries.length > 0) {
      return {
        kind: "ambient",
        executionKind: "search",
        lines: queries.map((q) => `Search "${q}"`),
      };
    }
    const urls = collectJavascriptStringFields(source, ["url", "open_url"]);
    if (urls.length > 0) {
      return {
        kind: "ambient",
        executionKind: "read",
        lines: urls.map((u) => `Fetch ${u}`),
      };
    }
  }

  const hasWriteStdinOnly = /\btools\.(?:write_stdin|wait)\s*\(/i.test(source)
    && !/\btools\.(?!write_stdin\b|wait\b)[a-zA-Z0-9_]+\s*\(/.test(source);
  if (hasWriteStdinOnly) {
    return { kind: "drop" };
  }

  const cmds = collectJavascriptStringFields(source, ["command", "cmd", "shell_command"]);
  if (cmds.length > 0) {
    return {
      kind: "command",
      command: cmds.join("\n"),
      label: toolName || "exec",
    };
  }

  const snippet = compactSandboxSnippet(source);
  if (!snippet) return { kind: "drop" };
  return {
    kind: "command",
    command: snippet,
    label: toolName || "exec",
  };
}

/** 判断是否为 update_plan 任务列表工具调用 */
export function isPlanTool(payload) {
  const name = String(toolNameFromPayload(payload) ?? payload?.name ?? "").toLowerCase();
  const type = String(payload?.type ?? "").toLowerCase();
  return name === "update_plan" || type === "update_plan";
}

/** 解析 update_plan 的参数对象 */
export function parsePlanArguments(payload) {
  const raw = payload?.arguments ?? payload?.input ?? payload?.params;
  if (raw && typeof raw === "object" && !Array.isArray(raw)) {
    return raw;
  }
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    const parsed = parseJsonValue(trimmed);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return parsed;
    }
    const match = trimmed.match(/update_plan\s*\(\s*(\{[\s\S]*\})\s*\)/);
    if (match) {
      const codeJson = parseJsonValue(match[1]);
      if (codeJson && typeof codeJson === "object") return codeJson;
    }
  }
  if (Array.isArray(payload?.plan)) {
    return { explanation: payload.explanation, plan: payload.plan };
  }
  return null;
}

/** 将任务列表与阶段说明格式化为精美的 Markdown 文本 */
export function formatPlanMarkdown(data) {
  if (!data || typeof data !== "object") return "";
  const explanation = typeof data.explanation === "string" ? data.explanation.trim() : "";
  const plan = Array.isArray(data.plan) ? data.plan : [];

  const sections = [];
  if (explanation) {
    sections.push(`> 📌 **阶段目标**：${explanation}`);
  }

  if (plan.length > 0) {
    const items = plan.map((item) => {
      const step = typeof item === "string" ? item : String(item?.step ?? item?.title ?? item?.name ?? "").trim();
      const status = typeof item === "object" ? String(item?.status ?? "").toLowerCase() : "";
      if (status === "completed" || status === "complete" || status === "done") {
        return `- [x] ✅ ${step}`;
      } else if (status === "in_progress" || status === "running" || status === "active") {
        return `- [ ] 🔄 **${step}** *(进行中)*`;
      } else {
        return `- [ ] ⏳ ${step}`;
      }
    });
    sections.push(items.join("\n"));
  } else if (!explanation) {
    sections.push("*(任务列表已初始化)*");
  }

  return sections.join("\n\n").trim();
}

/** 提取 update_plan 的步骤标题集合、完成计数与简洁摘要标签 */
export function extractPlanMetadata(data) {
  const plan = Array.isArray(data?.plan) ? data.plan : [];
  const stepTitles = [];
  let doneCount = 0;
  let activeTitle = null;
  let firstPending = null;
  let lastDone = null;

  for (const item of plan) {
    const title = typeof item === "string"
      ? item.trim()
      : String(item?.step ?? item?.title ?? item?.name ?? "").trim();
    if (title) stepTitles.push(title);
    const status = typeof item === "object" ? String(item?.status ?? "").toLowerCase() : "";
    if (status === "completed" || status === "complete" || status === "done") {
      doneCount += 1;
      if (title) lastDone = title;
    } else if ((status === "in_progress" || status === "running" || status === "active") && !activeTitle && title) {
      activeTitle = title;
    } else if (!firstPending && title) {
      firstPending = title;
    }
  }

  const totalCount = plan.length;
  const focus = activeTitle || firstPending || lastDone || "";
  const commandLabel = totalCount > 0
    ? `任务 ${doneCount}/${totalCount}${focus ? ` · ${focus}` : ""}`
    : "任务清单";
  return { stepTitles, doneCount, totalCount, commandLabel };
}

/** 判断 JSON Payload 事件类型是否属于工具执行或 Tool 调用的相关事件 */
export function isToolEvent(payload) {
  const type = String(payload?.type ?? "");
  return (
    type.includes("tool") ||
    type.includes("function") ||
    type.includes("exec") ||
    type.includes("shell") ||
    type === "patch" ||
    payload?.tool_use_id != null ||
    payload?.toolUseID != null ||
    payload?.call_id != null ||
    payload?.callID != null ||
    payload?.tool_name != null ||
    payload?.toolName != null
  );
}
