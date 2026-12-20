import { cleanText, normalizePath } from "./diff-and-meta.mjs";

const READ_ONLY_GIT_SUBCOMMANDS = new Set([
  "status",
  "log",
  "show",
  "rev-parse",
  "ls-files",
  "ls-tree",
  "rev-list",
  "describe",
  "shortlog",
  "blame",
]);

const BRANCH_VALUE_FLAGS = new Set([
  "--contains",
  "--no-contains",
  "--merged",
  "--no-merged",
  "--format",
  "--sort",
  "--points-at",
]);

const BRANCH_SAFE_BOOL_FLAGS = new Set([
  "-a",
  "--all",
  "-r",
  "--remotes",
  "-v",
  "-vv",
  "--verbose",
  "--list",
  "--show-current",
  "--color",
  "--no-color",
  "--abbrev",
  "--no-abbrev",
  "--column",
  "--no-column",
  "--ignore-case",
  "-i",
]);

const BRANCH_MUTATING_FLAGS = new Set([
  "-d",
  "-D",
  "-m",
  "-M",
  "-c",
  "-C",
  "-f",
  "-l",
  "-t",
  "-u",
  "--delete",
  "--move",
  "--copy",
  "--force",
  "--create-reflog",
  "--set-upstream-to",
  "--unset-upstream",
  "--edit-description",
  "--track",
  "--no-track",
]);

function isUnsafeGitDiffArg(arg) {
  return (
    arg === "--output"
    || arg.startsWith("--output=")
    || arg === "--ext-diff"
    || arg === "--textconv"
  );
}

function isReadOnlyGitBranchArgs(rest) {
  let listMode = false;
  for (let i = 0; i < rest.length; i += 1) {
    const arg = rest[i];
    if (arg === "--") {
      return listMode;
    }
    if (BRANCH_MUTATING_FLAGS.has(arg)) return false;
    if (
      arg.startsWith("--set-upstream-to=")
      || arg.startsWith("--delete=")
      || arg.startsWith("--move=")
      || arg.startsWith("--copy=")
      || arg.startsWith("--track=")
    ) {
      return false;
    }
    if (arg.startsWith("--color=") || arg.startsWith("--abbrev=")) {
      continue;
    }
    const eqIdx = arg.indexOf("=");
    const flagName = eqIdx >= 0 ? arg.slice(0, eqIdx) : arg;
    if (BRANCH_VALUE_FLAGS.has(flagName)) {
      if (eqIdx < 0) {
        if (
          flagName === "--contains"
          || flagName === "--no-contains"
          || flagName === "--merged"
          || flagName === "--no-merged"
        ) {
          if (i + 1 < rest.length && !rest[i + 1].startsWith("-")) i += 1;
        } else {
          if (i + 1 >= rest.length) return false;
          i += 1;
        }
      }
      continue;
    }
    if (BRANCH_SAFE_BOOL_FLAGS.has(arg)) {
      if (arg === "--list") listMode = true;
      continue;
    }
    // Reject unknown flags and any positional argument unless explicitly listing.
    if (arg.startsWith("-")) return false;
    if (!listMode) return false;
  }
  return true;
}

/**
 * Recognizes strictly side-effect-free `git` inspection commands so they stay
 * inside adjacent ambient exploration batches without allowing config overrides
 * (`-c`), ref/branch mutations, or file output (`diff --output`).
 * @param {string[]} args
 * @param {string | null} cwd
 */
export function parseGitReadOnlyAmbient(args, cwd) {
  if (!Array.isArray(args) || args.length === 0) return null;
  let repoScope = null;
  let idx = 0;

  while (idx < args.length) {
    const arg = args[idx];
    if (arg === "-C") {
      const next = args[idx + 1];
      if (!next) return null;
      repoScope = normalizePath(next, cwd) || next;
      idx += 2;
      continue;
    }
    if (arg === "--no-pager" || arg === "-P" || arg === "--literal-pathspecs") {
      idx += 1;
      continue;
    }
    if (arg === "--git-dir" || arg === "--work-tree") {
      if (idx + 1 >= args.length) return null;
      idx += 2;
      continue;
    }
    if (arg.startsWith("--git-dir=") || arg.startsWith("--work-tree=")) {
      idx += 1;
      continue;
    }
    if (arg.startsWith("-")) {
      // Reject `-c`, `--config-env`, `--exec-path`, `--paginate`, and any unknown global flag.
      return null;
    }
    break;
  }

  if (idx >= args.length) return null;
  const subcommand = String(args[idx] || "").toLowerCase();
  const rest = args.slice(idx + 1);

  if (subcommand === "diff" || subcommand === "show" || subcommand === "log") {
    if (rest.some(isUnsafeGitDiffArg)) return null;
  } else if (subcommand === "branch") {
    if (!isReadOnlyGitBranchArgs(rest)) return null;
  } else if (!READ_ONLY_GIT_SUBCOMMANDS.has(subcommand)) {
    return null;
  }

  const scope = repoScope || normalizePath(".", cwd) || ".";
  const summaryArgs = cleanText(rest.join(" "));
  const truncatedArgs = summaryArgs.length > 48 ? `${summaryArgs.slice(0, 45)}...` : summaryArgs;
  const cmdLabel = truncatedArgs ? `git ${subcommand} ${truncatedArgs}` : `git ${subcommand}`;
  return {
    line: `Read ${cmdLabel} @ ${scope}`,
    executionKind: "read",
    filePath: scope,
    toolName: "git",
  };
}
