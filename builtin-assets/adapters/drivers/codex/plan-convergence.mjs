/**
 * @file Codex-specific `update_plan` checklist convergence hook (ADR-0030 Scene 2).
 * Invoked exclusively from `driver.mjs:beforeClean(session)`.
 */
import { parseJsonValue } from "./rollout/json-text.mjs";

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

/**
 * 同一任务清单多次 update_plan 更新仅保留起始态与最终态两张卡片，其余中间更新收敛剔除。
 */
export function convergePlanChecklistParts(session) {
  if (!Array.isArray(session?.turns)) return session;
  const groups = [];

  for (const turn of session.turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      const meta = parseJsonValue(part?.metadata_json);
      if (!meta || meta.plan_source !== "update_plan") continue;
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
  const droppedPlanExecIds = new Set();
  const keptPlanExecIds = new Set();
  for (const group of groups) {
    if (group.items.length >= 2) {
      const first = group.items[0];
      const last = group.items[group.items.length - 1];
      if (first.part.text === last.part.text) {
        keptPlanExecIds.add(first.part.source_execution_id);
        for (let i = 1; i < group.items.length; i += 1) {
          droppedParts.add(group.items[i].part);
          if (group.items[i].part.source_execution_id) {
            droppedPlanExecIds.add(group.items[i].part.source_execution_id);
          }
        }
      } else {
        keptPlanExecIds.add(first.part.source_execution_id);
        keptPlanExecIds.add(last.part.source_execution_id);
        for (let i = 1; i < group.items.length - 1; i += 1) {
          droppedParts.add(group.items[i].part);
          if (group.items[i].part.source_execution_id) {
            droppedPlanExecIds.add(group.items[i].part.source_execution_id);
          }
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

  // Drop non-failure ack results paired with dropped intermediate update_plan calls
  // so Pass 04 does not leave orphaned "Plan updated" cards behind.
  for (const execId of keptPlanExecIds) {
    droppedPlanExecIds.delete(execId);
  }
  if (droppedParts.size === 0) return session;
  for (const turn of session.turns) {
    if (Array.isArray(turn?.parts)) {
      turn.parts = turn.parts.filter((part) => {
        if (droppedParts.has(part)) return false;
        if (
          droppedPlanExecIds.size > 0
          && part?.source_execution_id
          && droppedPlanExecIds.has(part.source_execution_id)
          && part?.content_card?.semantic_role === "result"
        ) {
          const isFail = (typeof part.exit_code === "number" && part.exit_code !== 0)
            || /^(error|failed|cancelled|canceled)$/i.test(String(part.status ?? ""));
          const meta = parseJsonValue(part.metadata_json);
          if (!isFail && meta?.execution_kind === "plan") return false;
        }
        return true;
      });
    }
  }
  return session;
}
