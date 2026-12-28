/**
 * @file 声明式 protocol profile 结构校验与三平面常量定义。
 */

/** 三平面归属（含人类输入平面）。 */
export const PROTOCOL_PLANES = Object.freeze(["human", "harness", "agent_tool", "subagent"]);

const VALID_DISPOSITIONS = new Set([
  "Drop",
  "AttachToSession",
  "AbsorbIntoActiveTurn",
  "StripAndOpenHumanTurn",
  "OpenSystemTurn",
]);

const PROFILE_STRING_ARRAY_FIELDS = [
  "envelopeTags",
  "systemTags",
  "requestTags",
  "markdownSectionHeaders",
  "htmlCommentMarkers",
  "bracketMarkers",
  "unclosedWrapperTags",
  "localCommandPrefixes",
];

function validateStringArray(profile, field) {
  if (profile[field] === undefined) return;
  const value = profile[field];
  if (!Array.isArray(value) || value.some((entry) => typeof entry !== "string" || !entry.trim())) {
    throw new Error(`protocol profile ${field} must be an array of non-empty strings`);
  }
}

function validateRuleFields(rule, label) {
  if (!rule || typeof rule !== "object" || Array.isArray(rule)) {
    throw new Error(`protocol profile ${label} must be an object`);
  }
  if (rule.plane !== undefined && !PROTOCOL_PLANES.includes(rule.plane)) {
    throw new Error(`protocol profile ${label} has unsupported plane: ${rule.plane}`);
  }
  for (const key of ["whenIdle", "whenUnanswered", "whenAnswered"]) {
    if (rule[key] !== undefined && !VALID_DISPOSITIONS.has(rule[key])) {
      throw new Error(`protocol profile ${label} has unsupported disposition: ${rule[key]}`);
    }
  }
}

/**
 * 校验声明式 protocol profile 结构合法性。
 * @param {unknown} raw
 * @returns {object}
 */
export function validateProfile(raw) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("protocol profile must be a JSON object");
  }
  if (raw.schema_version !== 1) {
    throw new Error(`unsupported protocol profile schema_version: ${raw.schema_version}`);
  }
  for (const field of PROFILE_STRING_ARRAY_FIELDS) {
    validateStringArray(raw, field);
  }
  if (raw.wireRules !== undefined) {
    if (!Array.isArray(raw.wireRules)) throw new Error("protocol profile wireRules must be an array");
    raw.wireRules.forEach((rule, index) => {
      validateRuleFields(rule, `wireRules[${index}]`);
      if (!rule.match || typeof rule.match !== "object" || Array.isArray(rule.match)) {
        throw new Error(`protocol profile wireRules[${index}].match must be an object`);
      }
    });
  }
  if (raw.tagDispositions !== undefined) {
    if (!raw.tagDispositions || typeof raw.tagDispositions !== "object" || Array.isArray(raw.tagDispositions)) {
      throw new Error("protocol profile tagDispositions must be an object");
    }
    for (const [tag, rule] of Object.entries(raw.tagDispositions)) {
      validateRuleFields(rule, `tagDispositions.${tag}`);
    }
  }
  return raw;
}
