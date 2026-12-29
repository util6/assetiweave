#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

/**
 * #458 / #441 (T04)：跨平台静态守卫。
 *
 * 锁定四类会直接导致 Windows 发布态故障的常见退化：
 *  1. `desktop-windows-subsystem`：桌面主入口必须保留 release 态 Windows GUI 子系统声明，
 *     否则 `cargo build --release` 会产出带黑色控制台窗口的可行执行文件。
 *  2. `bare-script-execution`：禁止把外部脚本文件（.py/.js/.mjs/.cjs/.sh/.ps1/.cmd/.bat 等）
 *     作为进程程序直接裸拉起，必须显式经由对应解释器/运行时（node/python/bash/powershell）启动；
 *     Windows 的 CreateProcess 无法直接执行带 shebang 的脚本文件。
 *  3. `line-ending-policy` / `line-endings`：`.gitattributes` 必须持续强制 LF 行尾，
 *     且受保护文本资产（关键配置、桌面/后端源码、内置资产、脚本）不得包含 CRLF 或孤立 CR。
 *  4. `platform-window-configs`：`desktop/tauri.conf.json` 与 `desktop/tauri.windows.conf.json`
 *     的关键窗口字段（title/width/height/minWidth/minHeight）必须完整、合法、两端一致，
 *     且 Windows 配置必须保持 `decorations: false` 的自绘标题栏设置。
 */

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "..");

const SKIP_DIR_NAMES = new Set([
  "node_modules",
  "target",
  "dist",
  "build",
  "gen",
  "coverage",
  ".git",
  ".worktrees",
  ".cargo-target",
  ".worktree-state",
  ".tauri",
  ".vite",
  ".vite-temp",
  ".cache",
  "test-fixtures",
]);

const DESKTOP_MAIN_RS = "desktop/src/main.rs";
const WINDOWS_SUBSYSTEM_ATTR_PATTERN =
  /#!\[cfg_attr\(\s*not\(\s*debug_assertions\s*\)\s*,\s*windows_subsystem\s*=\s*"windows"\s*\)\]/;

const BARE_SCRIPT_SCAN_DIRS = [
  "desktop/src",
  "backend",
  "builtin-assets/adapters",
  "scripts",
  "extensions",
];
const BARE_SCRIPT_SCAN_EXTENSIONS = new Set([".rs", ".js", ".mjs", ".cjs", ".ts", ".tsx"]);
const SCRIPT_FILE_EXTENSION_PATTERN = /\.(?:py|pyw|js|mjs|cjs|sh|bash|zsh|ps1|vbs|rb|pl)$/i;
const WINDOWS_BATCH_EXTENSION_PATTERN = /\.(?:cmd|bat)$/i;
const TEST_FILE_NAME_PATTERN = /(?:\.(?:test|spec)\.[cm]?[jt]sx?|_tests\.rs)$/;

function isLineCommentAt(source, offset) {
  const lineStart = source.lastIndexOf("\n", offset - 1) + 1;
  const linePrefix = source.slice(lineStart, offset).trimStart();
  return linePrefix.startsWith("//") || linePrefix.startsWith("/*") || linePrefix.startsWith("*");
}

const PROTECTED_ROOT_FILES = [
  ".gitattributes",
  "package.json",
  "Cargo.toml",
  "eslint.config.mjs",
  ".prettierrc.json",
  "pnpm-workspace.yaml",
  "frontend/vite.config.ts",
  "frontend/tsconfig.json",
];
const PROTECTED_SCAN_DIRS = [
  "desktop",
  "backend",
  "builtin-assets",
  "scripts",
  "frontend/src",
  "extensions/web-companion/src",
];
const PROTECTED_TEXT_EXTENSIONS = new Set([
  ".md",
  ".json",
  ".js",
  ".mjs",
  ".cjs",
  ".py",
  ".txt",
  ".yml",
  ".yaml",
  ".rs",
  ".toml",
  ".sql",
  ".sh",
  ".ps1",
  ".css",
  ".html",
  ".svg",
  ".nsh",
  ".ts",
  ".tsx",
]);

const REQUIRED_GITATTRIBUTES_LF_EXTENSIONS = [
  "md",
  "json",
  "mjs",
  "js",
  "ts",
  "tsx",
  "rs",
  "sql",
  "toml",
  "yaml",
  "yml",
  "css",
  "html",
  "svg",
  "sh",
  "ps1",
  "nsh",
];

const REQUIRED_WINDOW_NUMBER_FIELDS = ["width", "height", "minWidth", "minHeight"];
const CONSISTENT_WINDOW_FIELDS = ["title", "width", "height", "minWidth", "minHeight"];

function toPosix(relativePath) {
  return relativePath.split(path.sep).join("/");
}

function walkTextFiles(rootDir, relativeDir, extensions, files) {
  const startDir = path.join(rootDir, relativeDir);
  if (!fs.existsSync(startDir)) return;
  const stack = [startDir];
  while (stack.length > 0) {
    const dir = stack.pop();
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const fullPath = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (SKIP_DIR_NAMES.has(entry.name)) continue;
        stack.push(fullPath);
      } else if (entry.isFile() && extensions.has(path.extname(entry.name))) {
        files.push(fullPath);
      }
    }
  }
}

function lineNumberAt(source, offset) {
  let line = 1;
  for (let index = 0; index < offset && index < source.length; index += 1) {
    if (source[index] === "\n") line += 1;
  }
  return line;
}

function readFirstCallArgument(source, startIndex) {
  let index = startIndex;
  while (index < source.length && /\s/.test(source[index])) index += 1;
  const begin = index;
  let depthParen = 0;
  let depthBracket = 0;
  let depthBrace = 0;
  let quote = null;
  let escaped = false;
  for (; index < source.length; index += 1) {
    const ch = source[index];
    if (quote) {
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      quote = ch;
      continue;
    }
    if (ch === "(") {
      depthParen += 1;
      continue;
    }
    if (ch === ")") {
      if (depthParen === 0 && depthBracket === 0 && depthBrace === 0) {
        return source.slice(begin, index);
      }
      depthParen -= 1;
      continue;
    }
    if (ch === "[") {
      depthBracket += 1;
      continue;
    }
    if (ch === "]") {
      depthBracket -= 1;
      continue;
    }
    if (ch === "{") {
      depthBrace += 1;
      continue;
    }
    if (ch === "}") {
      depthBrace -= 1;
      continue;
    }
    if (ch === "," && depthParen === 0 && depthBracket === 0 && depthBrace === 0) {
      return source.slice(begin, index);
    }
  }
  return source.slice(begin);
}

function extractStringLiteral(argumentText) {
  const trimmed = argumentText.trim();
  const match = trimmed.match(/^(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`([^`\\$]*)`)$/s);
  if (!match) return null;
  const raw = match[1] ?? match[2] ?? match[3] ?? "";
  return raw.replace(/\\(["'`\\])/g, "$1");
}

function extractStringLiterals(text) {
  const literals = [];
  const pattern = /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`([^`\\$]*)`/g;
  let match;
  while ((match = pattern.exec(text)) !== null) {
    const raw = match[1] ?? match[2] ?? match[3] ?? "";
    literals.push(raw.replace(/\\(["'`\\])/g, "$1"));
  }
  return literals;
}

function isScriptFileLiteral(value) {
  const trimmed = value.trim();
  if (WINDOWS_BATCH_EXTENSION_PATTERN.test(trimmed)) {
    // Bare names such as `pnpm.cmd` are PATH-resolved command shims; only
    // path-qualified batch/command files count as external scripts.
    return /[\\/]/.test(trimmed) || trimmed.startsWith(".");
  }
  return SCRIPT_FILE_EXTENSION_PATTERN.test(trimmed);
}

function bindingUsesScriptLiteral(source, identifier) {
  const escaped = identifier.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const bindingPattern = new RegExp(
    `\\b(?:let|const|var|static)\\s+(?:mut\\s+)?(?:r#)?${escaped}\\b[^=;\\n]*=\\s*([\\s\\S]*?);`,
    "g",
  );
  let match;
  while ((match = bindingPattern.exec(source)) !== null) {
    if (extractStringLiterals(match[1]).some(isScriptFileLiteral)) {
      return true;
    }
  }
  return false;
}

function simpleIdentifierFromArgument(argumentText) {
  const match = argumentText.trim().match(/^&?(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)$/);
  return match ? match[1] : null;
}

export function scanDesktopWindowsSubsystem(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const file = path.join(rootDir, DESKTOP_MAIN_RS);
  const violations = [];
  if (!fs.existsSync(file)) {
    violations.push({
      rule: "desktop-windows-subsystem",
      file: DESKTOP_MAIN_RS,
      message: `${DESKTOP_MAIN_RS}: missing desktop entry; must retain #![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`,
    });
    return { scannedFiles: 0, violations };
  }
  const source = fs.readFileSync(file, "utf8");
  if (!WINDOWS_SUBSYSTEM_ATTR_PATTERN.test(source)) {
    violations.push({
      rule: "desktop-windows-subsystem",
      file: DESKTOP_MAIN_RS,
      message: `${DESKTOP_MAIN_RS}: must retain #![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] so Windows release builds use the GUI subsystem without a console window`,
    });
  }
  return { scannedFiles: 1, violations };
}

export function scanBareScriptExecution(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const files = [];
  for (const relativeDir of BARE_SCRIPT_SCAN_DIRS) {
    walkTextFiles(rootDir, relativeDir, BARE_SCRIPT_SCAN_EXTENSIONS, files);
  }
  const violations = [];
  for (const file of files) {
    if (TEST_FILE_NAME_PATTERN.test(path.basename(file))) continue;
    const relativePath = toPosix(path.relative(rootDir, file));
    const source = fs.readFileSync(file, "utf8");
    const extension = path.extname(file);

    if (extension === ".rs") {
      const callPattern = /\bCommand::new\s*\(/g;
      let match;
      while ((match = callPattern.exec(source)) !== null) {
        if (isLineCommentAt(source, match.index)) continue;
        const argumentText = readFirstCallArgument(source, match.index + match[0].length);
        const literal = extractStringLiteral(argumentText);
        const identifier = literal === null ? simpleIdentifierFromArgument(argumentText) : null;
        const isBareScript =
          literal !== null
            ? isScriptFileLiteral(literal)
            : identifier !== null && bindingUsesScriptLiteral(source, identifier);
        if (isBareScript) {
          const line = lineNumberAt(source, match.index);
          violations.push({
            rule: "bare-script-execution",
            file: relativePath,
            line,
            message: `${relativePath}:${line}: bare script execution via Command::new(${argumentText.trim()}); invoke the script through its explicit runtime (e.g. Command::new("node").arg("script.mjs") or python/bash/powershell)`,
          });
        }
      }
      continue;
    }

    const callPattern = /(?<![.\w$])(?:(?:node:)?child_process\.)?(spawnSync|spawn|execFileSync|execFile)\s*\(/g;
    let match;
    while ((match = callPattern.exec(source)) !== null) {
      if (isLineCommentAt(source, match.index)) continue;
      const argumentText = readFirstCallArgument(source, match.index + match[0].length);
      const literal = extractStringLiteral(argumentText);
      const identifier = literal === null ? simpleIdentifierFromArgument(argumentText) : null;
      const isBareScript =
        literal !== null
          ? isScriptFileLiteral(literal)
          : identifier !== null && bindingUsesScriptLiteral(source, identifier);
      if (isBareScript) {
        const line = lineNumberAt(source, match.index);
        violations.push({
          rule: "bare-script-execution",
          file: relativePath,
          line,
          message: `${relativePath}:${line}: bare script execution via ${match[1]}(${argumentText.trim()}); invoke the script through its explicit runtime (e.g. spawnSync(process.execPath, [scriptPath]) or node/python/bash)`,
        });
      }
    }
  }
  return { scannedFiles: files.length, violations };
}

function scanGitattributesPolicy(rootDir) {
  const violations = [];
  const file = path.join(rootDir, ".gitattributes");
  if (!fs.existsSync(file)) {
    violations.push({
      rule: "line-ending-policy",
      file: ".gitattributes",
      message: ".gitattributes: missing required LF line-ending policy file",
    });
    return violations;
  }
  const text = fs.readFileSync(file, "utf8");
  const entries = text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0 && !line.startsWith("#"))
    .map((line) => line.replace(/\s+/g, " "));

  if (!entries.includes("* text=auto eol=lf")) {
    violations.push({
      rule: "line-ending-policy",
      file: ".gitattributes",
      message: ".gitattributes: must declare global LF normalization `* text=auto eol=lf`",
    });
  }
  for (const entry of entries) {
    if (/\beol=crlf\b/i.test(entry)) {
      violations.push({
        rule: "line-ending-policy",
        file: ".gitattributes",
        message: `.gitattributes: must not contain eol=crlf rule (${entry})`,
      });
    }
  }
  for (const extension of REQUIRED_GITATTRIBUTES_LF_EXTENSIONS) {
    const hasLfRule = entries.some(
      (entry) => entry.startsWith(`*.${extension} `) && /\beol=lf\b/i.test(entry),
    );
    if (!hasLfRule) {
      violations.push({
        rule: "line-ending-policy",
        file: ".gitattributes",
        message: `.gitattributes: must force LF for *.${extension} (e.g. *.${extension} text eol=lf)`,
      });
    }
  }
  return violations;
}

export function scanLineEndings(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const violations = scanGitattributesPolicy(rootDir);
  const files = [];
  for (const relativeFile of PROTECTED_ROOT_FILES) {
    const fullPath = path.join(rootDir, relativeFile);
    if (fs.existsSync(fullPath) && fs.statSync(fullPath).isFile()) {
      files.push(fullPath);
    }
  }
  for (const relativeDir of PROTECTED_SCAN_DIRS) {
    walkTextFiles(rootDir, relativeDir, PROTECTED_TEXT_EXTENSIONS, files);
  }

  for (const file of files) {
    const relativePath = toPosix(path.relative(rootDir, file));
    const buffer = fs.readFileSync(file);
    const index = buffer.indexOf(0x0d);
    if (index !== -1) {
      const isCrlf = buffer[index + 1] === 0x0a;
      const line = buffer.toString("utf8", 0, index).split("\n").length;
      violations.push({
        rule: "line-endings",
        file: relativePath,
        line,
        message: `${relativePath}:${line}: ${isCrlf ? "CRLF" : "lone CR"} line ending found in protected text asset; expected LF`,
      });
    }
  }
  return { scannedFiles: files.length, violations };
}

function isPositiveFiniteNumber(value) {
  return typeof value === "number" && Number.isFinite(value) && value > 0;
}

function validateWindowEntry(label, config, violations, { requireDecorationsFalse }) {
  if (!config || typeof config !== "object") {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: missing JSON object`,
    });
    return null;
  }
  const windows = config.app?.windows;
  if (!Array.isArray(windows) || windows.length === 0 || !windows[0] || typeof windows[0] !== "object") {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: app.windows[0] must be a non-empty window config object`,
    });
    return null;
  }
  const window = windows[0];
  if (typeof window.title !== "string" || window.title.trim().length === 0) {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: app.windows[0].title must be a non-empty string`,
    });
  }
  for (const field of REQUIRED_WINDOW_NUMBER_FIELDS) {
    if (!isPositiveFiniteNumber(window[field])) {
      violations.push({
        rule: "platform-window-configs",
        file: label,
        message: `${label}: app.windows[0].${field} must be a positive finite number`,
      });
    }
  }
  if (
    isPositiveFiniteNumber(window.minWidth) &&
    isPositiveFiniteNumber(window.width) &&
    window.minWidth > window.width
  ) {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: app.windows[0].minWidth (${window.minWidth}) must not exceed width (${window.width})`,
    });
  }
  if (
    isPositiveFiniteNumber(window.minHeight) &&
    isPositiveFiniteNumber(window.height) &&
    window.minHeight > window.height
  ) {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: app.windows[0].minHeight (${window.minHeight}) must not exceed height (${window.height})`,
    });
  }
  if (requireDecorationsFalse && window.decorations !== false) {
    violations.push({
      rule: "platform-window-configs",
      file: label,
      message: `${label}: app.windows[0].decorations must be false to keep the Windows custom titlebar`,
    });
  }
  return window;
}

export function scanPlatformWindowConfigs(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const violations = [];
  const baseLabel = "desktop/tauri.conf.json";
  const windowsLabel = "desktop/tauri.windows.conf.json";
  const loaded = {};

  for (const label of [baseLabel, windowsLabel]) {
    const file = path.join(rootDir, label);
    if (!fs.existsSync(file)) {
      violations.push({
        rule: "platform-window-configs",
        file: label,
        message: `${label}: required platform window config is missing`,
      });
      continue;
    }
    try {
      loaded[label] = JSON.parse(fs.readFileSync(file, "utf8"));
    } catch (error) {
      violations.push({
        rule: "platform-window-configs",
        file: label,
        message: `${label}: invalid JSON (${error.message})`,
      });
    }
  }

  const baseWindow = loaded[baseLabel]
    ? validateWindowEntry(baseLabel, loaded[baseLabel], violations, {
        requireDecorationsFalse: false,
      })
    : null;
  const windowsWindow = loaded[windowsLabel]
    ? validateWindowEntry(windowsLabel, loaded[windowsLabel], violations, {
        requireDecorationsFalse: true,
      })
    : null;

  if (baseWindow && windowsWindow) {
    for (const field of CONSISTENT_WINDOW_FIELDS) {
      if (baseWindow[field] !== windowsWindow[field]) {
        violations.push({
          rule: "platform-window-configs",
          file: windowsLabel,
          message: `${windowsLabel}: app.windows[0].${field} (${windowsWindow[field]}) must match ${baseLabel} app.windows[0].${field} (${baseWindow[field]})`,
        });
      }
    }
  }

  const installerHooks = loaded[windowsLabel]?.bundle?.windows?.nsis?.installerHooks;
  if (typeof installerHooks === "string" && installerHooks.trim().length > 0) {
    const hookRel = toPosix(path.join("desktop", installerHooks));
    const hookPath = path.join(rootDir, hookRel);
    if (!fs.existsSync(hookPath)) {
      violations.push({
        rule: "platform-window-configs",
        file: windowsLabel,
        message: `${windowsLabel}: bundle.windows.nsis.installerHooks points to missing file ${hookRel}`,
      });
    } else {
      const hookSource = fs.readFileSync(hookPath, "utf8");
      for (const macro of ["NSIS_HOOK_POSTINSTALL", "NSIS_HOOK_POSTUNINSTALL"]) {
        if (!hookSource.includes(macro)) {
          violations.push({
            rule: "platform-window-configs",
            file: hookRel,
            message: `${hookRel}: Windows NSIS installer hook must define ${macro}`,
          });
        }
      }
    }
  }

  return { scannedFiles: 2, violations };
}

const BASH4_ONLY_PATTERNS = [
  { pattern: /\bdeclare\s+-[a-zA-Z]*A\b/, reason: "bash 4+ associative array (`declare -A`)" },
  { pattern: /\$\{[^}]*(?:,,|\^\^)\}/, reason: "bash 4+ case modification expansion (`${var,,}` / `${var^^}`)" },
  { pattern: /\b(?:mapfile|readarray)\b/, reason: "bash 4+ builtin (`mapfile` / `readarray`)" },
];

export function scanShellScriptPortability(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const scriptsDir = path.join(rootDir, "scripts");
  const hooksDir = path.join(scriptsDir, "git-hooks");
  const violations = [];
  const files = [];
  if (fs.existsSync(scriptsDir)) {
    for (const entry of fs.readdirSync(scriptsDir, { withFileTypes: true })) {
      if (entry.isFile() && entry.name.endsWith(".sh")) {
        files.push(path.join(scriptsDir, entry.name));
      }
    }
  }
  if (fs.existsSync(hooksDir)) {
    for (const entry of fs.readdirSync(hooksDir, { withFileTypes: true })) {
      if (entry.isFile() && !entry.name.startsWith(".")) {
        files.push(path.join(hooksDir, entry.name));
      }
    }
  }
  files.sort();

  for (const file of files) {
    const relativePath = toPosix(path.relative(rootDir, file));
    const buffer = fs.readFileSync(file);
    const crIndex = buffer.indexOf(0x0d);
    if (crIndex !== -1 && path.extname(file) === "") {
      const isCrlf = buffer[crIndex + 1] === 0x0a;
      const line = buffer.toString("utf8", 0, crIndex).split("\n").length;
      violations.push({
        rule: "line-endings",
        file: relativePath,
        line,
        message: `${relativePath}:${line}: ${isCrlf ? "CRLF" : "lone CR"} line ending found in shell hook; expected LF`,
      });
    }
    const source = buffer.toString("utf8");
    const lines = source.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      if (line.trimStart().startsWith("#")) continue;
      for (const { pattern, reason } of BASH4_ONLY_PATTERNS) {
        if (pattern.test(line)) {
          violations.push({
            rule: "shell-script-portability",
            file: relativePath,
            line: i + 1,
            message: `${relativePath}:${i + 1}: disallowed ${reason} breaks macOS default bash 3.2; use POSIX/bash 3.2 compatible syntax`,
          });
        }
      }
    }
    if (process.platform !== "win32") {
      const check = spawnSync("bash", ["-n", file], { encoding: "utf8" });
      if (check.error) {
        violations.push({
          rule: "shell-script-portability",
          file: relativePath,
          message: `${relativePath}: failed to run \`bash -n\`: ${check.error.message}`,
        });
      } else if (check.status !== 0) {
        violations.push({
          rule: "shell-script-portability",
          file: relativePath,
          message: `${relativePath}: \`bash -n\` syntax check failed: ${(check.stderr || check.stdout || "").trim()}`,
        });
      }
    }
  }
  return { scannedFiles: files.length, violations };
}

export function scanCrossPlatformGuards(root = REPO_ROOT) {
  const rootDir = path.resolve(root);
  const parts = [
    scanDesktopWindowsSubsystem(rootDir),
    scanBareScriptExecution(rootDir),
    scanLineEndings(rootDir),
    scanPlatformWindowConfigs(rootDir),
    scanShellScriptPortability(rootDir),
  ];
  const violations = parts.flatMap((part) => part.violations).sort((left, right) => {
    return (
      left.rule.localeCompare(right.rule) ||
      (left.file ?? "").localeCompare(right.file ?? "") ||
      (left.line ?? 0) - (right.line ?? 0) ||
      left.message.localeCompare(right.message)
    );
  });
  const scannedFiles = parts.reduce((total, part) => total + part.scannedFiles, 0);
  return { scannedFiles, violations };
}

function main() {
  const root = process.argv[2] ? path.resolve(process.argv[2]) : REPO_ROOT;
  const { scannedFiles, violations } = scanCrossPlatformGuards(root);
  if (violations.length > 0) {
    console.error(`跨平台静态守卫失败：发现 ${violations.length} 处违规：`);
    for (const violation of violations) {
      console.error(`  [${violation.rule}] ${violation.message}`);
    }
    process.exit(1);
  }
  console.log(
    `跨平台静态守卫通过：扫描 ${scannedFiles} 个受保护文件（Windows GUI 子系统声明、禁止裸脚本执行、LF 行尾策略与内置资产、分平台窗口配置一致）`,
  );
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
