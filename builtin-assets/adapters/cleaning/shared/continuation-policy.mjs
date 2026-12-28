/**
 * @file Pure turn continuation policy resolver with zero filesystem / node:* / host I/O access.
 * User override rules MUST be read by the Rust host and passed via `continuationRulesOverride`.
 */
import defaultRules from "./turn-continuation-rules.json" with { type: "json" };
import { PAYLOAD_POLICY_VERSION } from "./meta-and-diff.mjs";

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

// Compact FIPS 180-4 SHA-256 so policyHash matches Node crypto byte-for-byte with zero host/node deps.
const SHA256_K = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

function utf8Bytes(str) {
  const bytes = [];
  for (let i = 0; i < str.length; i += 1) {
    let code = str.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < str.length) {
      const next = str.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        code = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
        i += 1;
      }
    }
    if (code < 0x80) bytes.push(code);
    else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
    else if (code < 0x10000) {
      bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f));
    } else {
      bytes.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3f),
        0x80 | ((code >> 6) & 0x3f),
        0x80 | (code & 0x3f),
      );
    }
  }
  return bytes;
}

function rotr(value, shift) {
  return (value >>> shift) | (value << (32 - shift));
}

export function sha256Hex(input) {
  const bytes = utf8Bytes(String(input));
  const bitLen = bytes.length * 8;
  bytes.push(0x80);
  while (bytes.length % 64 !== 56) bytes.push(0);
  const high = Math.floor(bitLen / 0x100000000);
  const low = bitLen >>> 0;
  bytes.push(
    (high >>> 24) & 0xff, (high >>> 16) & 0xff, (high >>> 8) & 0xff, high & 0xff,
    (low >>> 24) & 0xff, (low >>> 16) & 0xff, (low >>> 8) & 0xff, low & 0xff,
  );
  let h0 = 0x6a09e667; let h1 = 0xbb67ae85; let h2 = 0x3c6ef372; let h3 = 0xa54ff53a;
  let h4 = 0x510e527f; let h5 = 0x9b05688c; let h6 = 0x1f83d9ab; let h7 = 0x5be0cd19;
  const w = new Array(64);
  for (let offset = 0; offset < bytes.length; offset += 64) {
    for (let i = 0; i < 16; i += 1) {
      const j = offset + i * 4;
      w[i] = (bytes[j] << 24) | (bytes[j + 1] << 16) | (bytes[j + 2] << 8) | bytes[j + 3];
    }
    for (let i = 16; i < 64; i += 1) {
      const s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3);
      const s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
    }
    let a = h0; let b = h1; let c = h2; let d = h3;
    let e = h4; let f = h5; let g = h6; let h = h7;
    for (let i = 0; i < 64; i += 1) {
      const S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      const ch = (e & f) ^ (~e & g);
      const temp1 = (h + S1 + ch + SHA256_K[i] + w[i]) | 0;
      const S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const temp2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + temp1) | 0;
      d = c; c = b; b = a; a = (temp1 + temp2) | 0;
    }
    h0 = (h0 + a) | 0; h1 = (h1 + b) | 0; h2 = (h2 + c) | 0; h3 = (h3 + d) | 0;
    h4 = (h4 + e) | 0; h5 = (h5 + f) | 0; h6 = (h6 + g) | 0; h7 = (h7 + h) | 0;
  }
  return [h0, h1, h2, h3, h4, h5, h6, h7]
    .map((x) => (x >>> 0).toString(16).padStart(8, "0"))
    .join("");
}

function isPlainObject(value) {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function deepMergeRules(base, override) {
  const merged = { ...base };
  for (const [key, value] of Object.entries(override)) {
    if (value === undefined) continue;
    merged[key] =
      isPlainObject(merged[key]) && isPlainObject(value)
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
  merged.max_prompt_chars =
    Number.isInteger(source.max_prompt_chars) && source.max_prompt_chars >= 0
      ? source.max_prompt_chars
      : Number.isInteger(base.max_prompt_chars)
        ? base.max_prompt_chars
        : 48;
  merged.separator_mode =
    source.separator_mode === "ambient_folded" || source.separator_mode === "silent"
      ? source.separator_mode
      : base.separator_mode === "silent"
        ? "silent"
        : "ambient_folded";
  const duplicateSource = isPlainObject(source.duplicate_dead_turn)
    ? source.duplicate_dead_turn
    : {};
  const duplicateBase = isPlainObject(base.duplicate_dead_turn)
    ? base.duplicate_dead_turn
    : {};
  merged.duplicate_dead_turn = {
    enabled: sanitizeBoolean(duplicateSource.enabled, duplicateBase.enabled !== false),
    require_zero_answer: sanitizeBoolean(
      duplicateSource.require_zero_answer,
      duplicateBase.require_zero_answer !== false,
    ),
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
  merged.exact_phrases = sanitizeStringList(
    source.exact_phrases,
    base.exact_phrases,
    { trim: true },
  );
  merged.safe_regex_patterns = sanitizeStringList(
    source.safe_regex_patterns,
    base.safe_regex_patterns,
  ).filter((pattern) => validateSafeRegexPattern(pattern));
  merged.reject_if_contains = sanitizeStringList(
    source.reject_if_contains,
    base.reject_if_contains,
  );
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
  return sha256Hex(canonical).slice(0, 12);
}

function skipCharClass(source, start) {
  let index = start + 1;
  if (source[index] === "^") index += 1;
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
  while (cursor < source.length && source[cursor] !== ":" && source[cursor] !== ")") {
    cursor += 1;
  }
  if (source[cursor] === ":") return cursor + 1;
  return cursor;
}

function createQuantifierFrame() {
  return {
    hasAnyQuantifier: false,
    hasUnboundedQuantifier: false,
    hasRepeatingQuantifier: false,
  };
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
    const max = !hasComma ? min : match[2] === "" ? Infinity : Number(match[2]);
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

let _cachedDefaultPolicy = null;
let _cachedOverrideKey = null;
let _cachedOverridePolicy = null;

export function loadContinuationPolicy(options = {}) {
  const override = isPlainObject(options?.continuationRulesOverride)
    ? options.continuationRulesOverride
    : isPlainObject(options?.override)
      ? options.override
      : null;
  if (!override) {
    if (!_cachedDefaultPolicy) {
      const rules = sanitizeRules(defaultRules, defaultRules);
      const policyHash = computePolicyHash(rules);
      _cachedDefaultPolicy = {
        rules,
        policyHash,
        source: {
          builtin: "turn-continuation-rules.json",
          overrideApplied: false,
        },
      };
    }
    return _cachedDefaultPolicy;
  }
  const cacheKey = JSON.stringify(override);
  if (cacheKey === _cachedOverrideKey && _cachedOverridePolicy) {
    return _cachedOverridePolicy;
  }
  const merged = deepMergeRules(defaultRules, override);
  const rules = sanitizeRules(merged, defaultRules);
  const policyHash = computePolicyHash(rules);
  const policy = {
    rules,
    policyHash,
    source: {
      builtin: "turn-continuation-rules.json",
      overrideApplied: true,
    },
  };
  _cachedOverrideKey = cacheKey;
  _cachedOverridePolicy = policy;
  return policy;
}

export function appendPolicyFingerprint(token, options = {}) {
  if (token === null || token === undefined) return null;
  const value = String(token);
  if (!value.trim()) return null;
  const policyHash =
    typeof options?.policyHash === "string" && options.policyHash.trim()
      ? options.policyHash.trim()
      : loadContinuationPolicy(options).policyHash;
  return `${value}|pp${PAYLOAD_POLICY_VERSION}:${policyHash}`;
}
