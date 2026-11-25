import { existsSync, readFileSync } from "node:fs";
import { isInternalExecutionPath } from "../lib/paths.mjs";

export function isInternalSessionMeta(metaPath) {
  if (!metaPath || !existsSync(metaPath)) return false;
  try {
    const raw = readFileSync(metaPath, "utf8");
    if (
      raw.includes("agent-executions") ||
      raw.includes("agent-runs") ||
      raw.includes("agent-runtimes") ||
      raw.includes("smoke_workspace") ||
      raw.includes(".system_generated") ||
      raw.includes("test-scratch") ||
      raw.includes('"is_subagent": true') ||
      raw.includes('"is_subagent":true') ||
      raw.includes('"parent_session_id"') ||
      raw.includes('"parent_thread_id"') ||
      raw.includes('"subagent": true') ||
      raw.includes('"subagent":true')
    ) {
      return true;
    }
    const meta = JSON.parse(raw);
    if (isInternalExecutionPath(meta.cwd)) return true;
    if (
      meta.is_subagent ||
      meta.subagent ||
      meta.parent_session_id ||
      meta.parent_id ||
      meta.parent_thread_id ||
      meta.execution_origin === "subagent" ||
      meta.role === "subagent"
    ) {
      return true;
    }
  } catch {}
  return false;
}

export function isSubagentSessionMeta(metaPath) {
  if (!metaPath || !existsSync(metaPath)) return false;
  try {
    const raw = readFileSync(metaPath, "utf8");
    if (/"(?:is_subagent|subagent)"\s*:\s*true/.test(raw)) return true;
    if (/"(?:parent_session_id|parent_thread_id|parent_external_id)"/.test(raw)) return true;
    const meta = JSON.parse(raw);
    return Boolean(
      meta.is_subagent ||
      meta.subagent ||
      meta.parent_session_id ||
      meta.parent_id ||
      meta.parent_thread_id ||
      meta.execution_origin === "subagent" ||
      meta.role === "subagent"
    );
  } catch {
    return false;
  }
}

export class SyntheticWorkOrderClassifier {
  static JSON_ENVELOPE_KEYS = [
    "work_order_id",
    "contract_version",
    "output_schema",
    "memory.contract",
  ];

  static SYNTHETIC_RULES = [
    {
      id: "memory_consolidation_prompt",
      category: "internal_directive",
      pattern: /Consolidate the successful Session Memory/i,
      reason: "synthetic_memory_consolidation",
    },
    {
      id: "acp_control_handshake",
      category: "protocol_signal",
      pattern: /\bASSETIWEAVE_ACP_OK\b/,
      reason: "acp_handshake_signal",
    },
    {
      id: "cognitive_memory_agent",
      category: "internal_agent",
      pattern: /You are an expert cognitive memory extraction agent/i,
      reason: "internal_memory_agent",
    },
    {
      id: "prompt_editor_agent",
      category: "internal_agent",
      pattern: /^You are an expert prompt editor\b/i,
      reason: "internal_prompt_editor",
    },
    {
      id: "translation_agent",
      category: "internal_agent",
      pattern: /^You are translating a technical/i,
      reason: "internal_translation_agent",
    },
    {
      id: "probe_ok_reply",
      category: "automated_probe",
      pattern: /^Reply with OK only\b/i,
      reason: "probe_ok_reply",
    },
    {
      id: "probe_compliance_test",
      category: "automated_probe",
      pattern: /^Simple Compliance Test\b/i,
      reason: "probe_compliance_test",
    },
    {
      id: "probe_say_hello",
      category: "automated_probe",
      pattern: /^say hello$/i,
      reason: "probe_say_hello",
    },
    {
      id: "probe_placeholder_tag",
      category: "automated_probe",
      pattern: /<user_text>/i,
      reason: "probe_placeholder",
    },
  ];

  constructor(customRules = [], customAllowlist = []) {
    this.jsonKeys = new Set(SyntheticWorkOrderClassifier.JSON_ENVELOPE_KEYS);
    this.rules = [...SyntheticWorkOrderClassifier.SYNTHETIC_RULES, ...customRules];
    this.allowlist = [...customAllowlist];
  }

  registerRule(rule) {
    this.rules.push(rule);
    return this;
  }

  registerAllowlist(rule) {
    this.allowlist.push(rule);
    return this;
  }

  evaluate(text) {
    if (!text || typeof text !== "string") {
      return { isSynthetic: false, reason: null, category: null };
    }
    const trimmed = text.trim();
    if (!trimmed) {
      return { isSynthetic: false, reason: null, category: null };
    }

    for (const allow of this.allowlist) {
      if (typeof allow === "function" && allow(trimmed)) {
        return { isSynthetic: false, isAllowed: true, reason: null, category: null };
      }
      if (allow instanceof RegExp && allow.test(trimmed)) {
        return { isSynthetic: false, isAllowed: true, reason: null, category: null };
      }
    }

    if (trimmed.startsWith("{") && trimmed.endsWith("}")) {
      for (const key of this.jsonKeys) {
        if (trimmed.includes(`"${key}"`) || trimmed.includes(`'${key}'`)) {
          return {
            isSynthetic: true,
            category: "json_work_order",
            reason: `work_order_key:${key}`,
          };
        }
      }
      try {
        const parsed = JSON.parse(trimmed);
        if (parsed && typeof parsed === "object") {
          for (const key of this.jsonKeys) {
            if (key in parsed) {
              return {
                isSynthetic: true,
                category: "json_work_order",
                reason: `work_order_json_field:${key}`,
              };
            }
          }
        }
      } catch {}
    }

    for (const rule of this.rules) {
      let matched = false;
      if (typeof rule.pattern === "function") {
        matched = rule.pattern(trimmed);
      } else if (rule.pattern instanceof RegExp) {
        matched = rule.pattern.test(trimmed);
      }
      if (matched) {
        return {
          isSynthetic: true,
          category: rule.category,
          reason: rule.reason || rule.id,
          ruleId: rule.id,
        };
      }
    }

    return { isSynthetic: false, reason: null, category: null };
  }

  isSynthetic(text) {
    return this.evaluate(text).isSynthetic;
  }
}

const defaultSyntheticClassifier = new SyntheticWorkOrderClassifier();

export function classifySyntheticWorkOrder(text) {
  return defaultSyntheticClassifier.evaluate(text);
}

export function isSyntheticWorkOrderText(text) {
  return defaultSyntheticClassifier.isSynthetic(text);
}
