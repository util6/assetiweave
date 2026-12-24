import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { PAYLOAD_POLICY_VERSION } from "./diff-and-meta.mjs";

const BUILTIN_RULES_URL = new URL("./turn-continuation-rules.json", import.meta.url);
const MAX_REGEX_LENGTH = 160;
const ORDERED_RULE_KEYS = [
  "schema_version",
  "enabled",
  "max_prompt_chars",
  "separator_mode",
  "duplicate_dead_turn",
  "protocol_resume_prefixes",
  "exact_phrases",
  "safe_regex_patterns",
  "reject_if_contains",
];
const loggedMissingPaths = new Set();
const builtinRulesCache = { statKey: null, parsed: null };
const overrideCache = new Map();

function fileStatKey(filePath) {
  try {
    const stat = fs.statSync(filePath, { bigint: true });
    return `present:${stat.dev}:${stat.ino}:${stat.size}:${stat.mtimeNs}:${stat.ctimeNs}`;
  } catch (error) {
    return `absent:${error?.code ?? "error"}`;
  }
}

function isPlainObject(value) {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function logDiagnostic(message) {
  try {
    process.stderr.write(`[turn-continuation-policy] ${message}\n`);
  } catch {
    // Diagnostics must never break synchronous adapter reads.
  }
}

function readBuiltinRules() {
  const statKey = fileStatKey(BUILTIN_RULES_URL);
  if (builtinRulesCache.statKey === statKey && builtinRulesCache.parsed) {
    return builtinRulesCache.parsed;
  }
  const parsed = JSON.parse(fs.readFileSync(BUILTIN_RULES_URL, "utf8"));
  if (!isPlainObject(parsed)) {
    throw new Error("built-in turn continuation rules must be a JSON object");
  }
  builtinRulesCache.statKey = statKey;
  builtinRulesCache.parsed = parsed;
  return parsed;
}

function resolveOverridePath(options) {
  const explicit = options && typeof options === "object" ? options.overridePath : undefined;
  if (explicit === null || explicit === false) return null;
  if (typeof explicit === "string" && explicit.trim()) return path.resolve(explicit.trim());
  const envHome = typeof process.env.ASSETIWEAVE_HOME === "string"
    ? process.env.ASSETIWEAVE_HOME.trim()
    : "";
  const home = envHome || path.join(os.homedir(), ".assetiweave");
  return path.join(home, "adapter-rules", "turn-continuation.json");
}

function readOverrideRules(overridePath) {
  if (!overridePath) return { applied: false, rules: null, reason: "no-override-path" };
  const statKey = fileStatKey(overridePath);
  const cached = overrideCache.get(overridePath);
  if (cached && cached.statKey === statKey && cached.result.applied) return cached.result;
  const result = loadOverrideRulesFromDisk(overridePath);
  if (result.applied) overrideCache.set(overridePath, { statKey, result });
  else overrideCache.delete(overridePath);
  return result;
}

function loadOverrideRulesFromDisk(overridePath) {
  let raw;
  try {
    raw = fs.readFileSync(overridePath, "utf8");
  } catch (error) {
    if (error && error.code === "ENOENT") {
      if (!loggedMissingPaths.has(overridePath)) {
        loggedMissingPaths.add(overridePath);
        logDiagnostic(`local override not found at ${overridePath}; using built-in defaults`);
      }
      return { applied: false, rules: null, reason: "missing" };
    }
    logDiagnostic(`failed to read local override at ${overridePath}: ${error?.message ?? error}; using built-in defaults`);
    return { applied: false, rules: null, reason: "unreadable" };
  }
  try {
    const parsed = JSON.parse(raw);
    if (!isPlainObject(parsed)) throw new Error("override root must be a JSON object");
    return { applied: true, rules: parsed, reason: null };
  } catch (error) {
    logDiagnostic(`invalid local override JSON at ${overridePath}: ${error?.message ?? error}; using built-in defaults`);
    return { applied: false, rules: null, reason: "invalid-json" };
  }
}

function deepMergeRules(base, override) {
  const merged = { ...base };
  for (const [key, value] of Object.entries(override)) {
    if (value === undefined) continue;
    merged[key] = isPlainObject(merged[key]) && isPlainObject(value)
      ? deepMergeRules(merged[key], value)
      : value;
  }
  return merged;
}

function sanitizeStringList(value, fallback, { trim = false } = {}) {
  if (!Array.isArray(value)) return Array.isArray(fallback) ? [...fallback] : [];
  const output = [];
  for (const entry of value) {
    if (typeof entry !== "string") continue;
    const normalized = trim ? entry.trim() : entry;
    if (!normalized) continue;
    output.push(normalized);
  }
  return output;
}

function sanitizeBoolean(value, fallback) {
  return typeof value === "boolean" ? value : fallback;
}

function sanitizeRules(candidate, defaults) {
  const source = isPlainObject(candidate) ? candidate : {};
  const base = isPlainObject(defaults) ? defaults : {};
  const merged = { ...source };
  for (const key of ORDERED_RULE_KEYS) {
    if (key in base && !(key in merged)) merged[key] = base[key];
  }
  merged.schema_version = Number.isInteger(source.schema_version)
    ? source.schema_version
    : (base.schema_version ?? 1);
  merged.enabled = sanitizeBoolean(source.enabled, base.enabled !== false);
  merged.max_prompt_chars = Number.isInteger(source.max_prompt_chars) && source.max_prompt_chars >= 0
    ? source.max_prompt_chars
    : (Number.isInteger(base.max_prompt_chars) ? base.max_prompt_chars : 48);
  merged.separator_mode = source.separator_mode === "ambient_folded" || source.separator_mode === "silent"
    ? source.separator_mode
    : (base.separator_mode === "silent" ? "silent" : "ambient_folded");
  const duplicateSource = isPlainObject(source.duplicate_dead_turn) ? source.duplicate_dead_turn : {};
  const duplicateBase = isPlainObject(base.duplicate_dead_turn) ? base.duplicate_dead_turn : {};
  merged.duplicate_dead_turn = {
    enabled: sanitizeBoolean(duplicateSource.enabled, duplicateBase.enabled !== false),
    require_zero_answer: sanitizeBoolean(duplicateSource.require_zero_answer, duplicateBase.require_zero_answer !== false),
    normalize_whitespace: sanitizeBoolean(
      duplicateSource.normalize_whitespace,
      duplicateBase.normalize_whitespace !== false,
    ),
  };
  merged.protocol_resume_prefixes = sanitizeStringList(
    source.protocol_resume_prefixes,
    base.protocol_resume_prefixes,
    { trim: true },
  );
  merged.exact_phrases = sanitizeStringList(source.exact_phrases, base.exact_phrases, { trim: true });
  merged.safe_regex_patterns = sanitizeStringList(source.safe_regex_patterns, base.safe_regex_patterns)
    .filter((pattern) => validateSafeRegexPattern(pattern));
  merged.reject_if_contains = sanitizeStringList(source.reject_if_contains, base.reject_if_contains);
  return merged;
}

function canonicalize(value) {
  if (Array.isArray(value)) return value.map(canonicalize);
  if (isPlainObject(value)) {
    const sorted = {};
    for (const key of Object.keys(value).sort()) sorted[key] = canonicalize(value[key]);
    return sorted;
  }
  return value;
}

function computePolicyHash(rules) {
  const canonical = JSON.stringify(canonicalize(rules));
  return crypto.createHash("sha256").update(canonical).digest("hex").slice(0, 12);
}

function skipCharClass(source, start) {
  let index = start + 1;
  if (source[index] === "^") index += 1;
  if (source[index] === "]") index += 1;
  while (index < source.length) {
    if (source[index] === "\\") {
      index += 2;
      continue;
    }
    if (source[index] === "]") return index + 1;
    index += 1;
  }
  return index;
}

function hasBackreference(source) {
  let index = 0;
  while (index < source.length) {
    if (source[index] === "\\") {
      const next = source[index + 1];
      if (next >= "1" && next <= "9") return true;
      if (next === "k" && source[index + 2] === "<") return true;
      index += 2;
      continue;
    }
    index += 1;
  }
  return false;
}

function skipGroupPrefix(source, index) {
  if (source[index] !== "?") return index;
  const next = source[index + 1];
  if (next === ":" || next === "=" || next === "!") return index + 2;
  if (next === "<") {
    const following = source[index + 2];
    if (following === "=" || following === "!") return index + 3;
    const close = source.indexOf(">", index + 2);
    return close >= 0 ? close + 1 : index + 2;
  }
  let cursor = index + 1;
  while (cursor < source.length && source[cursor] !== ":" && source[cursor] !== ")") cursor += 1;
  if (source[cursor] === ":") return cursor + 1;
  return cursor;
}

function createQuantifierFrame() {
  return { hasAnyQuantifier: false, hasUnboundedQuantifier: false, hasRepeatingQuantifier: false };
}

function readQuantifier(source, index) {
  const ch = source[index];
  if (ch === "*") return { end: index + 1, max: Infinity, unbounded: true, repeating: true };
  if (ch === "+") return { end: index + 1, max: Infinity, unbounded: true, repeating: true };
  if (ch === "?") return { end: index + 1, max: 1, unbounded: false, repeating: false };
  if (ch === "{") {
    const match = /^\{(\d+)(?:,(\d*))?\}/.exec(source.slice(index));
    if (!match) return null;
    const min = Number(match[1]);
    const hasComma = match[2] !== undefined;
    const max = !hasComma ? min : (match[2] === "" ? Infinity : Number(match[2]));
    if (max < min) return null;
    return { end: index + match[0].length, min, max, unbounded: max === Infinity, repeating: max > 1 };
  }
  return null;
}

function consumeQuantifier(source, index, frame) {
  const quantifier = readQuantifier(source, index);
  if (!quantifier) return index;
  let end = quantifier.end;
  if (source[end] === "?") end += 1;
  recordQuantifier(frame, quantifier);
  return end;
}

function recordQuantifier(frame, quantifier) {
  if (!frame || !quantifier) return;
  frame.hasAnyQuantifier = true;
  if (quantifier.unbounded) frame.hasUnboundedQuantifier = true;
  if (quantifier.repeating) frame.hasRepeatingQuantifier = true;
}

function propagateFrame(parent, frame) {
  if (!parent || !frame) return;
  if (frame.hasAnyQuantifier) parent.hasAnyQuantifier = true;
  if (frame.hasUnboundedQuantifier) parent.hasUnboundedQuantifier = true;
  if (frame.hasRepeatingQuantifier) parent.hasRepeatingQuantifier = true;
}

function isUnsafeNestedQuantifier(frame, outerQuantifier) {
  if (!frame || !outerQuantifier) return false;
  if (outerQuantifier.unbounded && frame.hasAnyQuantifier) return true;
  return outerQuantifier.repeating && (frame.hasUnboundedQuantifier || frame.hasRepeatingQuantifier);
}

function hasNestedQuantifier(source) {
  const root = createQuantifierFrame();
  const stack = [root];
  let index = 0;
  while (index < source.length) {
    const ch = source[index];
    if (ch === "\\") {
      index = Math.min(source.length, index + 2);
      index = consumeQuantifier(source, index, stack[stack.length - 1]);
      continue;
    }
    if (ch === "[") {
      index = skipCharClass(source, index);
      index = consumeQuantifier(source, index, stack[stack.length - 1]);
      continue;
    }
    if (ch === "(") {
      stack.push(createQuantifierFrame());
      index = skipGroupPrefix(source, index + 1);
      continue;
    }
    if (ch === ")") {
      if (stack.length > 1) {
        const frame = stack.pop();
        index += 1;
        const quantifier = readQuantifier(source, index);
        const parent = stack[stack.length - 1];
        if (quantifier) {
          index = quantifier.end;
          if (source[index] === "?") index += 1;
          if (isUnsafeNestedQuantifier(frame, quantifier)) return true;
          recordQuantifier(parent, quantifier);
        }
        propagateFrame(parent, frame);
      } else {
        index += 1;
      }
      continue;
    }
    if (ch === "|" || ch === "^" || ch === "$") {
      index += 1;
      continue;
    }
    index += 1;
    index = consumeQuantifier(source, index, stack[stack.length - 1]);
  }
  return false;
}

function regexSafetyViolation(pattern) {
  if (typeof pattern !== "string") return "pattern must be a string";
  if (!pattern || pattern.length > MAX_REGEX_LENGTH) return "pattern length out of bounds";
  try {
    new RegExp(pattern);
  } catch {
    return "invalid regular expression syntax";
  }
  if (hasBackreference(pattern)) return "backreferences are not allowed";
  if (hasNestedQuantifier(pattern)) return "nested quantifiers are not allowed";
  return null;
}

export function validateSafeRegexPattern(pattern) {
  return regexSafetyViolation(pattern) == null;
}

export function loadContinuationPolicy(options = {}) {
  const defaults = readBuiltinRules();
  const overridePath = resolveOverridePath(options);
  const override = readOverrideRules(overridePath);
  const merged = override.applied ? deepMergeRules(defaults, override.rules) : defaults;
  const rules = sanitizeRules(merged, defaults);
  const policyHash = computePolicyHash(rules);
  return {
    rules,
    policyHash,
    source: {
      builtin: "turn-continuation-rules.json",
      overridePath: overridePath || null,
      overrideApplied: override.applied,
      fallbackReason: override.applied ? null : (override.reason ?? null),
    },
  };
}

export function appendPolicyFingerprint(token) {
  if (token === null || token === undefined) return null;
  const value = String(token);
  if (!value.trim()) return null;
  const { policyHash } = loadContinuationPolicy();
  return `${value}|pp${PAYLOAD_POLICY_VERSION}:${policyHash}`;
}
