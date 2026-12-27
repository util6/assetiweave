/**
 * @file Antigravity plan-mode checklist cards, ask_question option/answer pairing, and edit dedup.
 * Zero node:* imports.
 */
import { compactObject, metadata, parseJsonValue } from "../lib/helpers.mjs";

const PLAN_CONTROL_TOOLS = new Set(["update_steps", "exit_plan_mode", "enter_plan_mode"]);
const ENVELOPE_HEADER_RE = /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Script running with cell ID\b.*|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;

const EDIT_INVOCATION_TOOLS = new Set([
  "edit_file",
  "replace_file_content",
  "multi_replace_file_content",
  "write_to_file",
  "write_file",
  "apply_patch",
]);

export function stripEnvelopeText(value) {
  const lines = String(value ?? "").replace(/\r\n/g, "\n").split("\n");
  let cursor = 0;
  let matched = false;
  while (cursor < lines.length) {
    const line = lines[cursor].trim();
    if (ENVELOPE_HEADER_RE.test(line)) {
      matched = true;
      cursor += 1;
    } else if (matched && !line) {
      cursor += 1;
    } else {
      break;
    }
  }
  return (matched ? lines.slice(cursor).join("\n") : String(value ?? "")).trim();
}

export function isPlanControlTool(toolName) {
  return PLAN_CONTROL_TOOLS.has(String(toolName ?? "").toLowerCase());
}

export function isAskQuestionTool(toolName) {
  return String(toolName ?? "").toLowerCase() === "ask_question";
}

function normalizeStepTitle(step) {
  if (typeof step === "string") return step.trim();
  return String(step?.title ?? step?.step ?? step?.name ?? "").trim();
}

function stepStatusMarker(statusRaw) {
  const status = String(statusRaw ?? "").toLowerCase();
  if (status === "done" || status === "completed" || status === "complete") return "done";
  if (status === "in_progress" || status === "running" || status === "active") return "in_progress";
  if (status === "skipped") return "skipped";
  if (status === "failed" || status === "error") return "failed";
  return "pending";
}

export function formatUpdateStepsPart(call, executionId) {
  const steps = Array.isArray(call?.args?.steps) ? call.args.steps : [];
  let doneCount = 0;
  let activeTitle = "";
  const stepTitles = [];
  const lines = [];

  for (const step of steps) {
    const title = normalizeStepTitle(step);
    if (!title) continue;
    stepTitles.push(title);
    const kind = stepStatusMarker(typeof step === "object" ? step?.status : "pending");
    if (kind === "done") {
      doneCount += 1;
      lines.push(`- [x] ✅ ${title}`);
    } else if (kind === "in_progress") {
      if (!activeTitle) activeTitle = title;
      lines.push(`- [ ] 🔄 **${title}** *(进行中)*`);
    } else if (kind === "skipped") {
      lines.push(`- [ ] ⏭️ ~~${title}~~ *(已跳过)*`);
    } else if (kind === "failed") {
      lines.push(`- [ ] ❌ **${title}** *(失败)*`);
    } else {
      lines.push(`- [ ] ⏳ ${title}`);
    }
  }

  const totalCount = stepTitles.length;
  const sections = [];
  if (totalCount > 0) {
    const activeSuffix = activeTitle ? ` · 当前：${activeTitle}` : "";
    sections.push(`> 📋 **任务进度**：已完成 ${doneCount}/${totalCount}${activeSuffix}`);
    sections.push(lines.join("\n"));
  } else {
    sections.push("*(任务列表已初始化)*");
  }

  const commandLabel = totalCount > 0 ? `任务 ${doneCount}/${totalCount}` : "任务列表";
  return {
    role: "tool",
    kind: "tool",
    text: sections.join("\n\n"),
    language: null,
    command: null,
    cwd: null,
    status: "completed",
    exit_code: 0,
    source_execution_id: executionId,
    command_label: commandLabel,
    content_card: {
      schema_version: 1,
      kind: "antigravity.plan",
      semantic_role: "plan",
      renderer: "markdown",
    },
    metadata_json: metadata(
      compactObject({
        type: "plan",
        format: "markdown",
        status: "completed",
        exit_code: 0,
        source_execution_id: executionId,
        command_label: commandLabel,
      }),
      {
        name: "update_steps",
        tool_name: "update_steps",
        execution_kind: "plan",
        plan_source: "update_steps",
        _plan_step_titles: stepTitles,
        _plan_done_count: doneCount,
        _plan_total_count: totalCount,
      },
    ),
  };
}

function extractPlanHeading(planText) {
  const match = String(planText ?? "").match(/^#{1,3}\s+(.+)$/m);
  if (!match) return null;
  const heading = match[1].trim();
  if (!heading) return null;
  return heading.length <= 48 ? heading : `${heading.slice(0, 45).trim()}...`;
}

export function formatExitPlanModePart(call, executionId) {
  const planText = typeof call?.args?.plan === "string" ? call.args.plan.trim() : "";
  const commandLabel = extractPlanHeading(planText) ?? "规划方案";
  return {
    role: "tool",
    kind: "tool",
    text: planText || "*(规划模式已结束)*",
    language: null,
    command: null,
    cwd: null,
    status: "completed",
    exit_code: 0,
    source_execution_id: executionId,
    command_label: commandLabel,
    content_card: {
      schema_version: 1,
      kind: "antigravity.plan",
      semantic_role: "plan",
      renderer: "markdown",
    },
    metadata_json: metadata(
      compactObject({
        type: "plan",
        format: "markdown",
        status: "completed",
        exit_code: 0,
        source_execution_id: executionId,
        command_label: commandLabel,
      }),
      {
        name: "exit_plan_mode",
        tool_name: "exit_plan_mode",
        execution_kind: "plan",
        plan_source: "exit_plan_mode",
      },
    ),
  };
}

export function formatEnterPlanModePart(call, executionId) {
  const reason = typeof call?.args?.reason === "string" ? call.args.reason.trim() : "";
  const text = reason ? `> 🧭 **进入规划模式**\n\n${reason}` : "> 🧭 **进入规划模式**";
  const commandLabel = "进入规划模式";
  return {
    role: "tool",
    kind: "tool",
    text,
    language: null,
    command: null,
    cwd: null,
    status: "completed",
    exit_code: 0,
    source_execution_id: executionId,
    command_label: commandLabel,
    content_card: {
      schema_version: 1,
      kind: "antigravity.tool",
      semantic_role: "tool",
      renderer: "markdown",
    },
    metadata_json: metadata(
      compactObject({
        type: "tool",
        format: "markdown",
        status: "completed",
        exit_code: 0,
        source_execution_id: executionId,
        command_label: commandLabel,
      }),
      {
        name: "enter_plan_mode",
        tool_name: "enter_plan_mode",
        command_label: commandLabel,
      },
    ),
  };
}

export function parseAskQuestionAnswers(rawContent) {
  const cleaned = stripEnvelopeText(rawContent);
  if (!cleaned) return null;
  const lines = cleaned.split(/\r?\n/);
  const answers = new Map();
  let currentKey = null;
  let currentLines = [];

  for (const line of lines) {
    const match = line.match(/^A(\d+):\s*(.*)$/);
    if (match) {
      if (currentKey != null) {
        answers.set(currentKey, currentLines.join("\n").trim());
      }
      currentKey = Number(match[1]);
      currentLines = [match[2]];
    } else if (currentKey != null) {
      currentLines.push(line);
    }
  }
  if (currentKey != null) {
    answers.set(currentKey, currentLines.join("\n").trim());
  }
  return answers.size > 0 ? answers : null;
}

function matchSelectedOptions(options, rawAnswer) {
  const answer = String(rawAnswer ?? "").trim();
  if (!answer) return { selected: new Set(), remainder: "" };

  let remaining = answer;
  const selected = new Set();
  const indexed = options
    .map((opt, idx) => ({ idx, text: String(opt ?? "").trim() }))
    .filter((item) => item.text.length > 0)
    .sort((a, b) => b.text.length - a.text.length);

  for (const item of indexed) {
    const pos = remaining.indexOf(item.text);
    if (pos < 0) continue;
    selected.add(item.idx);
    const before = remaining.slice(0, pos);
    const after = remaining.slice(pos + item.text.length);
    remaining = `${before} ${after}`.replace(/^[\s,;]+|[\s,;]+$/g, "").replace(/\s*,\s*,\s*/g, ", ").trim();
  }
  return { selected, remainder: remaining };
}

export function formatAskQuestionMarkdown(questions, answersMap = null) {
  if (!Array.isArray(questions) || questions.length === 0) {
    return "*(向用户发起确认)*";
  }
  const blocks = [];
  questions.forEach((item, index) => {
    const qText = String(item?.question ?? "").trim() || `问题 ${index + 1}`;
    const options = Array.isArray(item?.options) ? item.options.map((o) => String(o ?? "").trim()).filter(Boolean) : [];
    const multiBadge = item?.is_multi_select ? " *(多选)*" : "";
    const lines = [`**Q${index + 1}. ${qText}**${multiBadge}`];

    const rawAnswer = answersMap?.get(index + 1) ?? null;
    const { selected, remainder } = rawAnswer != null
      ? matchSelectedOptions(options, rawAnswer)
      : { selected: new Set(), remainder: "" };

    options.forEach((opt, optIdx) => {
      if (selected.has(optIdx)) {
        lines.push(`- [x] ✅ **${opt}** *(已选)*`);
      } else {
        lines.push(`- [ ] ${opt}`);
      }
    });

    if (rawAnswer != null) {
      if (selected.size === 0) {
        lines.push(`- ✍️ **自定义回答**：${rawAnswer}`);
      } else if (remainder) {
        lines.push(`- 💬 **补充说明**：${remainder}`);
      }
    }
    blocks.push(lines.join("\n"));
  });
  return blocks.join("\n\n");
}

export function formatAskQuestionPart(call, executionId) {
  const questions = Array.isArray(call?.args?.questions) ? call.args.questions : [];
  const commandLabel = questions.length > 0 ? `问答确认 (${questions.length} 题)` : "问答确认";
  return {
    role: "tool",
    kind: "tool",
    text: formatAskQuestionMarkdown(questions, null),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: executionId,
    command_label: commandLabel,
    content_card: {
      schema_version: 1,
      kind: "antigravity.tool",
      semantic_role: "tool",
      renderer: "markdown",
    },
    metadata_json: metadata(
      compactObject({
        type: "tool",
        format: "markdown",
        source_execution_id: executionId,
        command_label: commandLabel,
      }),
      {
        name: "ask_question",
        tool_name: "ask_question",
        command_label: commandLabel,
      },
    ),
  };
}

export function applyAskQuestionResult(turn, matchedCall, rawResultContent, status) {
  if (!turn || !matchedCall || String(status ?? "").toUpperCase() === "ERROR") {
    return false;
  }
  const answersMap = parseAskQuestionAnswers(rawResultContent);
  if (!answersMap) return false;
  const targetPart = (turn.parts ?? []).find(
    (part) => part?.source_execution_id === matchedCall.executionId && part?.kind === "tool",
  );
  if (!targetPart) return false;

  const questions = Array.isArray(matchedCall.args?.questions) ? matchedCall.args.questions : [];
  targetPart.text = formatAskQuestionMarkdown(questions, answersMap);
  targetPart.status = "completed";
  targetPart.exit_code = 0;
  return true;
}

export function isAckOnlyPlanResult(toolName, rawContent, status) {
  if (String(status ?? "").toUpperCase() === "ERROR") return false;
  const name = String(toolName ?? "").toLowerCase();
  if (!isPlanControlTool(name)) return false;
  const stripped = stripEnvelopeText(rawContent);
  if (!stripped || stripped === "{}") return true;
  if (name === "update_steps") {
    return /^(?:ok|done|success|steps updated\.?)$/i.test(stripped);
  }
  if (name === "exit_plan_mode") {
    return /^(?:plan mode is off\.?|ok)$/i.test(stripped);
  }
  if (name === "enter_plan_mode") {
    return /^(?:plan mode is on\.?|ok)$/i.test(stripped);
  }
  return false;
}

function normalizedTitleSet(titles) {
  const set = new Set();
  for (const title of Array.isArray(titles) ? titles : []) {
    const clean = String(title ?? "").trim().toLowerCase();
    if (clean) set.add(clean);
  }
  return set;
}

function sharesChecklistIdentity(groupTitles, itemTitles) {
  if (groupTitles.size === 0 && itemTitles.size === 0) return true;
  if (groupTitles.size === 0 || itemTitles.size === 0) return false;
  for (const title of itemTitles) {
    if (groupTitles.has(title)) return true;
  }
  return false;
}

function updateChecklistLabel(part, meta, phaseLabel) {
  const doneCount = Number.isInteger(meta._plan_done_count) ? meta._plan_done_count : null;
  const totalCount = Number.isInteger(meta._plan_total_count) ? meta._plan_total_count : null;
  if (doneCount == null || totalCount == null || totalCount <= 0) return;
  const label = `任务 ${doneCount}/${totalCount} · ${phaseLabel}`;
  part.command_label = label;
  meta.command_label = label;
}

function stripChecklistInternalMeta(meta) {
  delete meta._plan_step_titles;
  delete meta._plan_done_count;
  delete meta._plan_total_count;
}

export function convergePlanChecklistParts(session) {
  if (!Array.isArray(session?.turns)) return;
  const groups = [];

  for (const turn of session.turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      const meta = parseJsonValue(part?.metadata_json);
      if (!meta || meta.plan_source !== "update_steps") continue;
      const itemTitles = normalizedTitleSet(meta._plan_step_titles);
      const lastGroup = groups.at(-1);
      if (lastGroup && sharesChecklistIdentity(lastGroup.titles, itemTitles)) {
        for (const t of itemTitles) lastGroup.titles.add(t);
        lastGroup.items.push({ turn, part, meta });
      } else {
        groups.push({ titles: new Set(itemTitles), items: [{ turn, part, meta }] });
      }
    }
  }

  const droppedParts = new Set();
  for (const group of groups) {
    if (group.items.length >= 2) {
      const first = group.items[0];
      const last = group.items[group.items.length - 1];
      if (first.part.text === last.part.text) {
        for (let i = 1; i < group.items.length; i += 1) {
          droppedParts.add(group.items[i].part);
        }
      } else {
        for (let i = 1; i < group.items.length - 1; i += 1) {
          droppedParts.add(group.items[i].part);
        }
        updateChecklistLabel(first.part, first.meta, "起始");
        const isAllDone = Number.isInteger(last.meta._plan_total_count)
          && last.meta._plan_total_count > 0
          && last.meta._plan_done_count === last.meta._plan_total_count;
        updateChecklistLabel(last.part, last.meta, isAllDone ? "完成" : "最终");
      }
    }
    for (const item of group.items) {
      stripChecklistInternalMeta(item.meta);
      item.part.metadata_json = Object.keys(item.meta).length > 0 ? JSON.stringify(item.meta) : null;
    }
  }

  if (droppedParts.size === 0) return;
  for (const turn of session.turns) {
    if (Array.isArray(turn?.parts)) {
      turn.parts = turn.parts.filter((part) => !droppedParts.has(part));
    }
  }
}

function partExecutionId(part) {
  if (typeof part?.source_execution_id === "string" && part.source_execution_id.trim()) {
    return part.source_execution_id.trim();
  }
  const meta = parseJsonValue(part?.metadata_json);
  const candidate = meta?.source_execution_id ?? meta?.content_card?.source_execution_id;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : null;
}

function isFileChangePart(part) {
  if (!part || typeof part !== "object") return false;
  return part.kind === "file_change"
    || part.content_card?.kind === "antigravity.file-change"
    || part.content_card?.semantic_role === "file-change";
}

function isResultPart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.content_card?.kind === "antigravity.result" || part.content_card?.semantic_role === "result") return true;
  const meta = parseJsonValue(part.metadata_json);
  return meta?.content_card?.type === "result" || meta?.contentCard?.type === "result";
}

function isEditInvocationPart(part) {
  if (!part || typeof part !== "object" || part.kind !== "tool" || isFileChangePart(part) || isResultPart(part)) {
    return false;
  }
  const meta = parseJsonValue(part.metadata_json) ?? {};
  const toolName = String(meta.tool_name ?? meta.name ?? meta.content_card?.tool_name ?? "").trim().toLowerCase();
  if (EDIT_INVOCATION_TOOLS.has(toolName)) return true;
  const text = String(part.text ?? "").trimStart();
  const match = text.match(/^Tool:\s*([^\s\n]+)/i);
  return Boolean(match && EDIT_INVOCATION_TOOLS.has(match[1].toLowerCase()));
}

export function deduplicateEditPartsWithFileChange(session) {
  if (!Array.isArray(session?.turns)) return;
  for (const turn of session.turns) {
    if (!Array.isArray(turn?.parts) || turn.parts.length === 0) continue;
    const fileChangeExecIds = new Set();
    for (const part of turn.parts) {
      const execId = partExecutionId(part);
      if (execId && isFileChangePart(part)) {
        fileChangeExecIds.add(execId);
      }
    }
    if (fileChangeExecIds.size === 0) continue;
    turn.parts = turn.parts.filter((part) => {
      const execId = partExecutionId(part);
      return !(execId && fileChangeExecIds.has(execId) && isEditInvocationPart(part));
    });
  }
}
